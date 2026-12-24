import type { ActiveCssInjection } from "../types/extra";

const STYLE_ATTR = "data-extra-style-id";

export function clearAllCssInjections(): void {
  document.querySelectorAll(`style[${STYLE_ATTR}]`).forEach((node) => node.remove());
}

export function applyActiveCssInjections(items: readonly ActiveCssInjection[]): void {
  clearAllCssInjections();
  for (const item of items) {
    const style = document.createElement("style");
    style.setAttribute(STYLE_ATTR, item.pluginId);
    style.setAttribute("data-extra-style-path", item.filePath);
    style.textContent = item.content;
    document.head.appendChild(style);
  }
}
