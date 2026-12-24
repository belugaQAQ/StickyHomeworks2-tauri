<script setup lang="ts">
import { computed, onMounted } from "vue";
import { useRoute, useRouter } from "vue-router";
import ExtraIframeHost from "../components/ExtraIframeHost.vue";
import { extraStatus, findExtraPlugin, refreshExtraStatus } from "../services/extra";

const route = useRoute();
const router = useRouter();

const pluginId = computed(() => String(route.params.pluginId ?? ""));
const plugin = computed(() => findExtraPlugin(pluginId.value));
const entryPath = computed(() => plugin.value?.manifest.frontend?.entry ?? "");

onMounted(() => {
  if (!plugin.value) {
    void refreshExtraStatus();
  }
});
</script>

<template>
  <section class="extra-page">
    <m3e-card v-if="extraStatus.safeMode" variant="outlined" class="extra-page__notice">
      <m3e-heading slot="header" variant="title" size="medium" level="2">安全模式已开启</m3e-heading>
      <p slot="content">当前处于安全模式，已暂停加载所有 Extra 插件。</p>
    </m3e-card>

    <m3e-card v-else-if="!plugin" variant="outlined" class="extra-page__notice">
      <m3e-heading slot="header" variant="title" size="medium" level="2">插件不存在</m3e-heading>
      <div slot="content" class="extra-page__notice-body">
        <p>
          未找到插件 <code>{{ pluginId }}</code
          >。
        </p>
        <m3e-button variant="outlined" @click="router.push('/settings/extras')">前往插件管理</m3e-button>
      </div>
    </m3e-card>

    <m3e-card v-else-if="!plugin.enabled || !entryPath" variant="outlined" class="extra-page__notice">
      <m3e-heading slot="header" variant="title" size="medium" level="2">插件未启用</m3e-heading>
      <div slot="content" class="extra-page__notice-body">
        <p>{{ plugin.manifest.name }} 当前处于停用状态或未提供前端页面。</p>
        <m3e-button variant="outlined" @click="router.push('/settings/extras')">前往插件管理</m3e-button>
      </div>
    </m3e-card>

    <ExtraIframeHost v-else :plugin="plugin" :entry-path="entryPath" />
  </section>
</template>

<style scoped>
.extra-page {
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  min-height: 24rem;
}

.extra-page__notice {
  max-width: 36rem;
  margin: 2rem auto;
}

.extra-page__notice p {
  margin: 0;
  color: var(--md-sys-color-on-surface-variant);
}

.extra-page__notice-body {
  display: grid;
  justify-items: start;
  gap: 1rem;
}
</style>
