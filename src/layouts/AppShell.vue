<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, provide, ref, watch } from "vue";
import { RouterView, useRoute, useRouter } from "vue-router";
import { appContextKey } from "../app-context";
import HomeworkTransferDialog from "../components/HomeworkTransferDialog.vue";
import WindowUnlockOverlay from "../components/WindowUnlockOverlay.vue";
import { useAppBootstrap } from "../composables/useAppBootstrap";
import { useAppDialogs, type DialogElement } from "../composables/useAppDialogs";
import { useDesktopWindowControls } from "../composables/useDesktopWindowControls";
import { useExpiredHomeworkCleanup } from "../composables/useExpiredHomeworkCleanup";
import { useHomeworkEditor } from "../composables/useHomeworkEditor";
import { useHomeworkStore } from "../composables/useHomeworkStore";
import { useLinuxClipboardWorkaround } from "../composables/useLinuxClipboardWorkaround";
import { hideWebKitGtkDialog, useWebKitGtkDialogExit } from "../composables/useWebKitGtkDialogExit";
import { patchM3eAttributes } from "../m3e-internals";
import { routeTransitionName } from "../router";
import type { ImportedAssignment } from "../domain/homework";
import { activeNavExtras, initializeExtraRuntime, markExtraStartupOk } from "../services/extra";
import { logError, logInfo } from "../services/logging";
import type { AppSettings } from "../types/app-data";
import { describeError } from "../utils/error-message";
import "../styles/app-shell.css";

const HomeworkEditorDialog = defineAsyncComponent(() => import("../components/HomeworkEditorDialog.vue"));

type NavigationItem = "homeworks" | "templates" | "time-machine" | "settings";
type ActiveNavigation = NavigationItem | "extra";

const route = useRoute();
const router = useRouter();
const isDrawerOpen = ref(false);
const isHomeworkFrozen = ref(false);
const settingsError = ref("");
const appDrawer = ref<HTMLElement | null>(null);
const moreSheet = ref<DialogElement | null>(null);
const transferDialog = ref<InstanceType<typeof HomeworkTransferDialog> | null>(null);
const cleanupConfirmDialog = ref<DialogElement | null>(null);
const cleanupPendingCount = ref(0);
let resolveCleanupConfirm: ((approved: boolean) => void) | undefined;
useWebKitGtkDialogExit(cleanupConfirmDialog);
const {
  isDesktopWindow,
  isUnlocked: isWindowUnlocked,
  isMaximized: isWindowMaximized,
  error: windowControlError,
  initialize: initializeWindowControls,
  close: closeWindow,
  minimize: minimizeWindow,
  toggleMaximize: toggleWindowMaximize,
  toggleUnlocked: toggleWindowUnlocked,
  setAlwaysOnBottom,
  setHideTaskbarIcon,
} = useDesktopWindowControls();
const {
  appData,
  homeworkGroups,
  load,
  saveHomework,
  deleteHomework,
  updateSettings,
  deleteGlobalTag: deleteGlobalTagFromStore,
  importLegacyData: importLegacyDataFromStore,
  importUafAssignments: importUafAssignmentsFromStore,
  cleanupExpiredHomeworks,
  restoreHomeworks,
  restoreFromSnapshot,
} = useHomeworkStore();
const {
  editingHomework,
  saveError,
  editorSubjects,
  editorTags,
  openCreate,
  openEdit,
  updateContent,
  updateSubject,
  updateDueDate,
  updateTagSelection,
  save: saveHomeworkEditor,
  reset: resetHomeworkEditor,
} = useHomeworkEditor({ appData, isHomeworkFrozen, saveHomework });

useLinuxClipboardWorkaround();

const navigationItems: Array<{ id: NavigationItem; label: string; hint: string }> = [
  { id: "homeworks", label: "作业", hint: "home" },
  { id: "templates", label: "模板", hint: "article" },
  { id: "time-machine", label: "时间机器", hint: "history" },
  { id: "settings", label: "设置", hint: "settings" },
];

const activeNavigation = computed<ActiveNavigation>(() => {
  if (route.path.startsWith("/settings")) return "settings";
  if (route.path.startsWith("/extra/")) return "extra";
  if (route.path === "/templates") return "templates";
  if (route.path === "/time-machine") return "time-machine";
  return "homeworks";
});

const activeExtraPlugin = computed(() => {
  if (!route.path.startsWith("/extra/")) return undefined;
  const pluginId = decodeURIComponent(String(route.params.pluginId ?? ""));
  return activeNavExtras.value.find((plugin) => plugin.manifest.id === pluginId);
});

const currentTitle = computed(() => {
  if (activeExtraPlugin.value) {
    return activeExtraPlugin.value.manifest.frontend?.navTitle || activeExtraPlugin.value.manifest.name;
  }
  return navigationItems.find((item) => item.id === activeNavigation.value)?.label ?? appData.value.settings.title;
});

const currentContext = computed(() =>
  activeExtraPlugin.value
    ? currentTitle.value
    : activeNavigation.value === "homeworks"
      ? "今日任务"
      : currentTitle.value,
);

const {
  editorDialog,
  exitDialog,
  deleteDialog,
  deleteError,
  openMountedHomeworkEditor,
  closeHomeworkEditor,
  saveEditedHomework,
  requestDeleteHomework,
  closeDeleteDialog,
  requestCloseWindow,
  closeExitDialog,
  confirmDeleteHomework,
} = useAppDialogs({
  isHomeworkFrozen,
  saveHomeworkEditor,
  resetHomeworkEditor,
  deleteHomework,
});

const {
  isMobileRuntime,
  isMobileLayout,
  loadError,
  preserveMobileScrollPosition,
  start: startAppBootstrap,
  dispose: disposeAppBootstrap,
} = useAppBootstrap({
  appData,
  appDrawer,
  activeNavigation: () => activeNavigation.value,
  load,
  updateSettings,
  initializeWindowControls,
  setAlwaysOnBottom,
  setHideTaskbarIcon,
  navigate: (path) => {
    void router.push(path);
  },
});

let cleanupSkipCheck: (() => boolean) | null = null;
const {
  start: startExpiredHomeworkCleanup,
  suppressToday: suppressExpiredCleanupToday,
  isSuppressedToday: isExpiredCleanupSuppressedToday,
} = useExpiredHomeworkCleanup({
  appData,
  cleanup: (reason, protectedId) => cleanupExpiredHomeworks(reason, protectedId, () => cleanupSkipCheck?.() ?? false),
  restore: restoreHomeworks,
  getProtectedHomeworkId: () => editingHomework.value?.id ?? null,
  confirmFirstCleanup,
});
cleanupSkipCheck = isExpiredCleanupSuppressedToday;

/** 恢复快照：冻结时禁止；恢复成功后当天不再自动清理，避免刚找回的过期作业被立刻删掉。 */
async function restoreTimeMachineSnapshot(id: string) {
  if (isHomeworkFrozen.value) throw new Error("请先解除作业冻结。");
  const rollbackSuppression = suppressExpiredCleanupToday();
  try {
    await restoreFromSnapshot(id);
  } catch (error) {
    rollbackSuppression();
    throw error;
  }
}

/** 首次自动清理前的确认 */
function confirmFirstCleanup(count: number) {
  cleanupPendingCount.value = count;
  void nextTick(() => cleanupConfirmDialog.value?.show());
  return new Promise<boolean>((resolve) => {
    resolveCleanupConfirm = resolve;
  });
}

async function answerCleanupConfirm(approved: boolean) {
  await hideWebKitGtkDialog(cleanupConfirmDialog.value);
  const resolve = resolveCleanupConfirm;
  resolveCleanupConfirm = undefined;
  resolve?.(approved);
}

function toggleHomeworkFrozen() {
  isHomeworkFrozen.value = !isHomeworkFrozen.value;
  logInfo(isHomeworkFrozen.value ? "homework.freeze" : "homework.unfreeze", "作业冻结状态已变化");
}

function selectNavigation(id: NavigationItem) {
  const path = id === "homeworks" ? "/" : `/${id}`;
  void router.push(path);
  isDrawerOpen.value = false;
  logInfo("navigation.select", `已进入导航：${id}`);
}

function selectExtraPlugin(pluginId: string) {
  void router.push(`/extra/${encodeURIComponent(pluginId)}`);
  isDrawerOpen.value = false;
  logInfo("navigation.extra.select", `已进入 Extra 插件：${pluginId}`);
}

function openCreateHomework() {
  if (openCreate()) logInfo("homework.create.request", "已请求新建作业");
}

function openEditHomework(id: string) {
  if (openEdit(id)) logInfo("homework.edit.request", "已请求编辑作业");
}

const describeSaveError = describeError;

async function updateAppSettings(mutate: (settings: AppSettings) => AppSettings) {
  settingsError.value = "";
  try {
    await updateSettings(mutate);
  } catch (error) {
    settingsError.value = describeSaveError(error, "保存失败，请重试。");
  }
}

async function deleteGlobalTag(tag: string) {
  settingsError.value = "";
  try {
    await deleteGlobalTagFromStore(tag);
  } catch (error) {
    settingsError.value = describeSaveError(error, "保存失败，请重试。");
  }
}

async function importLegacyData(profileContents: string | undefined, settingsContents: string | undefined) {
  settingsError.value = "";
  try {
    return await importLegacyDataFromStore(profileContents, settingsContents);
  } catch (error) {
    settingsError.value = describeSaveError(error, "导入失败，请检查所选文件后重试。");
    throw error;
  }
}

async function importUafAssignments(assignments: readonly ImportedAssignment[]) {
  settingsError.value = "";
  try {
    await importUafAssignmentsFromStore(assignments);
  } catch (error) {
    settingsError.value = describeSaveError(error, "导入 UAF 作业失败，请重试。");
    throw error;
  }
}

async function openHomeworkTransfer() {
  logInfo("homework.transfer.open", "已打开导入/导出作业");
  transferDialog.value?.show();
}

provide(appContextKey, {
  appData,
  homeworkGroups,
  isMobileRuntime,
  isMobileLayout,
  isHomeworkFrozen,
  settingsError,
  openEditHomework,
  requestDeleteHomework,
  updateAppSettings,
  deleteGlobalTag,
  importLegacyData,
  importUafAssignments,
  restoreTimeMachineSnapshot,
});

function syncDrawerState(event: Event) {
  isDrawerOpen.value = (event.currentTarget as HTMLElement & { start: boolean }).start;
}

function syncMenuToggle(event: Event) {
  isDrawerOpen.value = (event.currentTarget as HTMLElement & { selected: boolean }).selected;
}

/** 窗口解锁遮罩显示期间按 Esc 退出解锁；解锁结束或组件卸载时移除监听。 */
let removeUnlockEscapeListener: (() => void) | undefined;
watch(isWindowUnlocked, (unlocked) => {
  removeUnlockEscapeListener?.();
  removeUnlockEscapeListener = undefined;
  if (!unlocked) return;

  const onKeydown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    void toggleWindowUnlocked();
  };
  window.addEventListener("keydown", onKeydown);
  removeUnlockEscapeListener = () => window.removeEventListener("keydown", onKeydown);
});

onMounted(async () => {
  await startAppBootstrap();
  startExpiredHomeworkCleanup();
  try {
    await initializeExtraRuntime();
    await markExtraStartupOk();
  } catch (error) {
    void logError("extra.initialize.failure", error);
  }

  // 等 M3E 组件挂载完再补 attribute；property → attribute 的原因见 m3e-internals。
  await nextTick();
  patchM3eAttributes(moreSheet.value, { handle: "", detents: "fit half full" });
});

onUnmounted(() => {
  removeUnlockEscapeListener?.();
  removeUnlockEscapeListener = undefined;
  disposeAppBootstrap();
});
</script>

<template>
  <div
    class="app-frame"
    :class="{
      'app-frame--mobile': isMobileLayout,
    }"
    :style="{ '--background-opacity': `${appData.settings.backgroundOpacity}%` }"
  >
    <m3e-app-bar class="app-bar">
      <m3e-icon-button slot="leading" aria-label="Menu" toggle :selected="isDrawerOpen" @change="syncMenuToggle">
        <m3e-icon name="menu"></m3e-icon>
        <m3e-icon slot="selected" name="menu_open"></m3e-icon>
      </m3e-icon-button>
      <span slot="title">{{ appData.settings.title }}</span>
      <span slot="subtitle">{{ currentContext }}</span>
      <m3e-icon-button
        class="homework-freeze-button"
        slot="trailing"
        :aria-label="isHomeworkFrozen ? '解除作业冻结' : '冻结作业操作'"
        :title="isHomeworkFrozen ? '解除作业冻结' : '冻结作业操作'"
        :variant="isHomeworkFrozen ? 'filled' : 'tonal'"
        @click="toggleHomeworkFrozen"
      >
        <m3e-icon name="ac_unit"></m3e-icon>
      </m3e-icon-button>
      <m3e-icon-button slot="trailing" aria-label="更多选项" variant="tonal">
        <m3e-bottom-sheet-trigger for="More-Sheet">
          <m3e-icon name="more_horiz"></m3e-icon>
        </m3e-bottom-sheet-trigger>
      </m3e-icon-button>
    </m3e-app-bar>

    <m3e-drawer-container
      ref="appDrawer"
      class="app-drawer"
      :start="isDrawerOpen"
      start-mode="over"
      start-divider
      @change="syncDrawerState"
    >
      <aside slot="start" class="navigation-panel" aria-label="Main navigation">
        <m3e-nav-menu class="navigation-list">
          <m3e-nav-menu-item
            v-for="item in navigationItems"
            :key="item.id"
            :selected="activeNavigation === item.id"
            @click="selectNavigation(item.id)"
          >
            <m3e-icon slot="icon" :name="item.hint" :filled="activeNavigation === item.id"></m3e-icon>
            <span slot="label">{{ item.label }}</span>
          </m3e-nav-menu-item>
          <template v-if="activeNavExtras.length > 0">
            <m3e-divider inset></m3e-divider>
            <m3e-nav-menu-item
              v-for="plugin in activeNavExtras"
              :key="plugin.manifest.id"
              :selected="route.path === `/extra/${encodeURIComponent(plugin.manifest.id)}`"
              @click="selectExtraPlugin(plugin.manifest.id)"
            >
              <m3e-icon slot="icon" :name="plugin.manifest.frontend?.navIcon || 'extension'"></m3e-icon>
              <span slot="label">{{ plugin.manifest.frontend?.navTitle || plugin.manifest.name }}</span>
            </m3e-nav-menu-item>
          </template>
        </m3e-nav-menu>
      </aside>

      <main class="app-content" :class="{ 'app-content--settings': activeNavigation === 'settings' }">
        <p v-if="loadError" class="editor-error" role="alert">{{ loadError }}</p>
        <RouterView v-slot="{ Component }">
          <Transition
            :name="routeTransitionName"
            :mode="routeTransitionName === 'settings-detail' ? undefined : 'out-in'"
          >
            <div :key="route.matched[0]?.path ?? route.path" class="route-view">
              <component :is="Component" />
            </div>
          </Transition>
        </RouterView>
      </main>
    </m3e-drawer-container>

    <m3e-fab
      variant="primary"
      size="medium"
      class="create-fab"
      :class="{ 'create-fab--hidden': activeNavigation !== 'homeworks' || isHomeworkFrozen }"
      aria-label="Create homework"
      @pointerdown="preserveMobileScrollPosition"
    >
      <m3e-fab-menu-trigger for="fab-menu">
        <m3e-icon name="edit"></m3e-icon>
      </m3e-fab-menu-trigger>
    </m3e-fab>
    <m3e-fab-menu id="fab-menu" variant="primary">
      <m3e-fab-menu-item @click="openCreateHomework">
        <m3e-icon slot="icon" name="add" filled></m3e-icon>
        新建作业
      </m3e-fab-menu-item>
      <m3e-fab-menu-item @click="openHomeworkTransfer">
        <m3e-icon slot="icon" name="import_export"></m3e-icon>
        导入 / 导出作业
      </m3e-fab-menu-item>
    </m3e-fab-menu>

    <m3e-bottom-sheet
      ref="moreSheet"
      id="More-Sheet"
      modal
      handle
      hideable
      detents="fit half full"
      aria-labelledby="sheetTitle"
    >
      <m3e-heading id="sheetTitle" slot="header" variant="title" size="large">更多</m3e-heading>
      <m3e-action-list class="window-control-action-list">
        <m3e-list-action v-if="isDesktopWindow" @click="toggleWindowMaximize">
          <m3e-icon slot="leading" :name="isWindowMaximized ? 'fullscreen_exit' : 'fullscreen'"></m3e-icon>
          <m3e-bottom-sheet-action>{{ isWindowMaximized ? "还原窗口" : "最大化" }}</m3e-bottom-sheet-action>
        </m3e-list-action>
        <m3e-list-action v-if="isDesktopWindow" @click="toggleWindowUnlocked">
          <m3e-icon slot="leading" :name="isWindowUnlocked ? 'lock' : 'lock_open'"></m3e-icon>
          <m3e-bottom-sheet-action>{{ isWindowUnlocked ? "锁定窗口" : "解锁窗口" }}</m3e-bottom-sheet-action>
        </m3e-list-action>
        <m3e-list-action v-if="isDesktopWindow" :disabled="appData.settings.hideTaskbarIcon" @click="minimizeWindow">
          <m3e-icon slot="leading" name="minimize"></m3e-icon>
          <m3e-bottom-sheet-action>最小化</m3e-bottom-sheet-action>
          <span v-if="appData.settings.hideTaskbarIcon" slot="supporting-text">取消任务栏图标后使用</span>
        </m3e-list-action>
        <m3e-list-action v-if="isDesktopWindow" @click="requestCloseWindow">
          <m3e-icon slot="leading" name="close"></m3e-icon>
          <m3e-bottom-sheet-action>关闭</m3e-bottom-sheet-action>
        </m3e-list-action>
      </m3e-action-list>
      <p v-if="windowControlError" class="window-control-error" role="alert">{{ windowControlError }}</p>
    </m3e-bottom-sheet>
    <WindowUnlockOverlay v-if="isWindowUnlocked" />

    <HomeworkTransferDialog
      ref="transferDialog"
      :groups="homeworkGroups"
      :title="appData.settings.title"
      :mobile-layout="isMobileLayout"
      :max-panel-width="appData.settings.maxPanelWidth"
    />

    <HomeworkEditorDialog
      v-if="editingHomework"
      ref="editorDialog"
      @vue:mounted="openMountedHomeworkEditor"
      :homework="editingHomework"
      :subjects="editorSubjects"
      :tags="editorTags"
      :save-error="saveError"
      :is-editing="true"
      :mobile-layout="isMobileLayout"
      @closed="closeHomeworkEditor"
      @cancel="closeHomeworkEditor"
      @save="saveEditedHomework"
      @update:content="updateContent"
      @update:subject="updateSubject"
      @update:due-date="updateDueDate"
      @update:tag-selection="updateTagSelection"
    />

    <m3e-dialog ref="exitDialog" alert disable-close>
      <m3e-heading slot="header" variant="headline" size="small" level="2">关闭应用？</m3e-heading>
      <div slot="actions" end>
        <m3e-button variant="text" @click="closeExitDialog">取消</m3e-button>
        <m3e-button variant="filled" @click="closeWindow">确定</m3e-button>
      </div>
    </m3e-dialog>

    <m3e-dialog ref="deleteDialog" alert disable-close>
      <m3e-heading slot="header" variant="headline" size="small" level="2">删除作业？</m3e-heading>
      删除后将无法从当前作业列表恢复。
      <p v-if="deleteError" class="editor-error" role="alert">{{ deleteError }}</p>
      <div slot="actions" end>
        <m3e-button variant="text" @click="closeDeleteDialog">取消</m3e-button>
        <m3e-button variant="filled" @click="confirmDeleteHomework">删除</m3e-button>
      </div>
    </m3e-dialog>

    <m3e-dialog ref="cleanupConfirmDialog" alert disable-close>
      <m3e-heading slot="header" variant="headline" size="small" level="2">清理过期作业？</m3e-heading>
      将移除 {{ cleanupPendingCount }} 条截止日期已过的作业，将会在之后自动清理，此提示只出现一次。
      <div slot="actions" end>
        <m3e-button variant="text" @click="answerCleanupConfirm(false)">暂不清理</m3e-button>
        <m3e-button variant="filled" @click="answerCleanupConfirm(true)">清理</m3e-button>
      </div>
    </m3e-dialog>
  </div>
</template>
