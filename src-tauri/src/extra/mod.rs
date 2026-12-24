//! Extra 插件系统：P0 QuickJS 运行时验证 + P1 包管理、注入确认/哈希校验与 `extra://` 协议。

pub(crate) mod manifest;
pub(crate) mod protocol;
pub(crate) mod registry;
mod sha256;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use rquickjs::{Context, Error, Function, Runtime};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::logger::{append_event, LogEvent};

use self::manifest::PERMISSION_STORAGE_OWN;
use self::registry::{
    begin_startup_guard, collect_active_css_injections, extras_root, finish_startup_guard, inspect_archive,
    inspect_directory, inspect_installed_plugin, install_archive, install_directory, read_plugin_kv, read_registry,
    read_safe_mode, set_plugin_enabled, uninstall_plugin, write_plugin_kv, write_safe_mode,
    ActiveCssInjectionsResult, InstalledExtra, PackageInspection,
};

#[allow(dead_code)]
pub(crate) const DEFAULT_MEMORY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
#[allow(dead_code)]
pub(crate) const DEFAULT_EXECUTION_TIMEOUT: Duration = Duration::from_millis(200);

pub(crate) struct ExtraManager {
    operation: Mutex<()>,
    safe_mode_cli: bool,
}

impl Default for ExtraManager {
    fn default() -> Self {
        let safe_mode_cli = std::env::args().any(|arg| arg == "--safe-mode");
        Self {
            operation: Mutex::new(()),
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
                        message: "Extra 插件安全模式已开启，已跳过插件与主窗口注入".to_owned(),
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
        .map_err(|error| format!("插件包解码失败：{error}"))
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

#[tauri::command]
pub(crate) fn extra_status(app: AppHandle, manager: State<'_, ExtraManager>) -> Result<ExtraStatus, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let safe_state = read_safe_mode(&root);
    let registry = read_registry(&root);
    Ok(ExtraStatus {
        safe_mode: manager.safe_mode_cli || safe_state.enabled,
        safe_mode_cli: manager.safe_mode_cli,
        safe_mode_persisted: safe_state.enabled,
        consecutive_crashes: safe_state.consecutive_crashes,
        plugins: registry.plugins,
    })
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
            "已开启 Extra 插件安全模式"
        } else {
            "已关闭 Extra 插件安全模式"
        },
    );
    let registry = read_registry(&root);
    Ok(ExtraStatus {
        safe_mode: manager.safe_mode_cli || safe_state.enabled,
        safe_mode_cli: manager.safe_mode_cli,
        safe_mode_persisted: safe_state.enabled,
        consecutive_crashes: safe_state.consecutive_crashes,
        plugins: registry.plugins,
    })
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
    let bytes = std::fs::read(&path).map_err(|error| format!("读取 .nex 插件包失败：{error}"))?;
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
    let bytes = std::fs::read(&path).map_err(|error| format!("读取 .nex 插件包失败：{error}"))?;
    let perms = approved_inject_permissions.unwrap_or_default();
    let hashes = approved_inject_hashes.unwrap_or_default();
    let installed = install_archive(&root, &bytes, &host_version(&app), &perms, &hashes, now_millis())?;
    log_extra(
        &app,
        "info",
        &format!("extra.{}.install", installed.manifest.id),
        &format!("已安装 .nex 插件 {} v{}", installed.manifest.name, installed.manifest.version),
    );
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
    inspect_directory(&root, std::path::Path::new(&dir_path), &host_version(&app))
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
    let perms = approved_inject_permissions.unwrap_or_default();
    let hashes = approved_inject_hashes.unwrap_or_default();
    let installed = install_directory(
        &root,
        std::path::Path::new(&dir_path),
        &host_version(&app),
        &perms,
        &hashes,
        now_millis(),
    )?;
    log_extra(
        &app,
        "info",
        &format!("extra.{}.install-dir", installed.manifest.id),
        &format!(
            "已从松散目录安装插件 {} v{}",
            installed.manifest.name, installed.manifest.version
        ),
    );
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
    let perms = approved_inject_permissions.unwrap_or_default();
    let hashes = approved_inject_hashes.unwrap_or_default();
    let installed = install_archive(&root, &bytes, &host_version(&app), &perms, &hashes, now_millis())?;
    log_extra(
        &app,
        "info",
        &format!("extra.{}.install", installed.manifest.id),
        &format!("已安装插件 {} v{}", installed.manifest.name, installed.manifest.version),
    );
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
    log_extra(
        &app,
        "info",
        &format!("extra.{plugin_id}.toggle"),
        if enabled { "插件已启用" } else { "插件已停用" },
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
    log_extra(&app, "info", &format!("extra.{plugin_id}.uninstall"), "插件已卸载");
    Ok(())
}

#[tauri::command]
pub(crate) fn extra_active_css_injections(
    app: AppHandle,
    manager: State<'_, ExtraManager>,
) -> Result<ActiveCssInjectionsResult, String> {
    let _guard = manager.operation.lock().map_err(|error| error.to_string())?;
    let root = resolve_extras_root(&app)?;
    let result = collect_active_css_injections(&root, manager.safe_mode_cli || read_safe_mode(&root).enabled);
    for plugin_id in &result.disabled_for_hash_mismatch {
        log_extra(
            &app,
            "warn",
            &format!("extra.{plugin_id}.inject-hash-mismatch"),
            "注入文件哈希校验失败或权限不匹配，已自动停用该插件",
        );
    }
    Ok(result)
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
        return Err("插件不存在".to_owned());
    }
    // 插件日志只写本地，不上报宿主 Sentry。
    log_extra(&app, &level, &format!("extra.{plugin_id}.log"), &message);
    Ok(())
}

fn ensure_plugin_permission(root: &std::path::Path, plugin_id: &str, permission: &str) -> Result<(), String> {
    let registry = read_registry(root);
    let Some(plugin) = registry.plugins.iter().find(|item| item.manifest.id == plugin_id) else {
        return Err("插件不存在".to_owned());
    };
    if !plugin.enabled {
        return Err("插件未启用".to_owned());
    }
    if !plugin.manifest.has_permission(permission) {
        return Err(format!("插件未声明权限：{permission}"));
    }
    Ok(())
}

/// P0 验证入口：在隔离的 QuickJS 上下文中执行一段 JS 表达式，并附带内存上限、执行超时与受控宿主函数。
#[allow(dead_code)]
pub(crate) fn run_smoke_script(source: &str, memory_limit: usize, timeout: Duration) -> Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
