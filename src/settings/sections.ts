import type { Component } from "vue";
import SettingsAboutView from "../views/SettingsAboutView.vue";
import SettingsBoardView from "../views/SettingsBoardView.vue";
import SettingsDiagnosticsView from "../views/SettingsDiagnosticsView.vue";
import SettingsExpiryView from "../views/SettingsExpiryView.vue";
import SettingsExtrasView from "../views/SettingsExtrasView.vue";
import SettingsGeneralView from "../views/SettingsGeneralView.vue";
import SettingsGlycoproteinView from "../views/SettingsGlycoproteinView.vue";
import SettingsImportView from "../views/SettingsImportView.vue";
import SettingsVocabularyView from "../views/SettingsVocabularyView.vue";

export type SettingsSection = {
  readonly id: string;
  readonly path: string;
  readonly title: string;
  readonly detail: string;
  readonly icon: string;
  readonly experimental?: boolean;
  readonly depth: number;
};

export const settingsSections: readonly SettingsSection[] = [
  {
    id: "general",
    path: "/settings/general",
    title: "通用",
    detail: "关于软件基础的一些配置项",
    icon: "tune",
    depth: 1,
  },
  {
    id: "vocabulary",
    path: "/settings/vocabulary",
    title: "作业词库",
    detail: "编辑科目和标签",
    icon: "category",
    depth: 1,
  },
  {
    id: "expiry",
    path: "/settings/expiry",
    title: "过期作业",
    detail: "清理和标记过期作业",
    icon: "event_busy",
    depth: 1,
  },
  { id: "board", path: "/settings/board", title: "看板", detail: "面板大小配置", icon: "view_column", depth: 1 },
  {
    id: "glycoprotein",
    path: "/settings/glycoprotein",
    title: "Glycoprotein",
    detail: "Glycoprotein联动设置",
    icon: "hub",
    experimental: true,
    depth: 1,
  },
  {
    id: "extras",
    path: "/settings/extras",
    title: "Extra 插件",
    detail: "管理全平台扩展与注入权限",
    icon: "extension",
    experimental: true,
    depth: 1,
  },
  {
    id: "import",
    path: "/settings/import",
    title: "导入旧版数据",
    detail: "迁移StickyHomeworks2的一系列设置",
    icon: "upload_file",
    depth: 1,
  },
  {
    id: "diagnostics",
    path: "/settings/diagnostics",
    title: "诊断信息",
    detail: "导出反馈、诊断包与运行日志",
    icon: "content_copy",
    depth: 1,
  },
  { id: "about", path: "/settings/about", title: "关于", detail: "版本、项目与许可证", icon: "info", depth: 1 },
];

export const settingsSectionByPath: Readonly<Record<string, SettingsSection | undefined>> = Object.fromEntries(
  settingsSections.map((section) => [section.path, section]),
);

export const settingsSectionComponents: Readonly<Record<string, Component>> = {
  "/settings/general": SettingsGeneralView,
  "/settings/vocabulary": SettingsVocabularyView,
  "/settings/expiry": SettingsExpiryView,
  "/settings/board": SettingsBoardView,
  "/settings/glycoprotein": SettingsGlycoproteinView,
  "/settings/extras": SettingsExtrasView,
  "/settings/import": SettingsImportView,
  "/settings/diagnostics": SettingsDiagnosticsView,
  "/settings/about": SettingsAboutView,
};

export function settingsRouteName(section: SettingsSection): string {
  return `settings-${section.id}`;
}
