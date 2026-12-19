use std::fs;
use std::path::Path;

fn main() {
    let package_json_path = Path::new("../package.json");
    println!("cargo:rerun-if-changed={}", package_json_path.display());

    let raw = fs::read_to_string(package_json_path)
        .expect("failed to read ../package.json for app metadata");
    let parsed: serde_json::Value =
        serde_json::from_str(&raw).expect("failed to parse ../package.json as JSON");
    let codename = parsed
        .get("codename")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .expect("../package.json must contain a non-empty string \"codename\"");

    println!("cargo:rustc-env=APP_CODENAME={codename}");
    tauri_build::build()
}
