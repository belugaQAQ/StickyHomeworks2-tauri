//! Extra 插件包解压、注册表持久化、注入哈希校验与安全模式状态。

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::persistence::write_json_atomically;

use super::manifest::{validate_plugin_id, validate_relative_path, ExtraManifest};
use super::sha256::sha256_hex;

pub(crate) const EXTRAS_DIRECTORY: &str = "extras";
const REGISTRY_FILE: &str = "registry.json";
const SAFE_MODE_FILE: &str = "safe-mode.json";
const PACKAGE_DIR: &str = "pkg";
const DATA_DIR: &str = "data";
const KV_FILE: &str = "kv.json";
const MANIFEST_FILE: &str = "manifest.json";

const MAX_PACKAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_TOTAL_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_FILES: usize = 1000;
const CRASH_SAFE_MODE_THRESHOLD: u32 = 3;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InjectFileInfo {
    pub(crate) path: String,
    /// `"css"` or `"js"`
    pub(crate) kind: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageInspection {
    pub(crate) manifest: ExtraManifest,
    pub(crate) inject_permissions: Vec<String>,
    pub(crate) inject_files: Vec<InjectFileInfo>,
    pub(crate) already_installed_version: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstalledExtra {
    pub(crate) manifest: ExtraManifest,
    pub(crate) enabled: bool,
    pub(crate) installed_at: i64,
    pub(crate) updated_at: i64,
    #[serde(default)]
    pub(crate) approved_inject_permissions: Vec<String>,
    #[serde(default)]
    pub(crate) approved_inject_hashes: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) inject_files: Vec<InjectFileInfo>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtraRegistry {
    #[serde(default = "registry_schema_version")]
    pub(crate) schema_version: u8,
    #[serde(default)]
    pub(crate) plugins: Vec<InstalledExtra>,
}

fn registry_schema_version() -> u8 {
    1
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SafeModeState {
    #[serde(default)]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) startup_in_progress: bool,
    #[serde(default)]
    pub(crate) consecutive_crashes: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActiveCssInjection {
    pub(crate) plugin_id: String,
    pub(crate) file_path: String,
    pub(crate) content: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActiveCssInjectionsResult {
    pub(crate) safe_mode: bool,
    pub(crate) items: Vec<ActiveCssInjection>,
    pub(crate) disabled_for_hash_mismatch: Vec<String>,
}

pub(crate) fn extras_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(EXTRAS_DIRECTORY)
}

pub(crate) fn plugin_pkg_dir(root: &Path, plugin_id: &str) -> PathBuf {
    root.join(plugin_id).join(PACKAGE_DIR)
}

pub(crate) fn plugin_data_dir(root: &Path, plugin_id: &str) -> PathBuf {
    root.join(plugin_id).join(DATA_DIR)
}

pub(crate) fn read_registry(root: &Path) -> ExtraRegistry {
    let path = root.join(REGISTRY_FILE);
    let Ok(contents) = fs::read_to_string(path) else {
        return ExtraRegistry::default();
    };
    serde_json::from_str(&contents).unwrap_or_default()
}

pub(crate) fn write_registry(root: &Path, registry: &ExtraRegistry) -> Result<(), String> {
    write_json_atomically(&root.join(REGISTRY_FILE), registry)
}

pub(crate) fn read_safe_mode(root: &Path) -> SafeModeState {
    let path = root.join(SAFE_MODE_FILE);
    let Ok(contents) = fs::read_to_string(path) else {
        return SafeModeState::default();
    };
    serde_json::from_str(&contents).unwrap_or_default()
}

pub(crate) fn write_safe_mode(root: &Path, state: &SafeModeState) -> Result<(), String> {
    write_json_atomically(&root.join(SAFE_MODE_FILE), state)
}

pub(crate) fn begin_startup_guard(root: &Path) -> SafeModeState {
    let mut state = read_safe_mode(root);
    if state.startup_in_progress {
        state.consecutive_crashes = state.consecutive_crashes.saturating_add(1);
        if state.consecutive_crashes >= CRASH_SAFE_MODE_THRESHOLD {
            state.enabled = true;
        }
    }
    state.startup_in_progress = true;
    let _ = write_safe_mode(root, &state);
    state
}

pub(crate) fn finish_startup_guard(root: &Path) -> Result<SafeModeState, String> {
    let mut state = read_safe_mode(root);
    state.startup_in_progress = false;
    state.consecutive_crashes = 0;
    write_safe_mode(root, &state)?;
    Ok(state)
}

pub(crate) fn inspect_archive(root: &Path, bytes: &[u8], host_version: &str) -> Result<PackageInspection, String> {
    let (manifest, files) = parse_and_validate_archive(bytes, host_version)?;
    inspect_parsed(root, manifest, &files)
}

pub(crate) fn inspect_directory(
    root: &Path,
    dir_path: &Path,
    host_version: &str,
) -> Result<PackageInspection, String> {
    let (manifest, files) = parse_and_validate_directory(dir_path, host_version)?;
    inspect_parsed(root, manifest, &files)
}

fn inspect_parsed(
    root: &Path,
    manifest: ExtraManifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<PackageInspection, String> {
    let inject_files = compute_inject_files(&manifest, files)?;
    let inject_permissions = manifest.inject_permissions();
    let registry = read_registry(root);
    let already_installed_version = registry
        .plugins
        .iter()
        .find(|item| item.manifest.id == manifest.id)
        .map(|item| item.manifest.version.clone());

    Ok(PackageInspection {
        manifest,
        inject_permissions,
        inject_files,
        already_installed_version,
    })
}

pub(crate) fn install_archive(
    root: &Path,
    bytes: &[u8],
    host_version: &str,
    approved_inject_permissions: &[String],
    approved_inject_hashes: &BTreeMap<String, String>,
    now_ms: i64,
) -> Result<InstalledExtra, String> {
    let (manifest, files) = parse_and_validate_archive(bytes, host_version)?;
    install_parsed(
        root,
        manifest,
        &files,
        approved_inject_permissions,
        approved_inject_hashes,
        now_ms,
    )
}

pub(crate) fn install_directory(
    root: &Path,
    dir_path: &Path,
    host_version: &str,
    approved_inject_permissions: &[String],
    approved_inject_hashes: &BTreeMap<String, String>,
    now_ms: i64,
) -> Result<InstalledExtra, String> {
    let (manifest, files) = parse_and_validate_directory(dir_path, host_version)?;
    install_parsed(
        root,
        manifest,
        &files,
        approved_inject_permissions,
        approved_inject_hashes,
        now_ms,
    )
}

fn install_parsed(
    root: &Path,
    manifest: ExtraManifest,
    files: &BTreeMap<String, Vec<u8>>,
    approved_inject_permissions: &[String],
    approved_inject_hashes: &BTreeMap<String, String>,
    now_ms: i64,
) -> Result<InstalledExtra, String> {
    let inject_files = compute_inject_files(&manifest, files)?;
    let inject_permissions = manifest.inject_permissions();

    // 已拍板决策 A：不支持降级，含注入权限但未批准/哈希不匹配时拒绝安装。
    if !inject_permissions.is_empty() {
        verify_inject_approval(
            &inject_permissions,
            &inject_files,
            approved_inject_permissions,
            approved_inject_hashes,
        )?;
    }

    let pkg_dir = plugin_pkg_dir(root, &manifest.id);
    let staging_dir = root.join(&manifest.id).join(format!(".pkg-staging-{now_ms}"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir).map_err(|error| error.to_string())?;

    for (rel_path, content) in files {
        let target = staging_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::write(&target, content).map_err(|error| error.to_string())?;
    }

    fs::create_dir_all(plugin_data_dir(root, &manifest.id)).map_err(|error| error.to_string())?;
    if pkg_dir.exists() {
        fs::remove_dir_all(&pkg_dir).map_err(|error| error.to_string())?;
    }
    fs::rename(&staging_dir, &pkg_dir).map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        error.to_string()
    })?;

    let approved_hashes: BTreeMap<String, String> = inject_files
        .iter()
        .map(|info| (info.path.clone(), info.sha256.clone()))
        .collect();

    let mut registry = read_registry(root);
    let installed_at = registry
        .plugins
        .iter()
        .find(|item| item.manifest.id == manifest.id)
        .map(|item| item.installed_at)
        .unwrap_or(now_ms);
    let record = InstalledExtra {
        manifest: manifest.clone(),
        enabled: true,
        installed_at,
        updated_at: now_ms,
        approved_inject_permissions: inject_permissions,
        approved_inject_hashes: approved_hashes,
        inject_files,
    };

    if let Some(existing) = registry.plugins.iter_mut().find(|item| item.manifest.id == manifest.id) {
        *existing = record.clone();
    } else {
        registry.plugins.push(record.clone());
    }
    write_registry(root, &registry)?;
    Ok(record)
}

pub(crate) fn inspect_installed_plugin(root: &Path, plugin_id: &str) -> Result<PackageInspection, String> {
    validate_plugin_id(plugin_id)?;
    let registry = read_registry(root);
    let Some(plugin) = registry.plugins.iter().find(|item| item.manifest.id == plugin_id) else {
        return Err("插件不存在".to_owned());
    };
    let inject_files = read_disk_inject_files(root, plugin)?;
    let inject_permissions = plugin.manifest.inject_permissions();
    Ok(PackageInspection {
        manifest: plugin.manifest.clone(),
        inject_permissions,
        inject_files,
        already_installed_version: Some(plugin.manifest.version.clone()),
    })
}

pub(crate) fn set_plugin_enabled(
    root: &Path,
    plugin_id: &str,
    enabled: bool,
    approved_inject_permissions: Option<&[String]>,
    approved_inject_hashes: Option<&BTreeMap<String, String>>,
) -> Result<InstalledExtra, String> {
    validate_plugin_id(plugin_id)?;
    let mut registry = read_registry(root);
    let Some(plugin) = registry.plugins.iter_mut().find(|item| item.manifest.id == plugin_id) else {
        return Err("插件不存在".to_owned());
    };

    if enabled && plugin.manifest.has_inject() {
        let disk_files = read_disk_inject_files(root, plugin)?;
        let required_perms = plugin.manifest.inject_permissions();
        let candidate_perms = approved_inject_permissions.unwrap_or(&plugin.approved_inject_permissions);
        let candidate_hashes = approved_inject_hashes.unwrap_or(&plugin.approved_inject_hashes);
        verify_inject_approval(&required_perms, &disk_files, candidate_perms, candidate_hashes)?;
        plugin.approved_inject_permissions = required_perms;
        plugin.approved_inject_hashes = disk_files
            .iter()
            .map(|info| (info.path.clone(), info.sha256.clone()))
            .collect();
        plugin.inject_files = disk_files;
    }

    plugin.enabled = enabled;
    let updated = plugin.clone();
    write_registry(root, &registry)?;
    Ok(updated)
}

pub(crate) fn uninstall_plugin(root: &Path, plugin_id: &str) -> Result<(), String> {
    validate_plugin_id(plugin_id)?;
    let mut registry = read_registry(root);
    let before = registry.plugins.len();
    registry.plugins.retain(|item| item.manifest.id != plugin_id);
    if registry.plugins.len() == before {
        return Err("插件不存在".to_owned());
    }
    write_registry(root, &registry)?;
    let plugin_dir = root.join(plugin_id);
    if plugin_dir.exists() {
        fs::remove_dir_all(&plugin_dir).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn collect_active_css_injections(root: &Path, safe_mode: bool) -> ActiveCssInjectionsResult {
    if safe_mode {
        return ActiveCssInjectionsResult {
            safe_mode: true,
            items: Vec::new(),
            disabled_for_hash_mismatch: Vec::new(),
        };
    }

    let mut registry = read_registry(root);
    let mut items = Vec::new();
    let mut disabled = Vec::new();
    let mut dirty = false;

    for plugin in &mut registry.plugins {
        if !plugin.enabled {
            continue;
        }
        let Some(inject) = &plugin.manifest.inject else {
            continue;
        };
        if inject.css.is_empty() {
            continue;
        }
        let required_perms = plugin.manifest.inject_permissions();
        if !same_permission_set(&required_perms, &plugin.approved_inject_permissions) {
            plugin.enabled = false;
            disabled.push(plugin.manifest.id.clone());
            dirty = true;
            continue;
        }
        let pkg_dir = plugin_pkg_dir(root, &plugin.manifest.id);
        let mut plugin_items = Vec::new();
        let mut valid = true;
        for css_path in &inject.css {
            let full_path = pkg_dir.join(css_path);
            let Ok(content_bytes) = fs::read(&full_path) else {
                valid = false;
                break;
            };
            let actual_hash = sha256_hex(&content_bytes);
            if plugin.approved_inject_hashes.get(css_path) != Some(&actual_hash) {
                valid = false;
                break;
            }
            let Ok(content) = String::from_utf8(content_bytes) else {
                valid = false;
                break;
            };
            plugin_items.push(ActiveCssInjection {
                plugin_id: plugin.manifest.id.clone(),
                file_path: css_path.clone(),
                content,
            });
        }

        if valid {
            items.extend(plugin_items);
        } else {
            plugin.enabled = false;
            disabled.push(plugin.manifest.id.clone());
            dirty = true;
        }
    }

    if dirty {
        let _ = write_registry(root, &registry);
    }

    ActiveCssInjectionsResult {
        safe_mode: false,
        items,
        disabled_for_hash_mismatch: disabled,
    }
}

pub(crate) fn read_plugin_kv(root: &Path, plugin_id: &str, key: &str) -> Result<Option<serde_json::Value>, String> {
    validate_plugin_id(plugin_id)?;
    let map = load_kv_map(root, plugin_id);
    Ok(map.get(key).cloned())
}

pub(crate) fn write_plugin_kv(
    root: &Path,
    plugin_id: &str,
    key: &str,
    value: Option<serde_json::Value>,
) -> Result<(), String> {
    validate_plugin_id(plugin_id)?;
    let mut map = load_kv_map(root, plugin_id);
    match value {
        Some(v) => {
            map.insert(key.to_owned(), v);
        }
        None => {
            map.remove(key);
        }
    }
    write_json_atomically(&plugin_data_dir(root, plugin_id).join(KV_FILE), &map)
}

fn load_kv_map(root: &Path, plugin_id: &str) -> BTreeMap<String, serde_json::Value> {
    let path = plugin_data_dir(root, plugin_id).join(KV_FILE);
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn read_disk_inject_files(root: &Path, plugin: &InstalledExtra) -> Result<Vec<InjectFileInfo>, String> {
    let Some(inject) = &plugin.manifest.inject else {
        return Ok(Vec::new());
    };
    let pkg_dir = plugin_pkg_dir(root, &plugin.manifest.id);
    let mut result = Vec::new();
    for (kind, paths) in [("css", &inject.css), ("js", &inject.js)] {
        for rel_path in paths {
            let full_path = pkg_dir.join(rel_path);
            let bytes = fs::read(&full_path).map_err(|_| format!("缺少注入文件：{rel_path}"))?;
            result.push(InjectFileInfo {
                path: rel_path.clone(),
                kind: kind.to_owned(),
                size: bytes.len() as u64,
                sha256: sha256_hex(&bytes),
            });
        }
    }
    Ok(result)
}

fn verify_inject_approval(
    required_perms: &[String],
    inject_files: &[InjectFileInfo],
    approved_perms: &[String],
    approved_hashes: &BTreeMap<String, String>,
) -> Result<(), String> {
    if !same_permission_set(required_perms, approved_perms) {
        return Err("INJECT_APPROVAL_REQUIRED".to_owned());
    }
    for info in inject_files {
        if approved_hashes.get(&info.path) != Some(&info.sha256) {
            return Err("INJECT_APPROVAL_REQUIRED".to_owned());
        }
    }
    Ok(())
}

fn same_permission_set(left: &[String], right: &[String]) -> bool {
    let mut a = left.to_vec();
    let mut b = right.to_vec();
    a.sort();
    a.dedup();
    b.sort();
    b.dedup();
    a == b
}

fn compute_inject_files(manifest: &ExtraManifest, files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<InjectFileInfo>, String> {
    let Some(inject) = &manifest.inject else {
        return Ok(Vec::new());
    };
    let mut result = Vec::new();
    for (kind, paths) in [("css", &inject.css), ("js", &inject.js)] {
        for path in paths {
            let content = files
                .get(path)
                .ok_or_else(|| format!("插件包缺少声明的注入文件：{path}"))?;
            result.push(InjectFileInfo {
                path: path.clone(),
                kind: kind.to_owned(),
                size: content.len() as u64,
                sha256: sha256_hex(content),
            });
        }
    }
    Ok(result)
}

fn parse_and_validate_archive(
    bytes: &[u8],
    host_version: &str,
) -> Result<(ExtraManifest, BTreeMap<String, Vec<u8>>), String> {
    if bytes.is_empty() {
        return Err("插件包为空".to_owned());
    }
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("插件包超过大小上限（32 MB）".to_owned());
    }

    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("无效的插件包：{error}"))?;
    if archive.len() > MAX_ARCHIVE_FILES {
        return Err("插件包文件数量过多".to_owned());
    }

    let mut files = BTreeMap::new();
    let mut total_size: u64 = 0;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        if entry.is_dir() {
            continue;
        }
        // 拒绝符号链接，防止解压到插件目录外部。
        if entry.unix_mode().is_some_and(|mode| (mode & 0o170000) == 0o120000) {
            return Err("插件包不允许包含符号链接".to_owned());
        }
        let rel_path = validate_relative_path(entry.name(), None)?;
        if entry.size() > MAX_SINGLE_FILE_BYTES {
            return Err(format!("文件 {rel_path} 超过单文件上限（10 MB）"));
        }
        let mut buffer = Vec::new();
        entry
            .by_ref()
            .take(MAX_SINGLE_FILE_BYTES + 1)
            .read_to_end(&mut buffer)
            .map_err(|error| error.to_string())?;
        if buffer.len() as u64 > MAX_SINGLE_FILE_BYTES {
            return Err(format!("文件 {rel_path} 超过单文件上限（10 MB）"));
        }
        total_size = total_size.saturating_add(buffer.len() as u64);
        if total_size > MAX_TOTAL_UNPACKED_BYTES {
            return Err("插件包解压总大小超过上限（64 MB）".to_owned());
        }
        files.insert(rel_path, buffer);
    }

    validate_parsed_manifest(files, host_version)
}

fn parse_and_validate_directory(
    dir_path: &Path,
    host_version: &str,
) -> Result<(ExtraManifest, BTreeMap<String, Vec<u8>>), String> {
    if !dir_path.is_dir() {
        return Err("所选路径不是有效的插件目录".to_owned());
    }
    let mut files = BTreeMap::new();
    let mut total_size: u64 = 0;
    collect_directory_files(dir_path, dir_path, &mut files, &mut total_size)?;
    validate_parsed_manifest(files, host_version)
}

fn should_skip_dir_entry(name: &str) -> bool {
    matches!(name, ".git" | "node_modules" | ".DS_Store" | "Thumbs.db")
}

fn collect_directory_files(
    root_dir: &Path,
    current_dir: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
    total_size: &mut u64,
) -> Result<(), String> {
    let entries = fs::read_dir(current_dir).map_err(|error| format!("读取插件目录失败：{error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if should_skip_dir_entry(&name) {
            continue;
        }
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_symlink() {
            return Err(format!("插件目录不允许包含符号链接：{name}"));
        }
        if file_type.is_dir() {
            collect_directory_files(root_dir, &path, files, total_size)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        if files.len() >= MAX_ARCHIVE_FILES {
            return Err("插件目录文件数量过多".to_owned());
        }
        let rel = path
            .strip_prefix(root_dir)
            .map_err(|error| error.to_string())?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let safe_rel = validate_relative_path(&rel, None)?;
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        if metadata.len() > MAX_SINGLE_FILE_BYTES {
            return Err(format!("文件 {safe_rel} 超过单文件上限（10 MB）"));
        }
        let content = fs::read(&path).map_err(|error| format!("读取文件 {safe_rel} 失败：{error}"))?;
        if content.len() as u64 > MAX_SINGLE_FILE_BYTES {
            return Err(format!("文件 {safe_rel} 超过单文件上限（10 MB）"));
        }
        *total_size = total_size.saturating_add(content.len() as u64);
        if *total_size > MAX_TOTAL_UNPACKED_BYTES {
            return Err("插件目录总大小超过上限（64 MB）".to_owned());
        }
        files.insert(safe_rel, content);
    }
    Ok(())
}

fn validate_parsed_manifest(
    files: BTreeMap<String, Vec<u8>>,
    host_version: &str,
) -> Result<(ExtraManifest, BTreeMap<String, Vec<u8>>), String> {
    let manifest_bytes = files
        .get(MANIFEST_FILE)
        .ok_or_else(|| "插件包根目录缺少 manifest.json".to_owned())?;
    let mut manifest: ExtraManifest =
        serde_json::from_slice(manifest_bytes).map_err(|error| format!("manifest.json 解析失败：{error}"))?;
    manifest.validate(host_version)?;

    if let Some(frontend) = &manifest.frontend {
        if !files.contains_key(&frontend.entry) {
            return Err(format!("缺少前端入口文件：{}", frontend.entry));
        }
        if let Some(settings_entry) = &frontend.settings_entry {
            if !files.contains_key(settings_entry) {
                return Err(format!("缺少前端设置页文件：{settings_entry}"));
            }
        }
    }
    if let Some(backend) = &manifest.backend {
        if !files.contains_key(&backend.entry) {
            return Err(format!("缺少后端入口文件：{}", backend.entry));
        }
    }

    Ok((manifest, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-tmp")
                .join(format!("extra-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let options = SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn rejects_zip_slip_entries() {
        let archive = build_zip(&[
            (
                "manifest.json",
                br#"{"id":"com.example.bad","name":"Bad","version":"0.1.0"}"#,
            ),
            ("../escape.txt", b"boom"),
        ]);
        assert!(parse_and_validate_archive(&archive, "0.2.0").is_err());
    }

    #[test]
    fn requires_inject_approval_and_detects_hash_tampering() {
        let temp = TempDir::new();
        let css = b".homework-card { border-radius: 20px; }";
        let manifest = br#"{
            "id": "com.example.glass",
            "name": "Glass",
            "version": "0.1.0",
            "permissions": ["ui:inject-css"],
            "inject": { "css": ["inject/style.css"], "reason": "beautify" }
        }"#;
        let archive = build_zip(&[("manifest.json", manifest), ("inject/style.css", css)]);

        let inspection = inspect_archive(&temp.0, &archive, "0.2.0").expect("inspection should succeed");
        assert_eq!(inspection.inject_permissions, vec!["ui:inject-css"]);
        assert_eq!(inspection.inject_files.len(), 1);

        // 未批准直接安装应被拒绝
        let err = install_archive(&temp.0, &archive, "0.2.0", &[], &BTreeMap::new(), 1_000)
            .expect_err("unapproved inject should be rejected");
        assert_eq!(err, "INJECT_APPROVAL_REQUIRED");

        // 传入匹配权限与哈希后安装成功
        let mut hashes = BTreeMap::new();
        hashes.insert(
            inspection.inject_files[0].path.clone(),
            inspection.inject_files[0].sha256.clone(),
        );
        install_archive(
            &temp.0,
            &archive,
            "0.2.0",
            &inspection.inject_permissions,
            &hashes,
            1_000,
        )
        .expect("approved install should succeed");

        let active = collect_active_css_injections(&temp.0, false);
        assert_eq!(active.items.len(), 1);
        assert!(active.disabled_for_hash_mismatch.is_empty());

        // 安全模式跳过全部注入
        let safe = collect_active_css_injections(&temp.0, true);
        assert!(safe.items.is_empty());

        // 篡改注入文件后自动停用
        fs::write(
            plugin_pkg_dir(&temp.0, "com.example.glass").join("inject/style.css"),
            b".homework-card { display: none; }",
        )
        .unwrap();
        let after_tamper = collect_active_css_injections(&temp.0, false);
        assert!(after_tamper.items.is_empty());
        assert_eq!(after_tamper.disabled_for_hash_mismatch, vec!["com.example.glass"]);
        assert!(!read_registry(&temp.0).plugins[0].enabled);
    }

    #[test]
    fn inspects_and_installs_loose_plugin_directory() {
        let temp = TempDir::new();
        let src_dir = temp.0.join("loose-plugin");
        fs::create_dir_all(src_dir.join("frontend")).unwrap();
        fs::write(
            src_dir.join("manifest.json"),
            br#"{
                "id": "com.example.loose",
                "name": "Loose",
                "version": "0.1.0",
                "permissions": ["ui:nav"],
                "frontend": { "entry": "frontend/index.html" }
            }"#,
        )
        .unwrap();
        fs::write(src_dir.join("frontend/index.html"), b"<h1>hello</h1>").unwrap();

        let store = temp.0.join("store");
        let inspection = inspect_directory(&store, &src_dir, "0.2.0").expect("directory inspection should succeed");
        assert_eq!(inspection.manifest.id, "com.example.loose");
        assert!(inspection.inject_permissions.is_empty());

        let installed =
            install_directory(&store, &src_dir, "0.2.0", &[], &BTreeMap::new(), 1_000).expect("install should succeed");
        assert!(installed.enabled);
        assert!(plugin_pkg_dir(&store, "com.example.loose")
            .join("frontend/index.html")
            .is_file());
    }

    #[test]
    fn startup_guard_triggers_safe_mode_after_three_crashes() {
        let temp = TempDir::new();
        assert!(!begin_startup_guard(&temp.0).enabled);
        assert!(!begin_startup_guard(&temp.0).enabled);
        assert!(!begin_startup_guard(&temp.0).enabled);
        assert!(begin_startup_guard(&temp.0).enabled);
        let cleared = finish_startup_guard(&temp.0).unwrap();
        assert_eq!(cleared.consecutive_crashes, 0);
    }
}
