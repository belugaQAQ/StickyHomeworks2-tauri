<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import { isTauri } from "@tauri-apps/api/core";
import { open as openNativeDialog } from "@tauri-apps/plugin-dialog";
import { M3eSnackbar } from "@m3e/web/all";
import { useAppContext } from "../app-context";
import { hideWebKitGtkDialog, useWebKitGtkDialogExit } from "../composables/useWebKitGtkDialogExit";
import ExtraInjectConfirmDialog from "../components/ExtraInjectConfirmDialog.vue";
import {
  arrayBufferToBase64,
  extraStatus,
  inspectExtraDirectory,
  inspectExtraPackage,
  inspectExtraPackagePath,
  inspectInstalledExtra,
  installExtraDirectory,
  installExtraPackage,
  installExtraPackagePath,
  refreshExtraStatus,
  setExtraEnabled,
  setExtraSafeMode,
  uninstallExtraPlugin,
} from "../services/extra";
import { logError, logInfo } from "../services/logging";
import {
  EXTRA_PERMISSION_INJECT_JS,
  EXTRA_PERMISSION_UI_NAV,
  hasCssInject,
  hasJsInject,
  type InjectApprovalPayload,
  type InstalledExtra,
  type PackageInspection,
} from "../types/extra";
import { describeError } from "../utils/error-message";
import "../styles/settings-view.css";

type SwitchElement = HTMLElement & { checked: boolean };
type DialogElement = HTMLElement & { show: () => void; hide: () => void };

const router = useRouter();
const { isMobileRuntime } = useAppContext();
const fileInput = ref<HTMLInputElement | null>(null);
const injectDialog = ref<InstanceType<typeof ExtraInjectConfirmDialog> | null>(null);
const looseWarningDialog = ref<DialogElement | null>(null);
const uninstallDialog = ref<DialogElement | null>(null);
useWebKitGtkDialogExit(looseWarningDialog);
useWebKitGtkDialogExit(uninstallDialog);
const pendingUninstall = ref<InstalledExtra | null>(null);
const isBusy = ref(false);
const localError = ref("");

const plugins = computed(() => extraStatus.value.plugins);
const safeMode = computed(() => extraStatus.value.safeMode);

function canOpenPage(plugin: InstalledExtra): boolean {
  return (
    !safeMode.value &&
    plugin.enabled &&
    Boolean(plugin.manifest.frontend?.entry) &&
    plugin.manifest.permissions.includes(EXTRA_PERMISSION_UI_NAV)
  );
}

async function confirmAndInstall(
  inspection: PackageInspection,
  doInstall: (approval?: InjectApprovalPayload) => Promise<InstalledExtra>,
) {
  if (inspection.injectPermissions.includes(EXTRA_PERMISSION_INJECT_JS)) {
    const approval = await injectDialog.value?.open({
      mode: "install",
      manifest: inspection.manifest,
      injectPermissions: inspection.injectPermissions,
      injectFiles: inspection.injectFiles,
      alreadyInstalledVersion: inspection.alreadyInstalledVersion,
    });
    if (!approval) {
      M3eSnackbar.open("已取消安装。");
      return;
    }
    await doInstall(approval);
  } else {
    await doInstall();
  }

  if (inspection.alreadyInstalledVersion) {
    M3eSnackbar.open(
      `已将 ${inspection.manifest.name} 从 v${inspection.alreadyInstalledVersion} 更新至 v${inspection.manifest.version}。`,
    );
  } else {
    M3eSnackbar.open(`已安装扩展 ${inspection.manifest.name} v${inspection.manifest.version}。`);
  }
}

async function triggerSelectNexPackage() {
  if (!isTauri()) {
    M3eSnackbar.open("扩展仅可在 Tauri 应用中安装。");
    return;
  }
  if (isBusy.value) return;
  localError.value = "";
  void logInfo("extra.install.select-nex", "已请求选择 .nex 扩展包");

  if (isMobileRuntime.value) {
    fileInput.value?.click();
    return;
  }

  try {
    const selected = await openNativeDialog({
      title: "选择 .nex 扩展包",
      multiple: false,
      directory: false,
      filters: [{ name: "NEX 扩展包", extensions: ["nex"] }],
    });
    if (!selected || Array.isArray(selected)) return;

    isBusy.value = true;
    const inspection = await inspectExtraPackagePath(selected);
    await confirmAndInstall(inspection, (approval) => installExtraPackagePath(selected, approval));
  } catch (error) {
    const message = describeError(error, "选择或安装 .nex 扩展包失败");
    localError.value = message;
    M3eSnackbar.open(message);
    void logError("extra.install.nex.failure", error);
  } finally {
    isBusy.value = false;
  }
}

function triggerSelectDirectory() {
  if (!isTauri()) {
    M3eSnackbar.open("扩展仅可在 Tauri 应用中安装。");
    return;
  }
  if (isBusy.value) return;
  if (isMobileRuntime.value) {
    M3eSnackbar.open("移动端暂不支持直接导入松散目录，请使用 .nex 扩展包。");
    return;
  }
  localError.value = "";
  void logInfo("extra.install.select-dir.warn", "已打开松散扩展目录安全提醒");
  looseWarningDialog.value?.show();
}

async function cancelLooseDirectoryWarning() {
  await hideWebKitGtkDialog(looseWarningDialog.value);
}

async function confirmSelectDirectory() {
  await hideWebKitGtkDialog(looseWarningDialog.value);
  if (isBusy.value) return;
  void logInfo("extra.install.select-dir", "已确认风险并请求选择松散扩展目录");

  try {
    const selected = await openNativeDialog({
      title: "选择松散扩展目录（含 manifest.json）",
      multiple: false,
      directory: true,
    });
    if (!selected || Array.isArray(selected)) return;

    isBusy.value = true;
    const inspection = await inspectExtraDirectory(selected);
    await confirmAndInstall(inspection, (approval) => installExtraDirectory(selected, approval));
  } catch (error) {
    const message = describeError(error, "导入松散扩展目录失败");
    localError.value = message;
    M3eSnackbar.open(message);
    void logError("extra.install.dir.failure", error);
  } finally {
    isBusy.value = false;
  }
}

async function handlePackageSelected(event: Event) {
  const input = event.currentTarget as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;

  isBusy.value = true;
  localError.value = "";
  try {
    const buffer = await file.arrayBuffer();
    const packageBase64 = arrayBufferToBase64(buffer);
    const inspection = await inspectExtraPackage(packageBase64);
    await confirmAndInstall(inspection, (approval) => installExtraPackage(packageBase64, approval));
  } catch (error) {
    const message = describeError(error, "安装 .nex 扩展包失败");
    localError.value = message;
    M3eSnackbar.open(message);
    void logError("extra.install.failure", error);
  } finally {
    isBusy.value = false;
  }
}

async function toggleSafeMode(event: Event) {
  const enabled = (event.currentTarget as SwitchElement).checked;
  isBusy.value = true;
  localError.value = "";
  try {
    await setExtraSafeMode(enabled);
    M3eSnackbar.open(enabled ? "已开启安全模式，已暂停全部扩展与注入。" : "已关闭安全模式。");
  } catch (error) {
    localError.value = describeError(error, "切换安全模式失败");
    void logError("extra.safe-mode.failure", error);
  } finally {
    isBusy.value = false;
  }
}

async function togglePluginEnabled(plugin: InstalledExtra, event: Event) {
  const targetEnabled = (event.currentTarget as SwitchElement).checked;
  isBusy.value = true;
  localError.value = "";
  try {
    if (!targetEnabled) {
      await setExtraEnabled(plugin.manifest.id, false);
      M3eSnackbar.open(`已停用 ${plugin.manifest.name}。`);
      return;
    }

    try {
      await setExtraEnabled(plugin.manifest.id, true);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (!message.includes("INJECT_APPROVAL_REQUIRED")) {
        throw error;
      }
      const inspection = await inspectInstalledExtra(plugin.manifest.id);
      const approval = await injectDialog.value?.open({
        mode: "enable",
        manifest: inspection.manifest,
        injectPermissions: inspection.injectPermissions,
        injectFiles: inspection.injectFiles,
      });
      if (!approval) {
        (event.currentTarget as SwitchElement).checked = false;
        return;
      }
      await setExtraEnabled(plugin.manifest.id, true, approval);
    }
    M3eSnackbar.open(`已启用 ${plugin.manifest.name}。`);
  } catch (error) {
    (event.currentTarget as SwitchElement).checked = plugin.enabled;
    localError.value = describeError(error, "更新扩展状态失败");
    void logError("extra.toggle.failure", error);
  } finally {
    isBusy.value = false;
  }
}

function requestUninstall(plugin: InstalledExtra) {
  if (isBusy.value) return;
  pendingUninstall.value = plugin;
  uninstallDialog.value?.show();
}

async function cancelUninstall() {
  await hideWebKitGtkDialog(uninstallDialog.value);
  pendingUninstall.value = null;
}

async function confirmUninstall() {
  const plugin = pendingUninstall.value;
  if (!plugin || isBusy.value) return;
  isBusy.value = true;
  localError.value = "";
  try {
    await uninstallExtraPlugin(plugin.manifest.id);
    await hideWebKitGtkDialog(uninstallDialog.value);
    pendingUninstall.value = null;
    M3eSnackbar.open(`已卸载 ${plugin.manifest.name}。`);
  } catch (error) {
    localError.value = describeError(error, "卸载扩展失败");
    void logError("extra.uninstall.failure", error);
  } finally {
    isBusy.value = false;
  }
}

function openPluginPage(plugin: InstalledExtra) {
  void router.push(`/extra/${encodeURIComponent(plugin.manifest.id)}`);
}

onMounted(() => {
  void refreshExtraStatus().catch((error) => {
    localError.value = describeError(error, "读取扩展列表失败");
  });
});
</script>

<template>
  <p v-if="!isTauri()" class="settings-import__notice" role="status">扩展管理仅可在 Tauri 应用中使用。</p>

  <!-- 移动端回退用的隐藏文件选择框，放在 m3e-list 外避免被裁剪或拦截点击 -->
  <input ref="fileInput" class="settings-file-input" type="file" accept=".nex" @change="handlePackageSelected" />

  <m3e-list class="settings-control-list">
    <m3e-list-item class="settings-control-list__item">
      安全模式
      <span slot="supporting-text">
        {{
          extraStatus.safeModeCli
            ? "当前由 --safe-mode 启动参数强制开启；全部扩展与注入均已暂停。"
            : "开启后将暂时禁用所有插件，用于排查界面异常。"
        }}
      </span>
      <m3e-switch
        slot="trailing"
        icons="selected"
        :checked="extraStatus.safeModePersisted"
        :disabled="!isTauri() || isBusy"
        @change="toggleSafeMode"
      ></m3e-switch>
    </m3e-list-item>
    <m3e-divider inset></m3e-divider>
    <m3e-list-item class="settings-control-list__item">
      安装 .nex 扩展包
      <span slot="supporting-text"
        >支持全平台 .nex 扩展包</span
      >
      <m3e-button slot="trailing" variant="outlined" :disabled="!isTauri() || isBusy" @click="triggerSelectNexPackage">
        <m3e-icon slot="icon" name="upload_file"></m3e-icon>
        选择 .nex
      </m3e-button>
    </m3e-list-item>
    <m3e-divider inset></m3e-divider>
    <m3e-list-item class="settings-control-list__item">
      导入松散扩展包
      <span slot="supporting-text">选择根目录包含 manifest.json 的扩展文件夹</span>
      <m3e-button
        slot="trailing"
        variant="outlined"
        :disabled="!isTauri() || isMobileRuntime || isBusy"
        @click="triggerSelectDirectory"
      >
        <m3e-icon slot="icon" name="folder_open"></m3e-icon>
        选择目录
      </m3e-button>
    </m3e-list-item>
  </m3e-list>

  <section class="settings-group settings-extras" aria-labelledby="settings-extras-list-title">
    <m3e-heading id="settings-extras-list-title" variant="title" size="large" level="2">
      已安装扩展 ({{ plugins.length }})
    </m3e-heading>

    <p v-if="plugins.length === 0" class="settings-extras__empty">尚未安装任何 扩展。</p>

    <div v-else class="settings-extras__list">
      <m3e-card v-for="plugin in plugins" :key="plugin.manifest.id" variant="outlined" class="settings-extras__card">
        <div slot="content" class="settings-extras__card-body">
          <div class="settings-extras__card-header">
            <div class="settings-extras__identity">
              <strong>{{ plugin.manifest.name }}</strong>
              <code>{{ plugin.manifest.id }}</code>
              <span>v{{ plugin.manifest.version }}</span>
              <span v-if="hasJsInject(plugin.manifest)" class="extra-badge extra-badge--critical">
                已声明脚本注入
              </span>
              <span v-else-if="hasCssInject(plugin.manifest)" class="extra-badge extra-badge--warning">
                已声明样式注入
              </span>
            </div>
            <m3e-switch
              icons="selected"
              :checked="plugin.enabled"
              :disabled="!isTauri() || isBusy"
              @change="togglePluginEnabled(plugin, $event)"
            ></m3e-switch>
          </div>

          <p v-if="plugin.manifest.description" class="settings-extras__desc">
            {{ plugin.manifest.description }}
          </p>

          <div v-if="plugin.manifest.permissions.length > 0" class="settings-chip-set">
            <m3e-chip v-for="permission in plugin.manifest.permissions" :key="permission">{{ permission }}</m3e-chip>
          </div>

          <div class="settings-extras__actions">
            <m3e-button v-if="canOpenPage(plugin)" variant="tonal" @click="openPluginPage(plugin)">
              <m3e-icon slot="icon" name="open_in_new"></m3e-icon>
              打开页面
            </m3e-button>
            <m3e-button variant="text" :disabled="isBusy" @click="requestUninstall(plugin)">
              <m3e-icon slot="icon" name="delete"></m3e-icon>
              卸载
            </m3e-button>
          </div>
        </div>
      </m3e-card>
    </div>
  </section>

  <p v-if="localError" class="editor-error" role="alert">{{ localError }}</p>

  <ExtraInjectConfirmDialog ref="injectDialog" />

  <m3e-dialog ref="looseWarningDialog" alert disable-close>
    <m3e-heading slot="header" variant="headline" size="small" level="2">导入松散扩展目录？</m3e-heading>
    <div class="extra-inject-dialog__body">
      <m3e-callout variant="tertiary" shape="rounded" role="alert">
        <m3e-icon slot="icon" name="warning"></m3e-icon>
        <span slot="label">安全提醒</span>
        松散扩展包未经打包与签名校验，可能存在开发者未知的Bugs或经过他人修改。请仅用于本地开发调试，或确认该目录来自你完全信任的来源。
      </m3e-callout>
    </div>
    <div slot="actions" end>
      <m3e-button variant="text" @click="cancelLooseDirectoryWarning">取消</m3e-button>
      <m3e-button variant="filled" @click="confirmSelectDirectory">无视风险，继续安装</m3e-button>
    </div>
  </m3e-dialog>

  <m3e-dialog ref="uninstallDialog" alert disable-close>
    <m3e-heading slot="header" variant="headline" size="small" level="2">卸载扩展？</m3e-heading>
    <p v-if="pendingUninstall" class="settings-extras__desc">
      将卸载 <strong>{{ pendingUninstall.manifest.name }}</strong
      >（<code>{{ pendingUninstall.manifest.id }}</code
      >），并一并删除该扩展的私有数据目录。此操作无法撤销。
    </p>
    <div slot="actions" end>
      <m3e-button variant="text" :disabled="isBusy" @click="cancelUninstall">取消</m3e-button>
      <m3e-button variant="filled" :disabled="isBusy" @click="confirmUninstall">卸载</m3e-button>
    </div>
  </m3e-dialog>
</template>
