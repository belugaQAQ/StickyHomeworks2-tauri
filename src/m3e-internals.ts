type DialogElements = {
  host: HTMLElement;
  base: HTMLElement | null;
  content: HTMLElement | null;
};

function dialogElements(host: Element | null): DialogElements | null {
  if (!(host instanceof HTMLElement)) return null;
  const root = host.shadowRoot;
  if (!root) return null;
  return {
    host,
    base: root.querySelector<HTMLElement>(".base"),
    content: root.querySelector<HTMLElement>(".content"),
  };
}

export function prepareM3eDialog(host: Element | null): void {
  try {
    const elements = dialogElements(host);
    if (!elements) return;
    const { base, content } = elements;
    if (base) {
      const available = Math.min(window.innerHeight * 0.9, 720);
      base.style.maxHeight = `${Math.max(240, Math.round(available))}px`;
      base.style.display = "flex";
      base.style.flexDirection = "column";
    }
    if (content) {
      content.style.flex = "1 1 auto";
      content.style.minHeight = "0";
      content.style.overflowY = "auto";
    }
  } catch {
    // M3E 内部结构变化：静默退化，不阻断对话框本身。
  }
}

export function setDrawerContentOverflow(host: Element | null, axis: { x: string; y: string }): void {
  try {
    if (!(host instanceof HTMLElement)) return;
    const content = host.shadowRoot?.querySelector<HTMLElement>(".content");
    if (!content) return;
    content.style.overflowX = axis.x;
    content.style.overflowY = axis.y;
  } catch {
    // 忽略
  }
}

/**
 * Vue 对自定义元素可能只写 property，而 M3E 的 Shadow CSS 用属性选择器
 * （`[handle]`、`[detents]`），因此需要在挂载后补一次 attribute。
 */
export function patchM3eAttributes(element: Element | null, attributes: Record<string, string>): void {
  try {
    if (!(element instanceof HTMLElement)) return;
    for (const [name, value] of Object.entries(attributes)) {
      if (element.getAttribute(name) !== value) element.setAttribute(name, value);
    }
  } catch {
    // 忽略
  }
}

/** 把 M3E 展开面板头从 Tab 序列里移除，避免焦点落到不可操作的标题上。 */
export function hideM3eExpansionHeaderFromTabOrder(host: Element | null): void {
  try {
    if (!(host instanceof HTMLElement)) return;
    const header = host.shadowRoot?.querySelector<HTMLElement>("m3e-expansion-header");
    if (header) header.tabIndex = -1;
  } catch {
    // 忽略
  }
}

const SPRING_FAST_SPATIAL_POINTS = [
  0, 0.102, 0.323, 0.57, 0.784, 0.942, 1.039, 1.085, 1.094, 1.082, 1.06, 1.037, 1.018, 1.004, 0.995, 0.992, 0.991,
  0.992, 0.995, 0.997, 0.999, 1, 1.001, 1.001, 1,
];
const SPRING_DEFAULT_SPATIAL_POINTS = [
  0, 0.055, 0.18, 0.332, 0.483, 0.619, 0.733, 0.823, 0.891, 0.94, 0.973, 0.994, 1.007, 1.013, 1.015, 1.015, 1.013,
  1.011, 1.009, 1.006, 1.005, 1.003, 1.002, 1.001, 1,
];
const BOUNDED_PRESS_EASING = `linear(${SPRING_DEFAULT_SPATIAL_POINTS.map((v) => Math.min(1, Math.max(0, v))).join(", ")})`;
const BOUNDED_RELEASE_EASING = `linear(${SPRING_FAST_SPATIAL_POINTS.map((v) => Math.min(1, Math.max(0, v))).join(", ")})`;
const STANDARD_EXPANDED_RATIO = 0.15;
const STANDARD_COMPRESSION_LIMIT = 24;

const GROUP_BUTTON_MOTION_CSS = `
  .base {
    transition:
      background-color var(--md-sys-motion-spring-default-effects),
      color var(--md-sys-motion-spring-default-effects),
      box-shadow var(--md-sys-motion-spring-default-effects),
      border-color var(--md-sys-motion-spring-default-effects);
  }
  :host(:is(:state(--resting), :--resting):not(:active):not([data-mtrl-releasing])) .base,
  :host(:is(:state(--pressed), :--pressed):not(:active):not([data-mtrl-releasing])) .base {
    transition:
      background-color var(--md-sys-motion-spring-default-effects),
      color var(--md-sys-motion-spring-default-effects),
      box-shadow var(--md-sys-motion-spring-default-effects),
      border-color var(--md-sys-motion-spring-default-effects),
      border-radius var(--md-sys-motion-spring-fast-spatial);
  }
  :host(:active) .base,
  :host([data-mtrl-releasing]) .base {
    transition:
      background-color var(--md-sys-motion-spring-default-effects),
      color var(--md-sys-motion-spring-default-effects),
      box-shadow var(--md-sys-motion-spring-default-effects),
      border-color var(--md-sys-motion-spring-default-effects),
      border-radius var(--md-sys-motion-spring-default-spatial);
  }
  :host(:is(:state(--connected), :--connected):is(:state(--first), :--first):is(:state(--rounded), :--rounded):is(:state(--pressed), :--pressed)) .base {
    border-start-start-radius: var(--_button-shape, 9999px);
    border-end-start-radius: var(--_button-shape, 9999px);
  }
  :host(:is(:state(--connected), :--connected):is(:state(--last), :--last):is(:state(--rounded), :--rounded):is(:state(--pressed), :--pressed)) .base {
    border-start-end-radius: var(--_button-shape, 9999px);
    border-end-end-radius: var(--_button-shape, 9999px);
  }
  /* 抵消 m3e PressedController 的 minPressedDuration(225ms)，松手后立即结束按压圆角滞留 */
  :host(:is(:state(--connected), :--connected):is(:state(--pressed), :--pressed):not(:active):not([data-mtrl-releasing]):is(:state(--rounded), :--rounded)[toggle][selected]) .base,
  :host(:is(:state(--connected), :--connected):is(:state(--pressed), :--pressed):not(:active):not([data-mtrl-releasing]):is(:state(--square), :--square)[toggle][selected]) .base {
    border-radius: var(--_button-shape, 9999px);
  }
  :host(:is(:state(--connected), :--connected):is(:state(--pressed), :--pressed):not(:active):not([data-mtrl-releasing]):is(:state(--rounded), :--rounded):not([toggle][selected])) .base {
    border-start-start-radius: var(--_button-rounded-start-shape, var(--_button-shape, 9999px));
    border-end-start-radius: var(--_button-rounded-start-shape, var(--_button-shape, 9999px));
    border-start-end-radius: var(--_button-rounded-end-shape, var(--_button-shape, 9999px));
    border-end-end-radius: var(--_button-rounded-end-shape, var(--_button-shape, 9999px));
  }
  :host(:is(:state(--connected), :--connected):is(:state(--pressed), :--pressed):not(:active):not([data-mtrl-releasing]):is(:state(--square), :--square):not([toggle][selected])) .base {
    border-start-start-radius: var(--_button-square-start-shape, 8px);
    border-end-start-radius: var(--_button-square-start-shape, 8px);
    border-start-end-radius: var(--_button-square-end-shape, 8px);
    border-end-end-radius: var(--_button-square-end-shape, 8px);
  }
  .icon, .label {
    transition: color var(--md-sys-motion-spring-default-effects);
  }
  ::slotted(*) {
    transition: transform var(--_icon-button-icon-transform-transition, var(--md-sys-motion-spring-fast-spatial));
  }
  @media (prefers-reduced-motion: reduce) {
    .base, .icon, .label, ::slotted(*) {
      transition: none !important;
    }
  }
`;

const SEGMENT_MOTION_CSS = `
  .base {
    transition:
      background-color var(--md-sys-motion-spring-default-effects),
      border-color var(--md-sys-motion-spring-default-effects);
  }
  .label, .icon {
    transition: color var(--md-sys-motion-spring-default-effects);
  }
  :host(:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .wrapper {
    justify-content: center;
    padding-inline: var(--m3e-segmented-button-with-icon-padding-start, 12px);
  }
  :host(:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .label {
    flex: 0 1 auto;
    translate: calc(-1 * (var(--m3e-segmented-button-icon-size, 18px) + var(--m3e-segmented-button-spacing, 8px)) / 2) 0;
    transition:
      color var(--md-sys-motion-spring-default-effects),
      translate var(--md-sys-motion-spring-fast-spatial);
  }
  :host-context([dir="rtl"]):not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection)) .label {
    translate: calc((var(--m3e-segmented-button-icon-size, 18px) + var(--m3e-segmented-button-spacing, 8px)) / 2) 0;
  }
  :host([checked]:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .label {
    translate: none;
  }
  :host(:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .icon {
    margin-inline-start: 0 !important;
  }
  :host(:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .check {
    display: block !important;
    visibility: hidden;
    transform-origin: 0 100%;
  }
  :host-context([dir="rtl"]):not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection)) .check {
    transform-origin: 100% 100%;
  }
  :host([checked]:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .check {
    visibility: visible;
  }
  :host([checked][data-mtrl-motion-ready]:not(:is(:state(--with-icon), :--with-icon)):not(:is(:state(--hide-selection), :--hide-selection))) .check {
    animation: mtrl-segmented-checkmark-in var(--md-sys-motion-spring-fast-spatial);
  }
  @keyframes mtrl-segmented-checkmark-in {
    from {
      opacity: 0;
      transform: scale(0);
    }
    to {
      opacity: 1;
      transform: scale(1);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .base, .label, .icon, .check {
      transition: none !important;
      animation: none !important;
    }
  }
`;

const patchedRoots = new WeakSet<ShadowRoot>();
const patchedHosts = new WeakSet<Element>();
let groupButtonSheet: CSSStyleSheet | null = null;
let segmentSheet: CSSStyleSheet | null = null;

function getOrCreateSheet(cached: CSSStyleSheet | null, cssText: string): CSSStyleSheet | null {
  if (cached) return cached;
  if (typeof CSSStyleSheet !== "function") return null;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(cssText);
  return sheet;
}

function injectShadowCss(root: ShadowRoot | null, getSheet: () => CSSStyleSheet | null, cssText: string): void {
  if (!root || patchedRoots.has(root)) return;
  patchedRoots.add(root);
  const sheet = getSheet();
  if (sheet && Array.isArray(root.adoptedStyleSheets)) {
    root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
    return;
  }
  const style = root.ownerDocument.createElement("style");
  style.setAttribute("data-mtrl-motion", "");
  style.textContent = cssText;
  root.appendChild(style);
}

async function waitForM3eElement(element: Element): Promise<void> {
  const ctor = customElements.get(element.localName);
  if (!ctor) await customElements.whenDefined(element.localName);
  const updateComplete = (element as { updateComplete?: Promise<unknown> }).updateComplete;
  if (updateComplete) await updateComplete;
}

function attachStandardGroupPressMotion(group: HTMLElement): void {
  if (patchedHosts.has(group)) return;
  patchedHosts.add(group);

  type Delta = { width: number; left: number; right: number };
  type Box = Delta & { iconRoom: number };
  type MotionState = { from: Delta[]; to: Delta[]; animations: Animation[]; frame: number };

  const pointers = new Map<number, number>();
  let neutral: Box[] = [];
  let motion: MotionState | undefined;

  const getButtons = (): HTMLElement[] =>
    Array.from(group.children).filter(
      (el): el is HTMLElement =>
        el instanceof HTMLElement && (el.localName === "m3e-button" || el.localName === "m3e-icon-button"),
    );

  const zero = (): Delta => ({ width: 0, left: 0, right: 0 });
  const blend = (a: number, b: number, p: number) => a + (b - a) * p;
  const clamp = (v: number) => Math.min(1, Math.max(0, v));

  const stopMotion = () => {
    if (!motion) return;
    if (motion.frame) cancelAnimationFrame(motion.frame);
    for (const anim of motion.animations) anim.cancel();
    motion = undefined;
  };

  const cleanup = () => {
    stopMotion();
    pointers.clear();
    neutral = [];
    document.removeEventListener("pointerup", onRelease);
    document.removeEventListener("pointercancel", onRelease);
  };

  const computeTargets = (boxes: Box[], pressedIndex: number | undefined, rtl: boolean): Delta[] => {
    const deltas = boxes.map(zero);
    if (pressedIndex === undefined || !boxes[pressedIndex]) return deltas;
    const middle = pressedIndex > 0 && pressedIndex < boxes.length - 1;
    const share = (STANDARD_EXPANDED_RATIO * boxes[pressedIndex].width) / (middle ? 2 : 1);
    const transfer = (neighborIndex: number, side: "left" | "right") => {
      const source = boxes[neighborIndex];
      if (!source) return;
      const padding = source[side];
      const amount = Math.min(share, STANDARD_COMPRESSION_LIMIT, padding || source.iconRoom);
      deltas[neighborIndex].width -= amount;
      if (padding) deltas[neighborIndex][side] -= amount;
      deltas[pressedIndex].width += amount;
    };
    transfer(pressedIndex - 1, rtl ? "left" : "right");
    transfer(pressedIndex + 1, rtl ? "right" : "left");
    return deltas;
  };

  const toKeyframe = (box: Box, delta: Delta): Keyframe => {
    const width = `${Math.max(0, box.width + delta.width)}px`;
    return {
      width,
      minWidth: width,
      maxWidth: width,
      paddingLeft: `${Math.max(0, box.left + delta.left)}px`,
      paddingRight: `${Math.max(0, box.right + delta.right)}px`,
    };
  };

  const currentShown = (count: number): Delta[] => {
    if (!motion) return Array.from({ length: count }, zero);
    const progress = clamp(Number(motion.animations[0]?.effect?.getComputedTiming().progress ?? 0));
    return motion.from.map(({ width, left, right }, i) => ({
      width: blend(width, motion!.to[i]?.width ?? 0, progress),
      left: blend(left, motion!.to[i]?.left ?? 0, progress),
      right: blend(right, motion!.to[i]?.right ?? 0, progress),
    }));
  };

  const start = (buttons: HTMLElement[], from: Delta[], pressedIndex: number | undefined) => {
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (reduced) {
      cleanup();
      return;
    }
    const rtl = getComputedStyle(group).direction === "rtl";
    const to = computeTargets(neutral, pressedIndex, rtl);
    const duration = pressedIndex === undefined ? 425 : 450;
    const easing = pressedIndex === undefined ? BOUNDED_RELEASE_EASING : BOUNDED_PRESS_EASING;
    stopMotion();

    const animations = buttons.map((button, i) => {
      const anim = button.animate([toKeyframe(neutral[i], from[i]), toKeyframe(neutral[i], to[i])], {
        duration,
        easing,
        fill: "both",
      });
      anim.pause();
      anim.currentTime = 0;
      return anim;
    });

    const stage: MotionState = { from, to, animations, frame: 0 };
    motion = stage;
    let started: number | undefined;

    const tick = (now: number) => {
      if (motion !== stage) return;
      stage.frame = 0;
      if (!group.isConnected) {
        cleanup();
        return;
      }
      started ??= now;
      const elapsed = Math.min(now - started, duration);
      for (const anim of animations) anim.currentTime = elapsed;
      if (elapsed < duration) {
        stage.frame = requestAnimationFrame(tick);
      } else if (pressedIndex === undefined) {
        cleanup();
      }
    };
    stage.frame = requestAnimationFrame(tick);
  };

  const lastPointerTarget = (): number | undefined => {
    const values = [...pointers.values()];
    return values.length > 0 ? values[values.length - 1] : undefined;
  };

  function onRelease(event: PointerEvent): void {
    const prev = lastPointerTarget();
    if (!pointers.delete(event.pointerId)) return;
    const next = lastPointerTarget();
    if (next !== prev) {
      const buttons = getButtons();
      start(buttons, currentShown(buttons.length), next);
    }
  }

  group.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || group.getAttribute("variant") === "connected") return;
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const buttons = getButtons();
    const target = (event.target as Element | null)?.closest("m3e-button, m3e-icon-button");
    const index = target ? buttons.indexOf(target as HTMLElement) : -1;
    if (index < 0 || (buttons[index] as { disabled?: boolean }).disabled) return;
    if (!motion) {
      neutral = buttons.map((btn) => {
        const style = getComputedStyle(btn);
        const width = btn.getBoundingClientRect().width;
        const iconRoom = btn.localName === "m3e-icon-button" ? Math.max(0, width - 24) : 0;
        return {
          width,
          left: parseFloat(style.paddingLeft) || 0,
          right: parseFloat(style.paddingRight) || 0,
          iconRoom,
        };
      });
      if (neutral.some((b) => !b.width)) return;
      document.addEventListener("pointerup", onRelease);
      document.addEventListener("pointercancel", onRelease);
    }
    pointers.delete(event.pointerId);
    pointers.set(event.pointerId, index);
    start(buttons, currentShown(buttons.length), index);
  });
}

const releaseGuardedButtons = new WeakSet<Element>();

function attachReleaseSettleGuard(btn: Element): void {
  if (releaseGuardedButtons.has(btn)) return;
  releaseGuardedButtons.add(btn);

  let clearTimer = 0;
  let observer: MutationObserver | undefined;

  const clear = () => {
    if (clearTimer) {
      cancelAnimationFrame(clearTimer);
      clearTimer = 0;
    }
    observer?.disconnect();
    observer = undefined;
    btn.removeAttribute("data-mtrl-releasing");
  };

  btn.addEventListener("pointerdown", (event) => {
    if ((event as PointerEvent).button !== 0 || !btn.hasAttribute("toggle")) return;
    clear();
    const onUp = () => {
      document.removeEventListener("pointerup", onUp);
      document.removeEventListener("pointercancel", onUp);
      if (!btn.isConnected) return;
      btn.setAttribute("data-mtrl-releasing", "");
      observer = new MutationObserver(() => clear());
      observer.observe(btn, { attributes: true, attributeFilter: ["selected"] });
      clearTimer = requestAnimationFrame(() => clear());
    };
    document.addEventListener("pointerup", onUp, { once: true });
    document.addEventListener("pointercancel", onUp, { once: true });
  });
}

export async function patchM3eButtonGroupMotion(group: Element | null): Promise<void> {
  if (!(group instanceof HTMLElement)) return;
  try {
    await waitForM3eElement(group);
    if (group.getAttribute("variant") !== "connected") {
      attachStandardGroupPressMotion(group);
    }
    const buttons = group.querySelectorAll("m3e-button, m3e-icon-button");
    await Promise.all(
      Array.from(buttons).map(async (btn) => {
        await waitForM3eElement(btn);
        injectShadowCss(
          btn.shadowRoot,
          () => {
            groupButtonSheet = getOrCreateSheet(groupButtonSheet, GROUP_BUTTON_MOTION_CSS);
            return groupButtonSheet;
          },
          GROUP_BUTTON_MOTION_CSS,
        );
        attachReleaseSettleGuard(btn);
      }),
    );
  } catch {
  }
}

export async function patchM3eSegmentedButtonMotion(segmentedButton: Element | null): Promise<void> {
  if (!(segmentedButton instanceof HTMLElement)) return;
  try {
    await waitForM3eElement(segmentedButton);
    const segments = segmentedButton.querySelectorAll("m3e-button-segment");
    await Promise.all(
      Array.from(segments).map(async (segment) => {
        await waitForM3eElement(segment);
        injectShadowCss(
          segment.shadowRoot,
          () => {
            segmentSheet = getOrCreateSheet(segmentSheet, SEGMENT_MOTION_CSS);
            return segmentSheet;
          },
          SEGMENT_MOTION_CSS,
        );
        if (!segment.hasAttribute("data-mtrl-motion-ready")) {
          requestAnimationFrame(() => {
            requestAnimationFrame(() => {
              if (segment.isConnected) segment.setAttribute("data-mtrl-motion-ready", "");
            });
          });
        }
      }),
    );
  } catch {
  }
}

let motionObserverInstalled = false;

export function installM3eMotionPatches(): void {
  if (motionObserverInstalled || typeof document === "undefined") return;
  motionObserverInstalled = true;

  const scan = (root: ParentNode) => {
    if (root instanceof Element) {
      if (root.localName === "m3e-button-group") void patchM3eButtonGroupMotion(root);
      else if (root.localName === "m3e-segmented-button") void patchM3eSegmentedButtonMotion(root);
      else if (root.localName === "m3e-button-segment") {
        const parent = root.closest("m3e-segmented-button");
        if (parent) void patchM3eSegmentedButtonMotion(parent);
      } else if (root.localName === "m3e-button" || root.localName === "m3e-icon-button") {
        const parent = root.closest("m3e-button-group");
        if (parent) void patchM3eButtonGroupMotion(parent);
      }
    }
    root.querySelectorAll("m3e-button-group").forEach((el) => void patchM3eButtonGroupMotion(el));
    root.querySelectorAll("m3e-segmented-button").forEach((el) => void patchM3eSegmentedButtonMotion(el));
  };

  scan(document);
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (node instanceof Element) scan(node);
      }
    }
  });
  observer.observe(document.documentElement, { childList: true, subtree: true });
}
