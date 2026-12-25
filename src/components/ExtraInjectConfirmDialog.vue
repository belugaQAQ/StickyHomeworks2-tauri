<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { hideWebKitGtkDialog, useWebKitGtkDialogExit } from "../composables/useWebKitGtkDialogExit";
import {
  isInjectPermission,
  type ExtraManifest,
  type InjectApprovalPayload,
  type InjectFileInfo,
} from "../types/extra";

type DialogElement = HTMLElement & {
  show: () => void;
  hide: () => void;
};

type DialogRequest = {
  mode: "install" | "enable";
  manifest: ExtraManifest;
  injectPermissions: string[];
  injectFiles: InjectFileInfo[];
  alreadyInstalledVersion?: string | null;
};

const dialogRef = ref<DialogElement | null>(null);
useWebKitGtkDialogExit(dialogRef);

const currentRequest = ref<DialogRequest | null>(null);
const riskAcknowledged = ref(false);
const countdownSeconds = ref(0);
let countdownTimer: number | undefined;
let resolvePending: ((approval: InjectApprovalPayload | null) => void) | undefined;

const regularPermissions = computed(
  () => currentRequest.value?.manifest.permissions.filter((perm) => !isInjectPermission(perm)) ?? [],
);

const canConfirm = computed(
  () => Boolean(currentRequest.value) && riskAcknowledged.value && countdownSeconds.value <= 0,
);

const confirmButtonLabel = computed(() =>
  countdownSeconds.value > 0 ? `仍要启用注入 (${countdownSeconds.value}s)` : "仍要启用注入",
);

function clearCountdown() {
  if (countdownTimer !== undefined) {
    window.clearInterval(countdownTimer);
    countdownTimer = undefined;
  }
}

function startCountdown() {
  clearCountdown();
  countdownSeconds.value = 3;
  countdownTimer = window.setInterval(() => {
    if (countdownSeconds.value <= 1) {
      countdownSeconds.value = 0;
      clearCountdown();
      return;
    }
    countdownSeconds.value -= 1;
  }, 1000);
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function shortHash(sha256: string): string {
  return sha256.length > 12 ? `${sha256.slice(0, 12)}…` : sha256;
}

function open(request: DialogRequest): Promise<InjectApprovalPayload | null> {
  if (resolvePending) {
    resolvePending(null);
    resolvePending = undefined;
  }
  currentRequest.value = request;
  riskAcknowledged.value = false;
  startCountdown();
  dialogRef.value?.show();
  return new Promise((resolve) => {
    resolvePending = resolve;
  });
}

async function finish(approval: InjectApprovalPayload | null) {
  clearCountdown();
  await hideWebKitGtkDialog(dialogRef.value);
  const resolve = resolvePending;
  resolvePending = undefined;
  currentRequest.value = null;
  resolve?.(approval);
}

function confirm() {
  if (!canConfirm.value || !currentRequest.value) return;
  const approvedInjectHashes: Record<string, string> = {};
  for (const file of currentRequest.value.injectFiles) {
    approvedInjectHashes[file.path] = file.sha256;
  }
  void finish({
    approvedInjectPermissions: [...currentRequest.value.injectPermissions],
    approvedInjectHashes,
  });
}

function cancel() {
  void finish(null);
}

onBeforeUnmount(clearCountdown);

defineExpose({ open });
</script>

<template>
  <m3e-dialog ref="dialogRef" alert disable-close class="extra-inject-dialog">
    <m3e-heading slot="header" variant="headline" size="small" level="2">
      高风险：确认启用主窗口脚本注入？
    </m3e-heading>

    <div v-if="currentRequest" class="extra-inject-dialog__body">
      <p class="extra-inject-dialog__meta">
        <strong>{{ currentRequest.manifest.name }}</strong>
        <code>{{ currentRequest.manifest.id }}</code>
        <span v-if="currentRequest.mode === 'install' && currentRequest.alreadyInstalledVersion">
          v{{ currentRequest.alreadyInstalledVersion }} → v{{ currentRequest.manifest.version }}
        </span>
        <span v-else>v{{ currentRequest.manifest.version }}</span>
      </p>

      <m3e-callout variant="error" shape="rounded" role="alert">
        <m3e-icon slot="icon" name="gpp_maybe"></m3e-icon>
        <span slot="label">极高风险（非沙箱）</span>
        该脚本将绕过扩展沙箱，直接运行在主窗口上下文中，可读写所有数据，并调用系统权限。
        <p class="extra-inject-dialog__note">
          当前策略不支持降级仅启用普通功能；取消将不会{{ currentRequest.mode === "install" ? "安装" : "启用" }}该扩展。
        </p>
      </m3e-callout>

      <div v-if="currentRequest.manifest.inject?.reason" class="extra-inject-dialog__section">
        <span class="extra-inject-dialog__label">开发者说明</span>
        <p class="extra-inject-dialog__reason">{{ currentRequest.manifest.inject.reason }}</p>
      </div>

      <div class="extra-inject-dialog__section">
        <span class="extra-inject-dialog__label">
          影响窗口：{{ (currentRequest.manifest.inject?.targets ?? ["main"]).join("、") }}
        </span>
        <ul class="extra-inject-dialog__files">
          <li v-for="file in currentRequest.injectFiles" :key="file.path">
            <span class="extra-badge" :class="file.kind === 'js' ? 'extra-badge--critical' : 'extra-badge--warning'">
              {{ file.kind === "js" ? "脚本 JS" : "样式 CSS" }}
            </span>
            <code>{{ file.path }}</code>
            <span class="extra-inject-dialog__file-meta"
              >{{ formatSize(file.size) }} · {{ shortHash(file.sha256) }}</span
            >
          </li>
        </ul>
      </div>

      <div v-if="regularPermissions.length > 0" class="extra-inject-dialog__section">
        <span class="extra-inject-dialog__label">同时申请的普通权限</span>
        <div class="settings-chip-set">
          <m3e-chip v-for="permission in regularPermissions" :key="permission">{{ permission }}</m3e-chip>
        </div>
      </div>

      <label class="extra-inject-dialog__ack">
        <input v-model="riskAcknowledged" type="checkbox" />
        <span>我了解风险并信任此扩展来源</span>
      </label>
    </div>

    <div slot="actions" end>
      <m3e-button variant="text" @click="cancel">取消</m3e-button>
      <m3e-button variant="filled" :disabled="!canConfirm" @click="confirm">
        {{ confirmButtonLabel }}
      </m3e-button>
    </div>
  </m3e-dialog>
</template>
