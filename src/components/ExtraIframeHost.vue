<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useAppContext } from "../app-context";
import { attachExtraBridge, postExtraContext } from "../services/extra-bridge";
import { resolveExtraAssetUrl } from "../services/extra";
import { logInfo } from "../services/logging";
import type { ExtraHostContext, ExtraSettingsSnapshot, InstalledExtra } from "../types/extra";

const props = defineProps<{
  plugin: InstalledExtra;
  entryPath: string;
}>();

const { appData, isMobileLayout } = useAppContext();
const iframeRef = ref<HTMLIFrameElement | null>(null);
let detachBridge: (() => void) | undefined;
let themeMediaQuery: MediaQueryList | undefined;

const HOST_THEME_TOKEN_NAMES = [
  "--md-sys-color-primary",
  "--md-sys-color-on-primary",
  "--md-sys-color-secondary-container",
  "--md-sys-color-on-secondary-container",
  "--md-sys-color-background",
  "--md-sys-color-on-background",
  "--md-sys-color-surface",
  "--md-sys-color-surface-container-low",
  "--md-sys-color-surface-container",
  "--md-sys-color-surface-container-high",
  "--md-sys-color-on-surface",
  "--md-sys-color-on-surface-variant",
  "--md-sys-color-outline-variant",
  "--md-sys-color-error",
] as const;

const iframeSrc = computed(() => resolveExtraAssetUrl(props.plugin.manifest.id, props.entryPath));

function readHostThemeTokens(): Record<string, string> {
  const styles = window.getComputedStyle(document.documentElement);
  const tokens: Record<string, string> = {};
  for (const name of HOST_THEME_TOKEN_NAMES) {
    const value = styles.getPropertyValue(name).trim();
    if (value) tokens[name] = value;
  }
  return tokens;
}

function buildContext(): ExtraHostContext {
  const isDarkTheme = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  return {
    isMobileLayout: isMobileLayout.value,
    isDarkTheme,
    themeTokens: readHostThemeTokens(),
  };
}

function buildSettingsSnapshot(): ExtraSettingsSnapshot {
  return {
    ...buildContext(),
    title: appData.value.settings.title,
    backgroundOpacity: appData.value.settings.backgroundOpacity,
    homeworkScale: appData.value.settings.homeworkScale,
  };
}

function handleLoad() {
  void logInfo(`extra.${props.plugin.manifest.id}.iframe-load`, `已加载扩展页面：${iframeSrc.value}`);
  postExtraContext(iframeRef.value, buildContext());
}

function handleThemeChange() {
  postExtraContext(iframeRef.value, buildContext());
}

watch(
  () => isMobileLayout.value,
  () => {
    postExtraContext(iframeRef.value, buildContext());
  },
);

onMounted(() => {
  detachBridge = attachExtraBridge({
    plugin: () => props.plugin,
    iframe: () => iframeRef.value,
    getContext: buildContext,
    getSettings: buildSettingsSnapshot,
  });
  if (window.matchMedia) {
    themeMediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
    themeMediaQuery.addEventListener("change", handleThemeChange);
  }
});

onUnmounted(() => {
  themeMediaQuery?.removeEventListener("change", handleThemeChange);
  themeMediaQuery = undefined;
  detachBridge?.();
  detachBridge = undefined;
});
</script>

<template>
  <!-- extra:// 与宿主 tauri:// 不同源；allow-same-origin 仅允许扩展访问自身源的 ESM 与字体，无法接触主窗口与 __TAURI_INTERNALS__。注意 Windows/Android 下扩展同属 http://extra.localhost，敏感持久化必须使用宿主 storage:own。 -->
  <iframe
    ref="iframeRef"
    class="extra-iframe-host"
    :src="iframeSrc"
    :title="plugin.manifest.name"
    sandbox="allow-scripts allow-forms allow-same-origin"
    @load="handleLoad"
  ></iframe>
</template>

<style scoped>
.extra-iframe-host {
  display: block;
  width: 100%;
  height: 100%;
  min-height: 24rem;
  border: 0;
  background: transparent;
}
</style>
