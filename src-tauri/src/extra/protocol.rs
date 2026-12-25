//! `extra://` 自定义协议：只读托管已启用扩展的 `pkg/frontend/` 静态资源。

use std::fs;
use std::path::Path;

use tauri::http::{header, Request, Response, StatusCode};

use super::manifest::{validate_plugin_id, validate_relative_path};
use super::registry::{plugin_pkg_dir, read_registry};

const EXTRA_SANDBOX_CSP: &str = "default-src 'self' data: blob:; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob:; connect-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'";

/// 解析跨端自定义协议请求路径：
/// - `extra://<plugin-id>/<path>`（host 为 plugin-id）
/// - `extra://localhost/<plugin-id>/<path>` 或 `http://extra.localhost/<plugin-id>/<path>`
pub(crate) fn handle_extra_protocol(
    extras_root: &Path,
    safe_mode: bool,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    if safe_mode {
        return text_response(StatusCode::FORBIDDEN, "safe mode enabled");
    }

    let uri = request.uri();
    let Some((plugin_id, rel_path)) = parse_request_target(uri.host(), uri.path()) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid extra url");
    };

    if validate_plugin_id(&plugin_id).is_err() {
        return text_response(StatusCode::BAD_REQUEST, "invalid plugin id");
    }
    let Ok(safe_rel_path) = validate_relative_path(&rel_path, None) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid asset path");
    };

    let registry = read_registry(extras_root);
    let Some(plugin) = registry.plugins.iter().find(|item| item.manifest.id == plugin_id) else {
        return text_response(StatusCode::NOT_FOUND, "plugin not found");
    };
    if !plugin.enabled {
        return text_response(StatusCode::FORBIDDEN, "plugin disabled");
    }

    let frontend_root = plugin_pkg_dir(extras_root, &plugin_id).join("frontend");
    let Ok(canonical_root) = fs::canonicalize(&frontend_root) else {
        return text_response(StatusCode::NOT_FOUND, "frontend directory missing");
    };
    let candidate = frontend_root.join(&safe_rel_path);
    let Ok(canonical_file) = fs::canonicalize(&candidate) else {
        return text_response(StatusCode::NOT_FOUND, "asset not found");
    };
    if !canonical_file.starts_with(&canonical_root) || !canonical_file.is_file() {
        return text_response(StatusCode::FORBIDDEN, "access denied");
    }

    let Ok(body) = fs::read(&canonical_file) else {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to read asset");
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type_for(&canonical_file))
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_SECURITY_POLICY, EXTRA_SANDBOX_CSP)
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_else(|_| text_response(StatusCode::INTERNAL_SERVER_ERROR, "response error"))
}

fn parse_request_target(host: Option<&str>, raw_path: &str) -> Option<(String, String)> {
    let trimmed_path = raw_path.trim_start_matches('/');
    match host {
        Some(h) if !h.is_empty() && h != "localhost" && h != "extra.localhost" => {
            if trimmed_path.is_empty() {
                None
            } else {
                Some((h.to_owned(), trimmed_path.to_owned()))
            }
        }
        _ => {
            let (plugin_id, rest) = trimmed_path.split_once('/')?;
            if plugin_id.is_empty() || rest.is_empty() {
                None
            } else {
                Some((plugin_id.to_owned(), rest.to_owned()))
            }
        }
    }
}

fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs" | "cjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn text_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header("X-Content-Type-Options", "nosniff")
        .body(message.as_bytes().to_vec())
        .expect("static response should build")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cross_platform_extra_urls() {
        assert_eq!(
            parse_request_target(Some("com.example.demo"), "/index.html"),
            Some(("com.example.demo".to_owned(), "index.html".to_owned()))
        );
        assert_eq!(
            parse_request_target(Some("localhost"), "/com.example.demo/assets/app.js"),
            Some(("com.example.demo".to_owned(), "assets/app.js".to_owned()))
        );
        assert_eq!(
            parse_request_target(Some("extra.localhost"), "/com.example.demo/index.html"),
            Some(("com.example.demo".to_owned(), "index.html".to_owned()))
        );
        assert_eq!(parse_request_target(Some("localhost"), "/only-id"), None);
    }

    #[test]
    fn sandbox_csp_blocks_direct_network_and_eval() {
        assert!(EXTRA_SANDBOX_CSP.contains("connect-src 'none'"));
        assert!(EXTRA_SANDBOX_CSP.contains("script-src 'self'"));
        assert!(EXTRA_SANDBOX_CSP.contains("object-src 'none'"));
        assert!(!EXTRA_SANDBOX_CSP.contains("unsafe-eval"));
    }
}
