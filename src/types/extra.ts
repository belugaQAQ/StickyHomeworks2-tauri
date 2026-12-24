export type ExtraFrontendConfig = {
  entry: string;
  navTitle?: string | null;
  navIcon?: string | null;
  settingsEntry?: string | null;
};

export type ExtraBackendConfig = {
  kind: string;
  entry: string;
};

export type ExtraInjectConfig = {
  css: string[];
  js: string[];
  targets: string[];
  reason?: string | null;
};

export type ExtraManifest = {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  minHostVersion?: string | null;
  permissions: string[];
  platforms: string[];
  frontend?: ExtraFrontendConfig | null;
  backend?: ExtraBackendConfig | null;
  inject?: ExtraInjectConfig | null;
  signature?: string | null;
};

export type InjectFileInfo = {
  path: string;
  kind: "css" | "js" | string;
  size: number;
  sha256: string;
};

export type PackageInspection = {
  manifest: ExtraManifest;
  injectPermissions: string[];
  injectFiles: InjectFileInfo[];
  alreadyInstalledVersion?: string | null;
};

export type InstalledExtra = {
  manifest: ExtraManifest;
  enabled: boolean;
  installedAt: number;
  updatedAt: number;
  approvedInjectPermissions: string[];
  approvedInjectHashes: Record<string, string>;
  injectFiles: InjectFileInfo[];
};

export type ExtraStatus = {
  safeMode: boolean;
  safeModeCli: boolean;
  safeModePersisted: boolean;
  consecutiveCrashes: number;
  plugins: InstalledExtra[];
};

export type ActiveCssInjection = {
  pluginId: string;
  filePath: string;
  content: string;
};

export type ActiveCssInjectionsResult = {
  safeMode: boolean;
  items: ActiveCssInjection[];
  disabledForHashMismatch: string[];
};

export type InjectApprovalPayload = {
  approvedInjectPermissions: string[];
  approvedInjectHashes: Record<string, string>;
};

export type ExtraHostContext = {
  title: string;
  backgroundOpacity: number;
  homeworkScale: number;
  isMobileLayout: boolean;
  isDarkTheme: boolean;
};

export const EXTRA_PERMISSION_INJECT_CSS = "ui:inject-css";
export const EXTRA_PERMISSION_INJECT_JS = "ui:inject-js";
export const EXTRA_PERMISSION_UI_NAV = "ui:nav";
export const EXTRA_PERMISSION_STORAGE_OWN = "storage:own";
export const EXTRA_PERMISSION_SETTINGS_READ = "settings:read";

export function isInjectPermission(permission: string): boolean {
  return permission === EXTRA_PERMISSION_INJECT_CSS || permission === EXTRA_PERMISSION_INJECT_JS;
}

export function getInjectPermissions(manifest: ExtraManifest): string[] {
  return manifest.permissions.filter(isInjectPermission);
}

export function hasJsInject(manifest: ExtraManifest): boolean {
  return manifest.permissions.includes(EXTRA_PERMISSION_INJECT_JS);
}

export function hasCssInject(manifest: ExtraManifest): boolean {
  return manifest.permissions.includes(EXTRA_PERMISSION_INJECT_CSS);
}
