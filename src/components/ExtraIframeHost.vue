<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useAppContext } from "../app-context";
import { attachExtraBridge, postExtraContext } from "../services/extra-bridge";
import { resolveExtraAssetUrl } from "../services/extra";
import { logInfo } from "../services/logging";
import type { ExtraHostContext, InstalledExtra } from "../types/extra";

const props = defineProps<{
  plugin: InstalledExtra;
  entryPath: string;
}>();

const { appData, isMobileLayout } = useAppContext();
const iframeRef = ref<HTMLIFrameElement | null>(null);
let detachBridge: (() => void) | undefined;

const iframeSrc = computed(() => resolveExtraAssetUrl(props.plugin.manifest.id, props.entryPath));

function buildContext(): ExtraHostContext {
  const isDarkTheme = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  return {
    title: appData.value.settings.title,
    backgroundOpacity: appData.value.settings.backgroundOpacity,
    homeworkScale: appData.value.settings.homeworkScale,
    isMobileLayout: isMobileLayout.value,
    isDarkTheme,
  };
}

function handleLoad() {
  void logInfo(`extra.${props.plugin.manifest.id}.iframe-load`, `已加载插件页面：${iframeSrc.value}`);
  postExtraContext(iframeRef.value, buildContext());
}

watch(
  () => [
    appData.value.settings.title,
    appData.value.settings.backgroundOpacity,
    appData.value.settings.homeworkScale,
    isMobileLayout.value,
  ],
  () => {
    postExtraContext(iframeRef.value, buildContext());
  },
);

onMounted(() => {
  detachBridge = attachExtraBridge({
    plugin: () => props.plugin,
    iframe: () => iframeRef.value,
    getContext: buildContext,
  });
});

onUnmounted(() => {
  detachBridge?.();
  detachBridge = undefined;
});
</script>

<template>
  <!-- extra:// 与宿主 tauri:// 不同源；allow-same-origin 仅允许插件访问自身源的 ESM 与私有存储，无法接触主窗口与 __TAURI_INTERNALS__。 -->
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
