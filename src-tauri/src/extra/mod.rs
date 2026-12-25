//! 扩展系统：P1 包管理、注入确认/哈希校验、`extra://` 协议 + P2 QuickJS 后端运行时与核心 Host API。

mod backend;
mod host_api;
pub(crate) mod manifest;
pub(crate) mod protocol;
mod quickjs_runtime;
pub(crate) mod registry;
mod sha256;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::AppDataCoordinator;
use crate::logger::{append_event, LogEvent};
use crate::time_machine::SnapshotSource;

use self::backend::{BackendBackoffTracker, BackendInvocation, ExtraBackend};
use self::host_api::{parse_homework_input, HostApiHandler, PERMISSION_HOMEWORKS_READ};
use self::manifest::PERMISSION_STORAGE_OWN;
use self::quickjs_runtime::QuickJsBackend;
use self::registry::{
    begin_startup_guard, collect_active_css_injections, extras_root, finish_startup_guard, inspect_archive,
    inspect_directory, inspect_installed_plugin, install_archive, install_directory, plugin_pkg_dir, read_plugin_kv,
    read_registry, read_safe_mode, set_plugin_enabled, uninstall_plugin, write_plugin_kv, write_safe_mode,
    ActiveCssInjectionsResult, InstalledExtra, PackageInspection,
};

pub(crate) const APP_DATA_CHANGED_EVENT: &str = "extra-app-data-changed";

pub(crate) struct ExtraManager {
    operation: Mutex<()>,
    backoff: Mutex<BackendBackoffTracker>,
    safe_mode_cli: bool,
}

impl Default for ExtraManager {
    fn default() -> Self {
        let safe_mode_cli = std::env::args().any(|arg| arg == "--safe-mode");
        Self {
            operation: Mutex::new(()),
            backoff: Mutex::new(BackendBackoffTracker::default()),
            safe_mode_cli,
        }
    }
}

impl ExtraManager {
    pub(crate) fn is_safe_mode(&self, app: &AppHandle) -> bool {
        if self.safe_mode_cli {
            return true;
        }
        let Ok(root) = resolve_extras_root(app) else {
            return false;
        };
        read_safe_mode(&root).enabled
    }

    pub(crate) fn on_startup(&self, app: &AppHandle) {
        if let Ok(root) = resolve_extras_root(app) {
            let state = begin_startup_guard(&root);
            if state.enabled || self.safe_mode_cli {
                let _ = append_event(
                    app,
                    LogEvent {
                        level: "warn".to_owned(),
                        operation: "extra.safe-mode".to_owned(),
                        message: "扩展安全模式已开启，已跳过扩展与主窗口注入".to_owned(),
                        request_id: None,
                        details: None,
                    },
                );
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtraStatus {
    pub(crate) safe_mode: bool,
    pub(crate) safe_mode_cli: bool,
    pub(crate) safe_mode_persisted: bool,
    pub(crate) consecutive_crashes: u32,
    pub(crate) plugins: Vec<InstalledExtra>,
}

fn resolve_extras_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| extras_root(&dir))
        .map_err(|error| error.to_string())
}

fn decode_package_bytes(package_base64: &str) -> Result<Vec<u8>, String> {
    STANDARD
        .decode(package_base64.trim())
        .map_err(|error| format!("扩展包解码失败：{error}"))
}

fn host_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn log_extra(app: &AppHandle, level: &str, operation: &str, message: &str) {
    let _ = append_event(
        app,
        LogEvent {
            level: level.to_owned(),
            operation: operation.to_owned(),
            message: message.to_owned(),
            request_id: None,
            details: None,
        },
    );
}

fn build_extra_status(root: &Path, manager: &ExtraManager) -> ExtraStatus {
    let safe_state = read_safe_mode(root);
    let registry = read_registry(root);
    ExtraStatus {
        safe_mode: manager.safe_mode_cli || safe_state.enabled,
        safe_mode_cli: manager.safe_mode_cli,
        safe_mode_persisted: safe_state.enabled,
        consecutive_crashes: safe_state.consecutive_crashes,
        plugins: registry.plugins,
    }
}

fn log_installed(app: &AppHandle, installed: &InstalledExtra, operation_suffix: &str, source_label: &str) {
    log_extra(
        app,
        "info",
        &format!("extra.{}.{operation_suffix}", installed.manifest.id),
        &format!(
            "已{source_label} {} v{}",
            installed.manifest.name, installed.manifest.version
        ),
    );
}

#[tauri::command]
pub(crate) fn extra_status(app: AppHandle, manager: State<'_, ExtraManager>) -> Result<ExtraStatus, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    Ok(build_extra_status(&root, &manager))
}

#[tauri::command]
pub(crate) fn extra_set_safe_mode(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    enabled: bool,
) -> Result<ExtraStatus, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let mut safe_state = read_safe_mode(&root);
    safe_state.enabled = enabled;
    if !enabled {
        safe_state.consecutive_crashes = 0;
    }
    write_safe_mode(&root, &safe_state)?;
    log_extra(
        &app,
        "info",
        "extra.safe-mode.set",
        if enabled {
            "已开启扩展安全模式"
        } else {
            "已关闭扩展安全模式"
        },
    );
    Ok(build_extra_status(&root, &manager))
}

#[tauri::command]
pub(crate) fn extra_mark_startup_ok(app: AppHandle, manager: State<'_, ExtraManager>) -> Result<(), String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    finish_startup_guard(&root)?;
    Ok(())
}

#[tauri::command]
pub(crate) fn extra_inspect_package(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    package_base64: String,
) -> Result<PackageInspection, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let bytes = decode_package_bytes(&package_base64)?;
    inspect_archive(&root, &bytes, &host_version(&app))
}

#[tauri::command]
pub(crate) fn extra_inspect_installed(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
) -> Result<PackageInspection, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    inspect_installed_plugin(&root, &plugin_id)
}

#[tauri::command]
pub(crate) fn extra_inspect_package_path(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    path: String,
) -> Result<PackageInspection, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let bytes = std::fs::read(&path).map_err(|error| format!("读取 .nex 扩展包失败：{error}"))?;
    inspect_archive(&root, &bytes, &host_version(&app))
}

#[tauri::command]
pub(crate) fn extra_install_package_path(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    path: String,
    approved_inject_permissions: Option<Vec<String>>,
    approved_inject_hashes: Option<BTreeMap<String, String>>,
) -> Result<InstalledExtra, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let bytes = std::fs::read(&path).map_err(|error| format!("读取 .nex 扩展包失败：{error}"))?;
    let installed = install_archive(
        &root,
        &bytes,
        &host_version(&app),
        &approved_inject_permissions.unwrap_or_default(),
        &approved_inject_hashes.unwrap_or_default(),
        now_millis(),
    )?;
    log_installed(&app, &installed, "install", "安装 .nex 扩展");
    Ok(installed)
}

#[tauri::command]
pub(crate) fn extra_inspect_directory(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    dir_path: String,
) -> Result<PackageInspection, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    inspect_directory(&root, Path::new(&dir_path), &host_version(&app))
}

#[tauri::command]
pub(crate) fn extra_install_directory(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    dir_path: String,
    approved_inject_permissions: Option<Vec<String>>,
    approved_inject_hashes: Option<BTreeMap<String, String>>,
) -> Result<InstalledExtra, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let installed = install_directory(
        &root,
        Path::new(&dir_path),
        &host_version(&app),
        &approved_inject_permissions.unwrap_or_default(),
        &approved_inject_hashes.unwrap_or_default(),
        now_millis(),
    )?;
    log_installed(&app, &installed, "install-dir", "从松散目录安装扩展");
    Ok(installed)
}

#[tauri::command]
pub(crate) fn extra_install_package(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    package_base64: String,
    approved_inject_permissions: Option<Vec<String>>,
    approved_inject_hashes: Option<BTreeMap<String, String>>,
) -> Result<InstalledExtra, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let bytes = decode_package_bytes(&package_base64)?;
    let installed = install_archive(
        &root,
        &bytes,
        &host_version(&app),
        &approved_inject_permissions.unwrap_or_default(),
        &approved_inject_hashes.unwrap_or_default(),
        now_millis(),
    )?;
    log_installed(&app, &installed, "install", "安装扩展");
    Ok(installed)
}

#[tauri::command]
pub(crate) fn extra_set_enabled(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
    enabled: bool,
    approved_inject_permissions: Option<Vec<String>>,
    approved_inject_hashes: Option<BTreeMap<String, String>>,
) -> Result<InstalledExtra, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let updated = set_plugin_enabled(
        &root,
        &plugin_id,
        enabled,
        approved_inject_permissions.as_deref(),
        approved_inject_hashes.as_ref(),
    )?;
    if let Ok(mut backoff) = manager.backoff.lock() {
        backoff.reset(&plugin_id);
    }
    log_extra(
        &app,
        "info",
        &format!("extra.{plugin_id}.toggle"),
        if enabled { "扩展已启用" } else { "扩展已停用" },
    );
    Ok(updated)
}

#[tauri::command]
pub(crate) fn extra_uninstall(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
) -> Result<(), String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    uninstall_plugin(&root, &plugin_id)?;
    if let Ok(mut backoff) = manager.backoff.lock() {
        backoff.reset(&plugin_id);
    }
    log_extra(&app, "info", &format!("extra.{plugin_id}.uninstall"), "扩展已卸载");
    Ok(())
}

#[tauri::command]
pub(crate) fn extra_active_css_injections(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
) -> Result<ActiveCssInjectionsResult, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    Ok(collect_active_css_injections(
        &root,
        manager.safe_mode_cli || read_safe_mode(&root).enabled,
    ))
}

#[tauri::command]
pub(crate) fn extra_storage_get(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
    key: String,
) -> Result<Option<serde_json::Value>, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    ensure_plugin_permission(&root, &plugin_id, PERMISSION_STORAGE_OWN)?;
    read_plugin_kv(&root, &plugin_id, &key)
}

#[tauri::command]
pub(crate) fn extra_storage_set(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
    key: String,
    value: Option<serde_json::Value>,
) -> Result<(), String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    ensure_plugin_permission(&root, &plugin_id, PERMISSION_STORAGE_OWN)?;
    write_plugin_kv(&root, &plugin_id, &key, value)
}

#[tauri::command]
pub(crate) fn extra_log_event(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
    plugin_id: String,
    level: String,
    message: String,
) -> Result<(), String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let registry = read_registry(&root);
    if !registry.plugins.iter().any(|item| item.manifest.id == plugin_id) {
        return Err("扩展不存在".to_owned());
    }
    // 扩展日志只写本地，不上报宿主 Sentry。
    log_extra(&app, &level, &format!("extra.{plugin_id}.log"), &message);
    Ok(())
}

struct TauriHostApi {
    app: AppHandle,
    extras_root: PathBuf,
    plugin_id: String,
    permissions: Vec<String>,
    mutated_app_data: Arc<AtomicBool>,
    homework_count_after: Arc<Mutex<Option<usize>>>,
}

impl HostApiHandler for TauriHostApi {
    fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    fn has_permission(&self, permission: &str) -> bool {
        self.permissions.iter().any(|item| item == permission)
    }

    fn log(&mut self, level: &str, message: &str) {
        log_extra(&self.app, level, &format!("extra.{}.backend.log", self.plugin_id), message);
    }

    fn storage_get(&mut self, key: &str) -> Result<Value, String> {
        Ok(read_plugin_kv(&self.extras_root, &self.plugin_id, key)?.unwrap_or(Value::Null))
    }

    fn storage_set(&mut self, key: &str, value: Value) -> Result<(), String> {
        let opt = if value.is_null() { None } else { Some(value) };
        write_plugin_kv(&self.extras_root, &self.plugin_id, key, opt)
    }

    fn homeworks_list(&mut self) -> Result<Value, String> {
        let coordinator = self.app.state::<AppDataCoordinator>();
        let data = coordinator.read_app_data_locked(&self.app)?;
        serde_json::to_value(data.homeworks).map_err(|error| error.to_string())
    }

    fn homeworks_create(&mut self, input: Value) -> Result<Value, String> {
        let record = parse_homework_input(input, None)?;
        let coordinator = self.app.state::<AppDataCoordinator>();
        let (created, changed, count) = coordinator.mutate_app_data(
            &self.app,
            SnapshotSource::ExtraPlugin,
            Some(format!("extra:{}", self.plugin_id)),
            |data| {
                if !data.settings.subjects.iter().any(|s| s == &record.subject) {
                    data.settings.subjects.push(record.subject.clone());
                }
                for tag in &record.tags {
                    if !data.settings.tags.iter().any(|t| t == tag) {
                        data.settings.tags.push(tag.clone());
                    }
                }
                data.homeworks.push(record.clone());
                Ok(record)
            },
        )?;
        if changed {
            self.mutated_app_data.store(true, Ordering::Relaxed);
            if let Ok(mut slot) = self.homework_count_after.lock() {
                *slot = Some(count);
            }
        }
        serde_json::to_value(created).map_err(|error| error.to_string())
    }

    fn homeworks_update(&mut self, input: Value) -> Result<Value, String> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "更新作业缺少 id".to_owned())?
            .to_owned();
        let coordinator = self.app.state::<AppDataCoordinator>();
        let (updated, changed, count) = coordinator.mutate_app_data(
            &self.app,
            SnapshotSource::ExtraPlugin,
            Some(format!("extra:{}", self.plugin_id)),
            |data| {
                let Some(existing) = data.homeworks.iter_mut().find(|item| item.id == id) else {
                    return Err("作业不存在".to_owned());
                };
                let replacement = parse_homework_input(input, Some(&id))?;
                *existing = replacement.clone();
                Ok(replacement)
            },
        )?;
        if changed {
            self.mutated_app_data.store(true, Ordering::Relaxed);
            if let Ok(mut slot) = self.homework_count_after.lock() {
                *slot = Some(count);
            }
        }
        serde_json::to_value(updated).map_err(|error| error.to_string())
    }

    fn homeworks_remove(&mut self, id: &str) -> Result<bool, String> {
        let target_id = id.to_owned();
        let coordinator = self.app.state::<AppDataCoordinator>();
        let (removed, changed, count) = coordinator.mutate_app_data(
            &self.app,
            SnapshotSource::ExtraPlugin,
            Some(format!("extra:{}", self.plugin_id)),
            |data| {
                let before = data.homeworks.len();
                data.homeworks.retain(|item| item.id != target_id);
                Ok(data.homeworks.len() < before)
            },
        )?;
        if changed {
            self.mutated_app_data.store(true, Ordering::Relaxed);
            if let Ok(mut slot) = self.homework_count_after.lock() {
                *slot = Some(count);
            }
        }
        Ok(removed)
    }

    fn vocabulary_get(&mut self) -> Result<Value, String> {
        let coordinator = self.app.state::<AppDataCoordinator>();
        let data = coordinator.read_app_data_locked(&self.app)?;
        Ok(json!({
            "subjects": data.settings.subjects,
            "tags": data.settings.tags,
        }))
    }

    fn vocabulary_set(&mut self, input: Value) -> Result<Value, String> {
        let coordinator = self.app.state::<AppDataCoordinator>();
        let (output, _, _) = coordinator.mutate_app_data(
            &self.app,
            SnapshotSource::ExtraPlugin,
            Some(format!("extra:{}", self.plugin_id)),
            |data| {
                if let Some(subjects) = input.get("subjects").and_then(Value::as_array) {
                    data.settings.subjects = subjects
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                }
                if let Some(tags) = input.get("tags").and_then(Value::as_array) {
                    data.settings.tags = tags.iter().filter_map(Value::as_str).map(str::to_owned).collect();
                }
                Ok(json!({
                    "subjects": data.settings.subjects,
                    "tags": data.settings.tags,
                }))
            },
        )?;
        self.mutated_app_data.store(true, Ordering::Relaxed);
        Ok(output)
    }
}

struct PreparedBackendCall {
    root: PathBuf,
    permissions: Vec<String>,
    source: String,
}

fn prepare_backend_call(
    app: &AppHandle,
    manager: &ExtraManager,
    plugin_id: &str,
) -> Result<PreparedBackendCall, String> {
    if manager.is_safe_mode(app) {
        return Err("安全模式下已禁用扩展后端".to_owned());
    }
    let root = {
        let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
        resolve_extras_root(app)?
    };
    {
        let backoff = manager.backoff.lock().map_err(|error| error.to_string())?;
        backoff.check_allowed(plugin_id)?;
    }
    let plugin = {
        let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
        let registry = read_registry(&root);
        registry
            .plugins
            .into_iter()
            .find(|item| item.manifest.id == plugin_id)
            .ok_or_else(|| "扩展不存在".to_owned())?
    };
    if !plugin.enabled {
        return Err("扩展未启用".to_owned());
    }
    let Some(backend) = &plugin.manifest.backend else {
        return Err("扩展未声明后端入口".to_owned());
    };
    if backend.kind != "quickjs" {
        return Err(format!("不支持的后端运行时：{}", backend.kind));
    }
    let entry_path = plugin_pkg_dir(&root, plugin_id).join(&backend.entry);
    let source = std::fs::read_to_string(&entry_path).map_err(|error| format!("读取扩展后端脚本失败：{error}"))?;
    Ok(PreparedBackendCall {
        root,
        permissions: plugin.manifest.permissions,
        source,
    })
}

async fn run_backend_invocation(
    app: AppHandle,
    plugin_id: String,
    invocation: BackendInvocation,
) -> Result<Value, String> {
    let prepared = {
        let manager = app.state::<ExtraManager>();
        prepare_backend_call(&app, manager.inner(), &plugin_id)?
    };

    let mutated = Arc::new(AtomicBool::new(false));
    let homework_count = Arc::new(Mutex::new(None));
    let app_for_task = app.clone();
    let plugin_id_for_task = plugin_id.clone();
    let mutated_for_task = Arc::clone(&mutated);
    let count_for_task = Arc::clone(&homework_count);

    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let host = Rc::new(RefCell::new(TauriHostApi {
            app: app_for_task,
            extras_root: prepared.root,
            plugin_id: plugin_id_for_task,
            permissions: prepared.permissions,
            mutated_app_data: mutated_for_task,
            homework_count_after: count_for_task,
        }));
        QuickJsBackend::default().invoke(&prepared.source, &invocation, host)
    })
    .await
    .map_err(|error| format!("扩展后端任务异常终止：{error}"))?;

    {
        let manager = app.state::<ExtraManager>();
        if let Ok(mut backoff) = manager.backoff.lock() {
            match &outcome {
                Ok(_) => backoff.record_success(&plugin_id),
                Err(error) => {
                    let retry_seconds = backoff.record_failure(&plugin_id, error);
                    log_extra(
                        &app,
                        "warn",
                        &format!("extra.{plugin_id}.backend.error"),
                        &format!("扩展后端执行失败（{retry_seconds} 秒后允许重试）：{error}"),
                    );
                }
            }
        };
    }

    if outcome.is_ok() && mutated.load(Ordering::Relaxed) {
        let _ = app.emit(APP_DATA_CHANGED_EVENT, json!({ "pluginId": plugin_id }));
        let next_count = homework_count.lock().ok().and_then(|slot| *slot);
        if let Some(count) = next_count {
            let glycoprotein = app.state::<crate::glycoprotein_service::GlycoproteinService>();
            glycoprotein.emit_homework_changed(&app, count).await;
            broadcast_homework_changed(&app, count, Some(plugin_id.as_str()));
        }
    }

    outcome
}

#[tauri::command]
pub(crate) async fn extra_backend_call(
    app: AppHandle,
    plugin_id: String,
    method: String,
    params: Option<Value>,
) -> Result<Value, String> {
    run_backend_invocation(
        app,
        plugin_id,
        BackendInvocation::Request {
            method,
            params: params.unwrap_or(Value::Null),
        },
    )
    .await
}

/// 异步广播 `homework.changed` 给已启用、声明 `homeworks:read` 且带 `backend` 的扩展。
pub(crate) fn broadcast_homework_changed(app: &AppHandle, homework_count: usize, exclude_plugin_id: Option<&str>) {
    let targets: Vec<String> = {
        let manager = app.state::<ExtraManager>();
        if manager.is_safe_mode(app) {
            return;
        }
        let Ok(root) = resolve_extras_root(app) else {
            return;
        };
        let Ok(_guard) = manager.operation.lock() else {
            return;
        };
        read_registry(&root)
            .plugins
            .into_iter()
            .filter(|plugin| {
                plugin.enabled
                    && plugin.manifest.backend.is_some()
                    && plugin.manifest.has_permission(PERMISSION_HOMEWORKS_READ)
                    && exclude_plugin_id != Some(plugin.manifest.id.as_str())
            })
            .map(|plugin| plugin.manifest.id)
            .collect()
    };

    if targets.is_empty() {
        return;
    }

    let payload = json!({
        "homeworkCount": homework_count,
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    });

    for plugin_id in targets {
        let app_handle = app.clone();
        let event_payload = payload.clone();
        tauri::async_runtime::spawn(async move {
            let _ = run_backend_invocation(
                app_handle,
                plugin_id,
                BackendInvocation::Event {
                    event: "homework.changed".to_owned(),
                    payload: event_payload,
                },
            )
            .await;
        });
    }
}

fn ensure_plugin_permission(root: &std::path::Path, plugin_id: &str, permission: &str) -> Result<(), String> {
    let registry = read_registry(root);
    let Some(plugin) = registry.plugins.iter().find(|item| item.manifest.id == plugin_id) else {
        return Err("扩展不存在".to_owned());
    };
    if !plugin.enabled {
        return Err("扩展未启用".to_owned());
    }
    if !plugin.manifest.has_permission(permission) {
        return Err(format!("扩展未声明权限：{permission}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use rquickjs::{Context, Error, Function, Runtime};

    const DEFAULT_MEMORY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
    const DEFAULT_EXECUTION_TIMEOUT: Duration = Duration::from_millis(200);

    /// P0 验证入口：在隔离的 QuickJS 上下文中执行一段 JS 表达式，并附带内存上限、执行超时与受控宿主函数。
    fn run_smoke_script(source: &str, memory_limit: usize, timeout: Duration) -> Result<String, String> {
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        runtime.set_memory_limit(memory_limit);

        let deadline = Instant::now() + timeout;
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));

        let context = Context::full(&runtime).map_err(|error| error.to_string())?;
        context.with(|ctx| {
            let echo = Function::new(ctx.clone(), |input: String| format!("host:{input}"))
                .map_err(|error| error.to_string())?;
            ctx.globals()
                .set("__sh2_echo", echo)
                .map_err(|error| error.to_string())?;

            match ctx.eval::<String, _>(source) {
                Ok(value) => Ok(value),
                Err(Error::Exception) => {
                    let caught = ctx.catch();
                    Err(caught
                        .as_exception()
                        .and_then(|exception| exception.message())
                        .unwrap_or_else(|| format!("{caught:?}")))
                }
                Err(error) => Err(error.to_string()),
            }
        })
    }

    #[test]
    fn evaluates_js_and_calls_controlled_host_function() {
        let result = run_smoke_script(
            r#"__sh2_echo("extra-p0-" + (20 + 22))"#,
            DEFAULT_MEMORY_LIMIT_BYTES,
            DEFAULT_EXECUTION_TIMEOUT,
        )
        .expect("smoke script should succeed");

        assert_eq!(result, "host:extra-p0-42");
    }

    #[test]
    fn interrupts_infinite_loop() {
        let error = run_smoke_script(
            "while (true) {}",
            DEFAULT_MEMORY_LIMIT_BYTES,
            Duration::from_millis(80),
        )
        .expect_err("infinite loop should be interrupted");

        assert!(
            error.to_lowercase().contains("interrupt"),
            "unexpected error for interrupted script: {error}"
        );
    }

    #[test]
    fn enforces_memory_limit() {
        let error = run_smoke_script(
            "const arr = []; while (true) { arr.push('x'.repeat(1024 * 64)); }",
            2 * 1024 * 1024,
            Duration::from_secs(2),
        )
        .expect_err("memory limit should stop unbounded allocation");

        assert!(!error.is_empty(), "expected an out-of-memory error");
    }

    #[test]
    fn does_not_expose_webview_or_node_globals() {
        let result = run_smoke_script(
            r#"JSON.stringify([typeof window, typeof document, typeof process, typeof require, typeof __TAURI_INTERNALS__])"#,
            DEFAULT_MEMORY_LIMIT_BYTES,
            DEFAULT_EXECUTION_TIMEOUT,
        )
        .expect("global check should succeed");

        assert_eq!(
            result,
            r#"["undefined","undefined","undefined","undefined","undefined"]"#
        );
    }
}
