/**
 * 将根目录 package.json 的版本号同步到 src-tauri/Cargo.toml，并校验 codename 字段。
 * （src-tauri/tauri.conf.json 已通过 `"version": "../package.json"` 直接引用 package.json。）
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const projectRoot = fileURLToPath(new URL("..", import.meta.url));
const packageJsonPath = join(projectRoot, "package.json");
const cargoTomlPath = join(projectRoot, "src-tauri", "Cargo.toml");

const packageJson = JSON.parse(readFileSync(packageJsonPath, "utf8"));
const version = typeof packageJson.version === "string" ? packageJson.version.trim() : "";
const codename = typeof packageJson.codename === "string" ? packageJson.codename.trim() : "";

if (!version) {
  console.error("package.json 缺少有效的 version 字段");
  process.exit(1);
}
if (!codename) {
  console.error("package.json 缺少有效的 codename 字段");
  process.exit(1);
}

const cargoToml = readFileSync(cargoTomlPath, "utf8");
const packageSectionPattern = /(\[package\][\s\S]*?^version\s*=\s*")[^"]*(")/m;
if (!packageSectionPattern.test(cargoToml)) {
  console.error("未在 src-tauri/Cargo.toml 的 [package] 段找到 version 字段");
  process.exit(1);
}

const nextCargoToml = cargoToml.replace(packageSectionPattern, `$1${version}$2`);
if (nextCargoToml !== cargoToml) {
  writeFileSync(cargoTomlPath, nextCargoToml, "utf8");
  console.log(`已同步 src-tauri/Cargo.toml 版本号为 ${version}（代号：${codename}）`);
} else {
  console.log(`src-tauri/Cargo.toml 版本号已是 ${version}（代号：${codename}）`);
}
