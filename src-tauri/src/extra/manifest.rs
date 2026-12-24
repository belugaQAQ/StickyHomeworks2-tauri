//! Extra 插件清单（`manifest.json`）数据结构与安全校验。

use serde::{Deserialize, Serialize};

pub(crate) const PERMISSION_INJECT_CSS: &str = "ui:inject-css";
pub(crate) const PERMISSION_INJECT_JS: &str = "ui:inject-js";
pub(crate) const PERMISSION_UI_NAV: &str = "ui:nav";
pub(crate) const PERMISSION_STORAGE_OWN: &str = "storage:own";
pub(crate) const PERMISSION_SETTINGS_READ: &str = "settings:read";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExtraManifest {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) description: String,
    #[serde(default)]
    pub(crate) author: String,
    #[serde(default)]
    pub(crate) min_host_version: Option<String>,
    #[serde(default)]
    pub(crate) permissions: Vec<String>,
    #[serde(default)]
    pub(crate) platforms: Vec<String>,
    #[serde(default)]
    pub(crate) frontend: Option<FrontendConfig>,
    #[serde(default)]
    pub(crate) backend: Option<BackendConfig>,
    #[serde(default)]
    pub(crate) inject: Option<InjectConfig>,
    /// 预留给后续插件市场开发者签名验签；第一版不做强制验签。
    #[serde(default)]
    pub(crate) signature: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FrontendConfig {
    pub(crate) entry: String,
    #[serde(default)]
    pub(crate) nav_title: Option<String>,
    #[serde(default)]
    pub(crate) nav_icon: Option<String>,
    #[serde(default)]
    pub(crate) settings_entry: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackendConfig {
    pub(crate) kind: String,
    pub(crate) entry: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InjectConfig {
    #[serde(default)]
    pub(crate) css: Vec<String>,
    #[serde(default)]
    pub(crate) js: Vec<String>,
    #[serde(default = "default_inject_targets")]
    pub(crate) targets: Vec<String>,
    #[serde(default)]
    pub(crate) reason: Option<String>,
}

fn default_inject_targets() -> Vec<String> {
    vec!["main".to_owned()]
}

impl ExtraManifest {
    pub(crate) fn validate(&mut self, host_version: &str) -> Result<(), String> {
        self.id = self.id.trim().to_owned();
        self.name = self.name.trim().to_owned();
        self.version = self.version.trim().to_owned();

        validate_plugin_id(&self.id)?;
        if self.name.is_empty() {
            return Err("插件名称不能为空".to_owned());
        }
        if self.version.is_empty() {
            return Err("插件版本不能为空".to_owned());
        }

        if let Some(min_version) = self.min_host_version.as_deref() {
            let min_version = min_version.trim();
            if !min_version.is_empty() && compare_semver(host_version, min_version) == Some(std::cmp::Ordering::Less) {
                return Err(format!(
                    "插件要求宿主版本 >= {min_version}，当前版本为 {host_version}"
                ));
            }
        }

        self.permissions = normalize_unique(&self.permissions);

        if let Some(frontend) = &mut self.frontend {
            frontend.entry = validate_relative_path(&frontend.entry, Some("frontend/"))?;
            if let Some(settings_entry) = &mut frontend.settings_entry {
                let trimmed = settings_entry.trim();
                if trimmed.is_empty() {
                    frontend.settings_entry = None;
                } else {
                    *settings_entry = validate_relative_path(trimmed, Some("frontend/"))?;
                }
            }
        }

        if let Some(backend) = &mut self.backend {
            backend.kind = backend.kind.trim().to_ascii_lowercase();
            if backend.kind != "quickjs" {
                return Err(format!("暂不支持的后端运行时类型：{}", backend.kind));
            }
            backend.entry = validate_relative_path(&backend.entry, Some("backend/"))?;
        }

        let has_css_perm = self.has_permission(PERMISSION_INJECT_CSS);
        let has_js_perm = self.has_permission(PERMISSION_INJECT_JS);

        if let Some(inject) = &mut self.inject {
            inject.css = validate_inject_list(&inject.css, "inject/")?;
            inject.js = validate_inject_list(&inject.js, "inject/")?;
            if inject.targets.is_empty() {
                inject.targets = default_inject_targets();
            } else {
                inject.targets = normalize_unique(&inject.targets);
                for target in &inject.targets {
                    if target != "main" {
                        return Err(format!("暂不支持的注入目标窗口：{target}"));
                    }
                }
            }
            if !inject.css.is_empty() && !has_css_perm {
                return Err(format!(
                    "插件包含 inject.css 文件，但未在 permissions 中声明 {PERMISSION_INJECT_CSS}"
                ));
            }
            if !inject.js.is_empty() && !has_js_perm {
                return Err(format!(
                    "插件包含 inject.js 文件，但未在 permissions 中声明 {PERMISSION_INJECT_JS}"
                ));
            }
        } else if has_css_perm || has_js_perm {
            return Err("声明了注入权限的插件必须提供 inject 配置并显式列出注入文件".to_owned());
        }

        if has_css_perm && self.inject.as_ref().is_none_or(|inject| inject.css.is_empty()) {
            return Err(format!("声明了 {PERMISSION_INJECT_CSS} 但未在 inject.css 中列出文件"));
        }
        if has_js_perm && self.inject.as_ref().is_none_or(|inject| inject.js.is_empty()) {
            return Err(format!("声明了 {PERMISSION_INJECT_JS} 但未在 inject.js 中列出文件"));
        }

        Ok(())
    }

    pub(crate) fn has_permission(&self, permission: &str) -> bool {
        self.permissions.iter().any(|item| item == permission)
    }

    pub(crate) fn inject_permissions(&self) -> Vec<String> {
        let mut list = Vec::new();
        if self.has_permission(PERMISSION_INJECT_CSS) {
            list.push(PERMISSION_INJECT_CSS.to_owned());
        }
        if self.has_permission(PERMISSION_INJECT_JS) {
            list.push(PERMISSION_INJECT_JS.to_owned());
        }
        list
    }

    pub(crate) fn has_inject(&self) -> bool {
        self.has_permission(PERMISSION_INJECT_CSS) || self.has_permission(PERMISSION_INJECT_JS)
    }

    #[allow(dead_code)]
    pub(crate) fn has_js_inject(&self) -> bool {
        self.has_permission(PERMISSION_INJECT_JS)
    }
}

pub(crate) fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.len() < 3 || id.len() > 64 {
        return Err("插件 ID 长度必须在 3～64 个字符之间".to_owned());
    }
    if id.contains("..") {
        return Err("插件 ID 不能包含连续点号".to_owned());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_')
    {
        return Err("插件 ID 仅允许小写字母、数字、点、短横线和下划线".to_owned());
    }
    Ok(())
}

pub(crate) fn validate_relative_path(raw: &str, required_prefix: Option<&str>) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_owned());
    }
    if trimmed.contains('\\') || trimmed.contains(':') || trimmed.starts_with('/') {
        return Err(format!("不允许的插件内路径：{trimmed}"));
    }
    if trimmed.contains("://") {
        return Err(format!("禁止引用远程 URL：{trimmed}"));
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..") {
        return Err(format!("插件内路径不合法：{trimmed}"));
    }
    if let Some(prefix) = required_prefix {
        if !trimmed.starts_with(prefix) {
            return Err(format!("路径 {trimmed} 必须位于 {prefix} 目录下"));
        }
    }
    Ok(trimmed.to_owned())
}

fn validate_inject_list(paths: &[String], required_prefix: &str) -> Result<Vec<String>, String> {
    let mut normalized = Vec::new();
    for raw in paths {
        let valid = validate_relative_path(raw, Some(required_prefix))?;
        if !normalized.iter().any(|existing| existing == &valid) {
            normalized.push(valid);
        }
    }
    Ok(normalized)
}

fn normalize_unique(values: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in values {
        let value = raw.trim();
        if !value.is_empty() && !out.iter().any(|item| item == value) {
            out.push(value.to_owned());
        }
    }
    out
}

fn compare_semver(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    let parse = |value: &str| -> Option<[u64; 3]> {
        let core = value.split(['-', '+']).next()?;
        let mut iter = core.split('.');
        let major = iter.next()?.parse::<u64>().ok()?;
        let minor = iter.next().unwrap_or("0").parse::<u64>().ok()?;
        let patch = iter.next().unwrap_or("0").parse::<u64>().ok()?;
        Some([major, minor, patch])
    };
    let lhs = parse(left)?;
    let rhs = parse(right)?;
    Some(lhs.cmp(&rhs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_basic_frontend_manifest() {
        let mut manifest: ExtraManifest = serde_json::from_value(json!({
            "id": "com.example.countdown",
            "name": "倒计时",
            "version": "0.1.0",
            "minHostVersion": "0.2.0",
            "permissions": ["ui:nav", "storage:own", "ui:nav"],
            "frontend": { "entry": "frontend/index.html", "navTitle": "倒计时" }
        }))
        .unwrap();

        manifest.validate("0.2.0").expect("manifest should be valid");
        assert_eq!(manifest.permissions, vec!["ui:nav", "storage:own"]);
        assert!(!manifest.has_inject());
    }

    #[test]
    fn rejects_inject_files_without_explicit_permission() {
        let mut manifest: ExtraManifest = serde_json::from_value(json!({
            "id": "com.example.theme",
            "name": "主题",
            "version": "0.1.0",
            "permissions": [],
            "inject": { "css": ["inject/style.css"] }
        }))
        .unwrap();

        assert!(manifest.validate("0.2.0").is_err());
    }

    #[test]
    fn rejects_path_traversal_and_remote_urls() {
        assert!(validate_relative_path("../secret.js", Some("inject/")).is_err());
        assert!(validate_relative_path("https://evil.test/a.js", Some("inject/")).is_err());
        assert!(validate_relative_path("frontend/a.css", Some("inject/")).is_err());
        assert!(validate_plugin_id("../bad").is_err());
        assert!(validate_plugin_id("BadUpper").is_err());
    }
}
