import { computed, ref } from "vue";
import { invoke, isTauri } from "@tauri-apps/api/core";
import {
  EXTRA_PERMISSION_UI_NAV,
  type ActiveCssInjectionsResult,
  type ExtraStatus,
  type InjectApprovalPayload,
  type InstalledExtra,
  type PackageInspection,
} from "../types/extra";
import { applyActiveCssInjections, clearAllCssInjections } from "./extra-injector";

const emptyStatus: ExtraStatus = {
  safeMode: false,
  safeModeCli: false,
  safeModePersisted: false,
  consecutiveCrashes: 0,
  plugins: [],
};

export const extraStatus = ref<ExtraStatus>({ ...emptyStatus });

export const activeNavExtras = computed(() => {
  if (extraStatus.value.safeMode) return [];
  return extraStatus.value.plugins.filter(
    (plugin) =>
      plugin.enabled &&
      Boolean(plugin.manifest.frontend?.entry) &&
      plugin.manifest.permissions.includes(EXTRA_PERMISSION_UI_NAV),
  );
});

export function findExtraPlugin(pluginId: string): InstalledExtra | undefined {
  return extraStatus.value.plugins.find((plugin) => plugin.manifest.id === pluginId);
}

export function usesHttpCustomProtocol(): boolean {
  const origin = window.location.origin;
  if (origin.startsWith("http://tauri.localhost") || origin.startsWith("https://tauri.localhost")) return true;
  // tauri dev 下 origin 是 http://localhost:1420，需按平台判断 Windows / Android 使用 http://extra.localhost。
  const userAgent = navigator.userAgent;
  return userAgent.includes("Windows") || userAgent.includes("Android");
}

export function resolveExtraOrigin(): string {
  return usesHttpCustomProtocol() ? "http://extra.localhost" : "extra://localhost";
}

export function resolveExtraAssetUrl(pluginId: string, manifestRelativePath: string): string {
  const stripped = manifestRelativePath.replace(/^frontend\//, "").replace(/^\/+/, "");
  return `${resolveExtraOrigin()}/${encodeURIComponent(pluginId)}/${stripped}`;
}

export function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const chunk = bytes.subarray(i, i + chunkSize);
    binary += String.fromCharCode(...chunk);
  }
  return btoa(binary);
}

export async function refreshExtraStatus(): Promise<ExtraStatus> {
  if (!isTauri()) {
    extraStatus.value = { ...emptyStatus };
    return extraStatus.value;
  }
  extraStatus.value = await invoke<ExtraStatus>("extra_status");
  return extraStatus.value;
}

export async function syncExtraCssInjections(): Promise<ActiveCssInjectionsResult> {
  if (!isTauri()) {
    clearAllCssInjections();
    return { safeMode: false, items: [] };
  }
  const result = await invoke<ActiveCssInjectionsResult>("extra_active_css_injections");
  applyActiveCssInjections(result.items);
  return result;
}

export async function initializeExtraRuntime(): Promise<void> {
  if (!isTauri()) return;
  await refreshExtraStatus();
  await syncExtraCssInjections();
}

export async function markExtraStartupOk(): Promise<void> {
  if (!isTauri()) return;
  await invoke("extra_mark_startup_ok");
}

export async function setExtraSafeMode(enabled: boolean): Promise<ExtraStatus> {
  if (!isTauri()) return extraStatus.value;
  extraStatus.value = await invoke<ExtraStatus>("extra_set_safe_mode", { enabled });
  await syncExtraCssInjections();
  return extraStatus.value;
}

export async function inspectExtraPackage(packageBase64: string): Promise<PackageInspection> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中安装。");
  return invoke<PackageInspection>("extra_inspect_package", { packageBase64 });
}

export async function inspectExtraPackagePath(path: string): Promise<PackageInspection> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中安装。");
  return invoke<PackageInspection>("extra_inspect_package_path", { path });
}

export async function inspectExtraDirectory(dirPath: string): Promise<PackageInspection> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中安装。");
  return invoke<PackageInspection>("extra_inspect_directory", { dirPath });
}

export async function inspectInstalledExtra(pluginId: string): Promise<PackageInspection> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中管理。");
  return invoke<PackageInspection>("extra_inspect_installed", { pluginId });
}

async function runInstallCommand(
  command: string,
  args: Record<string, unknown>,
  approval?: InjectApprovalPayload,
): Promise<InstalledExtra> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中安装。");
  const installed = await invoke<InstalledExtra>(command, {
    ...args,
    approvedInjectPermissions: approval?.approvedInjectPermissions,
    approvedInjectHashes: approval?.approvedInjectHashes,
  });
  await refreshExtraStatus();
  await syncExtraCssInjections();
  return installed;
}

export function installExtraPackage(packageBase64: string, approval?: InjectApprovalPayload): Promise<InstalledExtra> {
  return runInstallCommand("extra_install_package", { packageBase64 }, approval);
}

export function installExtraPackagePath(path: string, approval?: InjectApprovalPayload): Promise<InstalledExtra> {
  return runInstallCommand("extra_install_package_path", { path }, approval);
}

export function installExtraDirectory(dirPath: string, approval?: InjectApprovalPayload): Promise<InstalledExtra> {
  return runInstallCommand("extra_install_directory", { dirPath }, approval);
}

export async function setExtraEnabled(
  pluginId: string,
  enabled: boolean,
  approval?: InjectApprovalPayload,
): Promise<InstalledExtra> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中管理。");
  const updated = await invoke<InstalledExtra>("extra_set_enabled", {
    pluginId,
    enabled,
    approvedInjectPermissions: approval?.approvedInjectPermissions,
    approvedInjectHashes: approval?.approvedInjectHashes,
  });
  await refreshExtraStatus();
  await syncExtraCssInjections();
  return updated;
}

export async function uninstallExtraPlugin(pluginId: string): Promise<void> {
  if (!isTauri()) throw new Error("扩展仅可在 Tauri 应用中管理。");
  await invoke("extra_uninstall", { pluginId });
  await refreshExtraStatus();
  await syncExtraCssInjections();
}

export async function extraStorageGet(pluginId: string, key: string): Promise<unknown> {
  if (!isTauri()) return null;
  return invoke<unknown>("extra_storage_get", { pluginId, key });
}

export async function extraStorageSet(pluginId: string, key: string, value: unknown): Promise<void> {
  if (!isTauri()) return;
  await invoke("extra_storage_set", { pluginId, key, value: value === undefined ? null : value });
}

export async function extraLogEvent(pluginId: string, level: string, message: string): Promise<void> {
  if (!isTauri()) return;
  await invoke("extra_log_event", { pluginId, level, message });
}

export async function extraBackendCall(pluginId: string, method: string, params?: unknown): Promise<unknown> {
  if (!isTauri()) throw new Error("扩展后端仅可在 Tauri 应用中运行。");
  return invoke<unknown>("extra_backend_call", {
    pluginId,
    method,
    params: params === undefined ? null : params,
  });
}
