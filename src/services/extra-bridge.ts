import {
  EXTRA_PERMISSION_SETTINGS_READ,
  EXTRA_PERMISSION_STORAGE_OWN,
  type ExtraHostContext,
  type ExtraSettingsSnapshot,
  type InstalledExtra,
} from "../types/extra";
import { extraBackendCall, extraLogEvent, extraStorageGet, extraStorageSet, resolveExtraOrigin } from "./extra";

export type ExtraRpcRequest = {
  channel: "sh2-extra-rpc";
  id: string;
  method: string;
  params?: Record<string, unknown>;
};

export type ExtraRpcResponse = {
  channel: "sh2-extra-rpc";
  id: string;
  ok: boolean;
  result?: unknown;
  error?: string;
};

export type ExtraBridgeOptions = {
  plugin: () => InstalledExtra;
  iframe: () => HTMLIFrameElement | null;
  getContext: () => ExtraHostContext;
  getSettings: () => ExtraSettingsSnapshot;
};

function isRpcRequest(data: unknown): data is ExtraRpcRequest {
  if (typeof data !== "object" || data === null) return false;
  const record = data as Record<string, unknown>;
  return record.channel === "sh2-extra-rpc" && typeof record.id === "string" && typeof record.method === "string";
}

function isAllowedOrigin(origin: string): boolean {
  if (!origin) return false;
  return origin === resolveExtraOrigin() || origin === "extra://localhost" || origin === "http://extra.localhost";
}

export function attachExtraBridge(options: ExtraBridgeOptions): () => void {
  const send = (target: Window, origin: string, payload: ExtraRpcResponse) => {
    target.postMessage(payload, origin);
  };

  const handler = async (event: MessageEvent) => {
    const iframe = options.iframe();
    if (!iframe?.contentWindow || event.source !== iframe.contentWindow) return;
    if (!isAllowedOrigin(event.origin)) return;
    if (!isRpcRequest(event.data)) return;

    const plugin = options.plugin();
    const { id, method, params = {} } = event.data;

    try {
      let result: unknown;
      switch (method) {
        case "host.getContext": {
          result = options.getContext();
          break;
        }
        case "settings.read": {
          if (!plugin.manifest.permissions.includes(EXTRA_PERMISSION_SETTINGS_READ)) {
            throw new Error(`扩展未声明权限：${EXTRA_PERMISSION_SETTINGS_READ}`);
          }
          result = options.getSettings();
          break;
        }
        case "storage.get": {
          if (!plugin.manifest.permissions.includes(EXTRA_PERMISSION_STORAGE_OWN)) {
            throw new Error(`扩展未声明权限：${EXTRA_PERMISSION_STORAGE_OWN}`);
          }
          const key = typeof params.key === "string" ? params.key : "";
          if (!key) throw new Error("storage.get 缺少 key 参数");
          result = await extraStorageGet(plugin.manifest.id, key);
          break;
        }
        case "storage.set": {
          if (!plugin.manifest.permissions.includes(EXTRA_PERMISSION_STORAGE_OWN)) {
            throw new Error(`扩展未声明权限：${EXTRA_PERMISSION_STORAGE_OWN}`);
          }
          const key = typeof params.key === "string" ? params.key : "";
          if (!key) throw new Error("storage.set 缺少 key 参数");
          await extraStorageSet(plugin.manifest.id, key, params.value);
          result = true;
          break;
        }
        case "log.info":
        case "log.warn":
        case "log.error": {
          const level = method.slice(4);
          const message = typeof params.message === "string" ? params.message : String(params.message ?? "");
          await extraLogEvent(plugin.manifest.id, level, message);
          result = true;
          break;
        }
        case "backend.call": {
          const targetMethod = typeof params.method === "string" ? params.method : "";
          if (!targetMethod) throw new Error("backend.call 缺少 method 参数");
          result = await extraBackendCall(plugin.manifest.id, targetMethod, params.params);
          break;
        }
        default:
          throw new Error(`暂不支持的 RPC 方法：${method}`);
      }
      send(event.source as Window, event.origin, { channel: "sh2-extra-rpc", id, ok: true, result });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      send(event.source as Window, event.origin, { channel: "sh2-extra-rpc", id, ok: false, error: message });
    }
  };

  window.addEventListener("message", handler);
  return () => window.removeEventListener("message", handler);
}

export function postExtraContext(iframe: HTMLIFrameElement | null, context: ExtraHostContext): void {
  if (!iframe?.contentWindow) return;
  iframe.contentWindow.postMessage(
    {
      channel: "sh2-extra-event",
      event: "host.context",
      payload: context,
    },
    resolveExtraOrigin(),
  );
}
