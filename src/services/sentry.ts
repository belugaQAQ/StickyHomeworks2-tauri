import type { App } from "vue";
import * as Sentry from "@sentry/vue";
import { isTauri } from "@tauri-apps/api/core";
import packageJson from "../../package.json";
import type { AppData } from "../types/app-data";
import { parseHomeworkContent, type TiptapNode } from "../types/homework-content";
import { toHomeworkDisplayText } from "../utils/homework-content";

const DEFAULT_SENTRY_DSN =
  "https://9eaa888ffa712ca7007e3852de125f4c@o4512564040826880.ingest.us.sentry.io/4512564227342336";

let sentryEnabled = true;

export function setSentryEnabled(enabled: boolean): void {
  sentryEnabled = enabled;
  if (!enabled) {
    Sentry.setContext("app_data_shape", null);
  }
}

export function initFrontendSentry(app: App): void {
  Sentry.init({
    app,
    dsn: import.meta.env.VITE_SENTRY_DSN || DEFAULT_SENTRY_DSN,
    release: `stickyhomeworks2@${packageJson.version}`,
    environment: import.meta.env.MODE,
    dataCollection: {
      userInfo: false,
    },
    beforeSend(event) {
      return sentryEnabled ? event : null;
    },
    initialScope: {
      tags: {
        codename: packageJson.codename,
        runtime: isTauri() ? "tauri" : "web",
      },
    },
  });
}

export function updateSentryAppDataContext(appData: AppData): void {
  if (!sentryEnabled) {
    Sentry.setContext("app_data_shape", null);
    return;
  }
  Sentry.setContext("app_data_shape", summarizeAppDataShape(appData));
}

export function recordSentryBreadcrumb(
  category: string,
  message: string,
  data?: Record<string, unknown>,
  level: Sentry.SeverityLevel = "info",
): void {
  if (!sentryEnabled) return;
  Sentry.addBreadcrumb({ category, message, data, level });
}

export function captureSentryError(
  operation: string,
  error: unknown,
  requestId?: string,
  details?: Record<string, unknown>,
): void {
  if (!sentryEnabled) return;
  const normalizedError =
    error instanceof Error ? error : new Error(typeof error === "string" ? error : safeStringify(error));
  Sentry.withScope((scope) => {
    scope.setTag("operation", operation);
    if (requestId) scope.setTag("requestId", requestId);
    if (details) scope.setExtra("details", details);
    Sentry.captureException(normalizedError);
  });
}

function safeStringify(value: unknown): string {
  try {
    return JSON.stringify(value) ?? "Unknown error";
  } catch {
    return "Unknown error";
  }
}

function countTiptapImages(nodes: readonly TiptapNode[]): number {
  let count = 0;
  for (const node of nodes) {
    if (node.type === "image") count += 1;
    if (node.content) count += countTiptapImages(node.content);
  }
  return count;
}

function summarizeAppDataShape(appData: AppData): Record<string, unknown> {
  let plainTextCount = 0;
  let tiptapJsonCount = 0;
  let legacyXamlCount = 0;
  let totalImageCount = 0;
  let maxTextLength = 0;
  let expiredCount = 0;

  for (const homework of appData.homeworks) {
    if (homework.firstExpiredShowTime !== null) expiredCount += 1;

    const parsed = parseHomeworkContent(homework.content);
    if (parsed.kind === "plain-text") {
      plainTextCount += 1;
    } else if (parsed.kind === "legacy-flowdocument-xaml") {
      legacyXamlCount += 1;
    } else {
      tiptapJsonCount += 1;
      totalImageCount += countTiptapImages(parsed.document.content);
    }

    const textLength = toHomeworkDisplayText(homework.content).length;
    if (textLength > maxTextLength) maxTextLength = textLength;
  }

  const { settings } = appData;
  return {
    schemaVersion: appData.schemaVersion,
    homeworkCount: appData.homeworks.length,
    subjectCount: settings.subjects.length,
    tagCount: settings.tags.length,
    expiredCount,
    plainTextCount,
    tiptapJsonCount,
    legacyXamlCount,
    totalImageCount,
    maxTextLength,
    autoOutwork: settings.autoOutwork,
    delayedCleanupEnabled: settings.delayedCleanupEnabled,
    isExpiredMarkEnabled: settings.isExpiredMarkEnabled,
    alwaysOnBottom: settings.alwaysOnBottom,
    hideTaskbarIcon: settings.hideTaskbarIcon,
    autoStart: settings.autoStart,
    glycoproteinEnabled: settings.glycoproteinEnabled,
    maxPanelWidth: settings.maxPanelWidth,
    backgroundOpacity: settings.backgroundOpacity,
    homeworkScale: settings.homeworkScale,
  };
}
