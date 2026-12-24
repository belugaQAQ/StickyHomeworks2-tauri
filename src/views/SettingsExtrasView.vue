<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import { isTauri } from "@tauri-apps/api/core";
import { open as openNativeDialog } from "@tauri-apps/plugin-dialog";
import { M3eSnackbar } from "@m3e/web/all";
import { useAppContext } from "../app-context";
import ExtraInjectConfirmDialog from "../components/ExtraInjectConfirmDialog.vue";
import {
  arrayBufferToBase64,
  extraDisabledNotice,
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

const router = useRouter();
const { isMobileRuntime } = useAppContext();
const fileInput = ref<HTMLInputElement | null>(null);
const injectDialog = ref<InstanceType<typeof ExtraInjectConfirmDialog> | null>(null);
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
  if (inspection.injectPermissions.length > 0) {
    const approval = await injectDialog.value?.open({
      mode: "install",
      manifest: inspection.manifest,
      injectPermissions: inspection.injectPermissions,
      injectFiles: inspection.injectFiles,
    });
    if (!approval) {
      M3eSnackbar.open("已取消安装。");
      return;
    }
    await doInstall(approval);
  } else {
    await doInstall();
  }

  M3eSnackbar.open(`已安装插件 ${inspection.manifest.name} v${inspection.manifest.version}。`);
}

async function triggerSelectNexPackage() {
  if (!isTauri()) {
    M3eSnackbar.open("Extra 插件仅可在 Tauri 应用中安装。");
    return;
  }
  if (isBusy.value) return;
  localError.value = "";
  void logInfo("extra.install.select-nex", "已请求选择 .nex 插件包");

  if (isMobileRuntime.value) {
    fileInput.value?.click();
    return;
  }

  try {
    const selected = await openNativeDialog({
      title: "选择 .nex 插件包",
      multiple: false,
      directory: false,
      filters: [{ name: "NEX 插件包", extensions: ["nex"] }],
    });
    if (!selected || Array.isArray(selected)) return;

    isBusy.value = true;
    const inspection = await inspectExtraPackagePath(selected);
    await confirmAndInstall(inspection, (approval) => installExtraPackagePath(selected, approval));
  } catch (error) {
    const message = describeError(error, "选择或安装 .nex 插件包失败");
    localError.value = message;
    M3eSnackbar.open(message);
    void logError("extra.install.nex.failure", error);
  } finally {
    isBusy.value = false;
  }
}

async function triggerSelectDirectory() {
  if (!isTauri()) {
    M3eSnackbar.open("Extra 插件仅可在 Tauri 应用中安装。");
    return;
  }
  if (isBusy.value) return;
  if (isMobileRuntime.value) {
    M3eSnackbar.open("移动端暂不支持直接导入松散目录，请使用 .nex 插件包。");
    return;
  }
  localError.value = "";
  void logInfo("extra.install.select-dir", "已请求选择松散插件目录");

  try {
    const selected = await openNativeDialog({
      title: "选择松散插件目录（含 manifest.json）",
      multiple: false,
      directory: true,
    });
    if (!selected || Array.isArray(selected)) return;

    isBusy.value = true;
    const inspection = await inspectExtraDirectory(selected);
    await confirmAndInstall(inspection, (approval) => installExtraDirectory(selected, approval));
  } catch (error) {
    const message = describeError(error, "导入松散插件目录失败");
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
    const message = describeError(error, "安装 .nex 插件包失败");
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
    M3eSnackbar.open(enabled ? "已开启安全模式，已暂停全部插件与注入。" : "已关闭安全模式。");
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
    localError.value = describeError(error, "更新插件状态失败");
    void logError("extra.toggle.failure", error);
  } finally {
    isBusy.value = false;
  }
}

async function removePlugin(plugin: InstalledExtra) {
  isBusy.value = true;
  localError.value = "";
  try {
    await uninstallExtraPlugin(plugin.manifest.id);
    M3eSnackbar.open(`已卸载 ${plugin.manifest.name}。`);
  } catch (error) {
    localError.value = describeError(error, "卸载插件失败");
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
    localError.value = describeError(error, "读取插件列表失败");
  });
});
</script>

<template>
  <p v-if="!isTauri()" class="settings-import__notice" role="status">Extra 插件管理仅可在 Tauri 应用中使用。</p>

  <m3e-card v-if="extraDisabledNotice.length > 0" variant="outlined" class="settings-extras__notice">
    <m3e-heading slot="header" variant="title" size="medium" level="2">检测到注入文件变化</m3e-heading>
    <p slot="content">
      以下插件的注入文件 SHA-256 校验未通过或权限变更，已自动停用：{{ extraDisabledNotice.join("、") }}。
    </p>
  </m3e-card>

  <!-- 移动端回退用的隐藏文件选择框，放在 m3e-list 外避免被裁剪或拦截点击 -->
  <input ref="fileInput" class="settings-file-input" type="file" accept=".nex" @change="handlePackageSelected" />

  <m3e-list class="settings-control-list">
    <m3e-list-item class="settings-control-list__item">
      安全模式
      <span slot="supporting-text">
        {{
          extraStatus.safeModeCli
            ? "当前由 --safe-mode 启动参数强制开启；全部插件与注入均已暂停。"
            : "开启后跳过全部 Extra 插件与主窗口 CSS/JS 注入，用于排查界面异常。"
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
      安装 .nex 插件包
      <span slot="supporting-text">支持全平台 .nex 插件包；含注入权限的插件将在安装前弹出风险确认。</span>
      <m3e-button slot="trailing" variant="outlined" :disabled="!isTauri() || isBusy" @click="triggerSelectNexPackage">
        <m3e-icon slot="icon" name="upload_file"></m3e-icon>
        选择 .nex
      </m3e-button>
    </m3e-list-item>
    <m3e-divider inset></m3e-divider>
    <m3e-list-item class="settings-control-list__item">
      导入松散插件包
      <span slot="supporting-text">选择根目录包含 manifest.json 的插件文件夹（桌面端调试/开发专用）。</span>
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
      已安装插件 ({{ plugins.length }})
    </m3e-heading>

    <p v-if="plugins.length === 0" class="settings-extras__empty">尚未安装任何 Extra 插件。</p>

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
            <m3e-button variant="text" :disabled="isBusy" @click="removePlugin(plugin)">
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
</template>
