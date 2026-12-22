import { createApp } from "vue";
import App from "./App.vue";
import { router } from "./router";
import "./m3e";
import "./styles/base.css";
import { installGlobalErrorHandlers } from "./services/logging";
import { initFrontendSentry } from "./services/sentry";
import { installM3eMotionPatches } from "./m3e-internals";

const NON_TEXT_INPUT_TYPES = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "hidden",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

function isEditableContextTarget(event: Event): boolean {
  // 通过 composedPath() 穿透 M3E Shadow DOM，保留原生输入框与 Tiptap 编辑器的右键菜单。
  for (const node of event.composedPath()) {
    if (node instanceof HTMLTextAreaElement) return true;
    if (node instanceof HTMLInputElement && !NON_TEXT_INPUT_TYPES.has(node.type)) return true;
    if (node instanceof HTMLElement && node.isContentEditable) return true;
  }
  return false;
}

function installContextMenuGuard(): void {
  window.addEventListener("contextmenu", (event) => {
    if (isEditableContextTarget(event)) return;
    // 开发模式下保留鼠标右键“检查”，仅拦截触屏长按触发的右键菜单。
    if (import.meta.env.DEV && "pointerType" in event && event.pointerType !== "touch") return;
    event.preventDefault();
  });
}

installGlobalErrorHandlers();
installContextMenuGuard();
installM3eMotionPatches();

const app = createApp(App);
initFrontendSentry(app);

app.use(router);
app.mount("#app");
