# 扩展系统：全平台 TS 方案规划

## 一句话

为 **StickyHomeworks2 · N** 增加覆盖 **Windows / Linux / macOS / Android / iOS** 的 扩展系统：后端采用 **TypeScript（QuickJS / `rquickjs` 无 JIT 解释器）**，普通前端采用 **自定义协议 + `<iframe sandbox>`**；允许扩展显式声明主窗口 CSS/JS 注入权限，但**启用前必须经过高风险确认 Dialog、哈希校验与安全模式兜底**。

## 现状基线

| 现状 | 位置 | 对扩展系统的影响 |
| --- | --- | --- |
| 已有 `zip = "2"`、`serde_json`、`chrono`、`base64` | `src-tauri/Cargo.toml` | 可直接复用于 `.nex`（zip）解压、清单校验、时间戳与哈希编码 |
| 主窗口 `default` capability 含 `fs:allow-write-file`、`dialog:allow-save`、`autostart:default`、`clipboard-manager:allow-write-text`、`opener:default` | `src-tauri/capabilities/default.json` | 主窗口权限较高，**默认扩展绝不能跑在主窗口同域**；JS 注入属于极高危权限 |
| `tauri.conf.json` 已配严格 `csp`，尚未配置自定义协议 | `src-tauri/tauri.conf.json` | 普通扩展走独立 `extra://` 协议；不要为扩展把主窗口 CSP 放宽为 `unsafe-inline`/`unsafe-eval` |
| 数据写盘已串行加锁 | `src-tauri/src/commands.rs`（`AppDataCoordinator`）、`src/composables/useHomeworkStore.ts`（`serialCommitQueue`） | 扩展修改作业/词库必须复用同一协调器，避免并发写覆盖 |
| 时间机器已有来源枚举 | `src-tauri/src/time_machine.rs`、`src/types/time-machine.ts`（`SnapshotSource`） | 可新增 `ExtraPlugin` 来源，扩展误改可回滚 |
| 桌面端已有本机 IPC 与退避重试 | `src-tauri/src/glycoprotein_service.rs` | 退避重试逻辑可复用；Glycoprotein 定位为“桌面外部程序联动”，与全平台 Extra 分层 |
| 结构化会话日志与诊断包已就绪 | `src-tauri/src/logger.rs` | 扩展日志直接接入并加 `extra.<pluginId>.*` 前缀 |
| 已有 `m3e-dialog`、侧边栏导航、FAB 菜单、设置子页体系 | `src/layouts/AppShell.vue`、`src/settings/sections.ts` | 扩展槽位与高风险确认弹窗直接复用现有组件体系 |
| `sentry` 依赖按平台区分 `native-tls` / `rustls` | `src-tauri/Cargo.toml` | 若为扩展新增受控 HTTP 代理，沿用同样的平台 TLS 策略 |

## 设计决策

### D1 全平台单一包格式（`.nex`）+ 松散目录导入

- 扩展包本质为 `.zip`，统一使用扩展名 **`.nex`**，一份包五端通吃。
- 桌面端同时支持直接**选择目录**导入松散扩展包（根目录含 `manifest.json`，便于本地开发调试）。
- 推荐目录结构：
  ```text
  my-plugin.nex (zip)
  ├── manifest.json       # 元信息、权限、UI 扩展点、注入声明、后端入口
  ├── frontend/           # 可选：前端静态产物（任意框架或原生 HTML）
  │   ├── index.html
  │   └── settings.html
  ├── backend/            # 可选：TypeScript 打包出的单个纯 JS 文件
  │   └── index.js
  └── inject/             # 可选：显式声明了注入权限时才允许存在
      ├── style.css
      └── script.js
  ```
- 解压安全约束：防路径穿越（Zip Slip）、拒绝符号链接、限制压缩包体积 / 解压总大小 / 单文件大小、校验 `manifest.json` 与 `minHostVersion`。

### D2 后端运行时采用 TS 方案（QuickJS / `rquickjs`）

- 开发者用 TypeScript 编写后端，经 `esbuild` 打包为单个纯 ESM/ES2020 文件（`backend/index.js`，`--platform=neutral`）。
- 宿主在 Rust 侧嵌入 **QuickJS（`rquickjs`，纯解释执行、无 JIT）**，运行在独立上下文中：
  - 不暴露 DOM（`window` / `document`）、Node 内置模块（`fs` / `child_process` / `net`）以及 `__TAURI_INTERNALS__`；
  - 强制配置内存上限、单次调用超时中断与栈深度上限；
  - 内部先抽象一层薄 `ExtraBackend` trait，未来若出现重计算需求可无痛挂接 `wasmi`，但第一版只实现 QuickJS。

### D3 后端按事件驱动设计，不假设常驻进程

- iOS / Android 切后台会挂起 App，扩展后端不得假设常驻线程或监听本地端口。
- 统一生命周期与钩子：
  - `onLoad(ctx)`：扩展加载/启用时
  - `onUnload(ctx)`：停用/卸载/退出前
  - `onRequest(ctx, method, payload)`：响应扩展前端或宿主发来的 RPC
  - `onEvent(ctx, event, payload)`：响应宿主事件（如 `homework.changed`、`settings.changed`、`app.resume`）
  - `onTick(ctx, scheduleId)`：由宿主统一调度器触发的定时任务（桌面前台运行，移动端结合本地通知/恢复时补触发）

### D4 普通前端走自定义协议 + `<iframe sandbox>` + `postMessage`

- 注册自定义协议（如 `extra://`）只读托管 `<app_data_dir>/extras/<plugin-id>/pkg/frontend/`。
- Tauri 在各端的自定义协议 URL 映射不同（如 `extra://localhost/...` 与 `http://extra.localhost/...`），由宿主统一封装 URL 构造与来源校验，不让扩展硬编码协议头。
- 通过 `postMessage` 实现 JSON-RPC 桥接（前端 SDK `@sh2/extra-sdk`），宿主在发送侧校验 `source` 与 `origin`，并按 `manifest.json` 授权决定是否放行。
- 初始化握手时把当前主题模式、语义化 CSS Token、缩放比例、是否移动端布局、语言同步给扩展 `iframe`。

### D5 渐进式 UI 扩展能力（不逼开发者上来就注入 DOM）

1. **UI Slots（优先推荐）**：宿主在现有界面预留槽位，先做声明式菜单/角标/按钮 + 局部沙箱 `iframe`：
   - `nav:item`（独立页面 `/extra/:pluginId`）
   - `settings:section`（设置页子页）
   - `app-bar:trailing`、`fab:menu`、`more:menu`
   - `board:top`、`board:bottom`
   - `homework-card:actions`、`homework-card:badge`
   - `editor:toolbar`、`transfer:menu`（`template:source` 留待模板页独立完成后按需补充）
2. **Theme Tokens + 可选背景层**：宿主定义稳定语义化 CSS 变量，主题类扩展无需注入 JS 即可安全换肤。
3. **展示/数据 Hook**：在 QuickJS 中对作业展示副本做排序、分组、附加倒计时/进度条/文案标记（不改原始数据）。
4. **可替换主看板视图**：允许扩展注册全屏沙箱 `iframe` 作为替代看板，用户在设置中主动切换，随时可切回原版。

### D6 主窗口 CSS / JS 注入：显式声明 + 强制高风险 Dialog

满足开发者“深度魔改已有前端”的需求，但绝不允许静默注入：

#### 1. 清单显式声明（独立高危权限）

```json
{
  "id": "com.example.glass-theme",
  "name": "磨砂看板美化",
  "version": "0.1.0",
  "minHostVersion": "0.2.0",
  "permissions": [
    "homeworks:read",
    "ui:inject-css",
    "ui:inject-js"
  ],
  "inject": {
    "css": ["inject/style.css"],
    "js": ["inject/script.js"],
    "targets": ["main"],
    "reason": "调整作业卡片圆角毛玻璃效果，并在标题旁挂载快捷统计浮条"
  },
  "signature": null
}
```

- `ui:inject-css`（样式注入）：显式声明后即可直接启用（**不弹出确认框**），仍受安全模式一键控制与常驻标签标识。
- `ui:inject-js`（**极高风险 / 非沙箱**）：脚本将在主窗口上下文执行，可访问主窗口全部能力（含 `fs:allow-write-file`、`dialog:allow-save`、`autostart:default`、`clipboard-manager` 等）及全部应用数据；**安装、启用或文件哈希变化时必须弹出高风险确认 Dialog**。
- 未在 `permissions` 声明且未在 `inject` 列出的文件一律拒绝加载；`inject` 文件只允许位于包内 `inject/` 目录，禁止引用远程 URL。
- `signature` 字段第一版仅作预留（暂不强制验签）；本地防篡改与重审批通过 SHA-256 完成，后续扩展市场再接入开发者签名校验。

#### 2. 强制风险确认 Dialog（`m3e-dialog` + `alert` + `disable-close`）

触发时机（仅针对 `ui:inject-js`，任一命中即弹出；纯 `ui:inject-css` 不再弹窗）：
- 首次安装包含 `ui:inject-js` 的扩展时；
- 扩展从“禁用”切换为“启用”时（若未记录对应 JS 文件哈希的批准状态）；
- 扩展更新后，**新增了 `ui:inject-js` 权限**或**任意 JS 注入文件的 SHA-256 哈希发生变更**时；
- 用户在扩展详情里手动重新开启“主窗口注入”开关时。

弹窗内容与交互要求：
- 标题明确分级：仅 CSS 时为「确认启用界面样式注入？」，含 JS 时为「高风险：确认启用主窗口脚本注入？」。
- 视觉区分普通沙箱权限与注入权限（警示色标签 + 风险级别说明）。
- 清晰展示：扩展名称/ID/版本、开发者填写的 `reason`、待注入文件清单（含大小与短哈希）、影响窗口范围。
- 若含 `ui:inject-js`，额外明确告知：**“该脚本将绕过扩展沙箱，可读写你的全部作业数据，并调用应用拥有的文件写入、弹窗、自启等系统权限。”**
- 交互防误触（已拍板：**B**）：
  - 含 `ui:inject-js` 时，**必须勾选「我了解风险并信任此扩展来源」且完成 3 秒倒计时**，才能点击「仍要启用注入」。
  - 开发者模式**默认不豁免**弹窗（后续如需提效，最多允许仅对本机目录挂载的特定扩展记住当前会话免倒计时）。
- **不支持注入权限降级**（已拍板：**A**）：弹窗只提供「取消」和「仍要启用注入」两个选择；拒绝注入即拒绝安装/启用整个扩展，避免状态分支复杂化。

#### 3. 持续标识、哈希校验与可控回滚

- `registry.json` 按扩展记录：
  - `approvedInjectPermissions`: 已批准的 `ui:inject-css` / `ui:inject-js`
  - `approvedInjectHashes`: `{ "inject/style.css": "<sha256>", "inject/script.js": "<sha256>" }`
- 每次启动/加载注入前校验实际文件 SHA-256；**哈希不匹配时立刻拒绝注入、记 warn 日志并提示用户重新确认**。
- 已安装列表、扩展详情页与诊断报告中，凡含注入权限的扩展必须展示常驻角标（如「已注入样式」「已注入脚本」），并支持单独开关注入而不必卸载整个扩展。
- **CSS 注入实现**：由宿主读取已批准文本，以 `<style data-extra-id="<id>">` 挂载；禁用时即时移除。
- **JS 注入实现**：不放宽主窗口 CSP 为 `unsafe-inline`/`unsafe-eval`；通过受控独立协议前缀（如仅允许已审批且哈希匹配文件的协议源）或经 Rust 审批门控后注入执行，并记录 `extra.inject.js` 审计日志。
- **错误隔离**：JS 注入脚本的错误尽量包裹归类为 `extra.inject.<pluginId>`，写入 `logger.rs`，不直接混入宿主 Sentry 错误统计。
- **安全模式一键兜底**：提供全局“安全模式”（支持桌面端 `--safe-mode` 启动参数、设置页开关、以及连续启动崩溃达到阈值时自动进入）；安全模式下跳过全部 扩展和全部 CSS/JS 注入，确保主应用始终可恢复。

### D7 权限模型（Rust 层强校验）

| 权限 | 风险等级 | 说明 |
| --- | --- | --- |
| `homeworks:read` | 普通 | 读取作业列表与订阅 `homework.changed` |
| `homeworks:write` | 中 | 新增/修改/删除作业（强制走 `AppDataCoordinator` + 时间机器） |
| `vocabulary:read` / `vocabulary:write` | 普通 / 中 | 读写科目与标签词库 |
| `settings:read` | 普通 | 读取非敏感展示设置（标题、缩放、主题等） |
| `storage:own` | 普通 | 访问扩展私有 KV、私有目录与（后期）独立 SQLite |
| `http:<origin>` | 中 | 经宿主 Rust 代理发起 HTTP/WS 请求，仅放行声明的 origin（无 CORS 限制） |
| `clipboard:write` | 普通 | 仅在用户交互触发时写入剪贴板 |
| `notify` | 普通 | 触发本地通知/应用内提示 |
| `ui:nav` / `ui:slot` / `ui:theme` / `ui:board-view` | 普通 | 使用对应前端扩展点或替换主看板视图 |
| `platform:desktop:window` 等 | 中（仅桌面） | 桌面端可选增强能力，移动端自动不可用或降级 |
| `ui:inject-css` | **高** | 主窗口 CSS 注入（触发风险确认 Dialog） |
| `ui:inject-js` | **极高** | 主窗口 JS 注入（非沙箱，触发强风险确认 Dialog） |

> 权限校验一律在 Rust 宿主层完成；前端 UI 隐藏按钮只是体验优化，不作为安全边界。

### D8 复用现有基础设施

- **持久化目录隔离**：
  - `<app_data_dir>/extras/registry.json`：安装清单、启停态、已授权权限、注入审批与哈希。
  - `<app_data_dir>/extras/<plugin-id>/pkg/`：解压后的只读扩展包。
  - `<app_data_dir>/extras/<plugin-id>/data/`：扩展私有数据，严禁扩展接触 `profile.json` / `app-data.json`。
- **作业写入与回滚**：
  - `SnapshotSource`（`time_machine.rs`、`src/types/time-machine.ts`）新增 `ExtraPlugin`（`"extra-plugin"`）。
  - 所有 `homeworks:write` / `vocabulary:write` 操作复用 `AppDataCoordinator`、`normalize_app_data`、`write_app_data_preserving_profile` 和 `glycoprotein.emit_homework_changed`。
- **作业扩展字段（可选）**：
  - 后续在 `HomeworkRecord` 增加可选字段 `ext?: Record<string, Value>`，按 `<plugin-id>` 命名空间隔离，向后兼容旧数据。
- **日志与诊断**：
  - 接入 `logger.rs`，`operation` 统一为 `extra.<pluginId>.<action>`。
  - 诊断报告附加已安装扩展摘要（id、version、enabled、backendKind、是否启用 CSS/JS 注入）。
  - 扩展内部错误默认**不上报宿主 Sentry**。

### D9 容错与退避

- 复用 `glycoprotein_service.rs` 的退避重试模式（失败次数 + `retry_not_before`），防止后端扩展崩溃后无限重启。
- 记录一次启动标记（启动中写状态，首屏稳定渲染后清除）；连续异常退出达阈值（如 3 次）时自动进入安全模式并提示用户排查最近启用/注入的扩展。

### D10 桌面增强与外部联动分层

- 全平台 Extra 专注五端一致能力；桌面专属能力需在 `manifest.json` 声明 `platforms`，移动端遇到不支持能力时自动隐藏或明确提示。
- 现有 `glycoprotein_service.rs` 继续服务于独立外部程序（Python/Go/C#/.NET 等桌面常驻伴生应用），与 Extra 体系互不干扰。

## 模块与文件规划

### 后端（`src-tauri/src/`）

- 新增 `extra/mod.rs`：模块入口与统一错误/状态类型。
- 新增 `extra/manifest.rs`：`manifest.json` 反序列化、校验、权限分级（含注入权限识别）、SHA-256 校验。
- 新增 `extra/registry.rs`：`<app_data_dir>/extras/` 管理、`.nex` 解压与松散目录导入（防 Zip Slip + 限额）、`registry.json` 原子读写、注入审批记录。
- 新增 `extra/protocol.rs`：`extra://`（及注入资源）自定义协议处理，统一屏蔽跨端 URL 差异。
- 新增 `extra/backend.rs`：`ExtraBackend` trait 定义与生命周期调度、退避重试。
- 新增 `extra/quickjs_runtime.rs`：`rquickjs` 解释器运行时、内存/超时限制、Host API 注入。
- 新增 `extra/host_api.rs`：权限校验、作业/词库读写桥（调用现有 `AppDataCoordinator` 与时间机器）、私有 KV/文件、受白名单约束 HTTP 代理。
- 修改 `src-tauri/src/lib.rs`：注册 `extra://` 协议、初始化 `ExtraManager`、暴露 Tauri commands、支持 `--safe-mode`。
- 修改 `src-tauri/src/time_machine.rs`：`SnapshotSource` 新增 `ExtraPlugin`。
- 修改 `src-tauri/src/diagnostics.rs`：诊断报告/诊断包附带已安装扩展摘要。
- 修改 `src-tauri/src/commands.rs`：作业/词库变更时通知 `ExtraManager` 广播事件。

### 前端（`src/`）

- 新增 `src/types/extra.ts`：清单、权限、注册表、RPC 与注入审批类型。
- 新增 `src/services/extra.ts`：Tauri invoke 封装、自定义协议 URL helper、事件订阅。
- 新增 `src/services/extra-bridge.ts`：`iframe` `postMessage` JSON-RPC 宿主桥接与权限/来源校验。
- 新增 `src/services/extra-injector.ts`：主窗口 CSS/JS 注入挂载、卸载、错误归类与安全模式跳过。
- 新增 `src/components/ExtraIframeHost.vue`：沙箱 `iframe` 承载与主题/上下文同步。
- 新增 `src/components/ExtraInjectConfirmDialog.vue`：CSS/JS 注入高风险确认弹窗（`m3e-dialog`）。
- 新增 `src/views/SettingsExtrasView.vue`：扩展列表、安装/卸载、启停、注入开关、风险徽章、安全模式入口、开发者模式。
- 新增 `src/views/ExtraPageView.vue`：`/extra/:pluginId` 独立页面承载。
- 修改 `src/router.ts`、`src/settings/sections.ts`、`src/layouts/AppShell.vue`：接入路由、管理页与基础 UI 槽位。
- 修改 `src/types/time-machine.ts`：同步 `extra-plugin` 来源类型。

## 阶段

### P0：五端编译验证 + 规范定型（先做，避免返工）

1. **直接在 `dev` 分支**引入最小 `rquickjs` 调用，通过 `.github/workflows/dev-release.yml` 验证 **Windows / macOS / Linux / Android（4 ABI）/ iOS（`aarch64-apple-ios`）** 五端编译（注意 `dev-release.yml` 会发布 Canary 预发布包，仅推代码变动会触发）。
2. 敲定 `manifest.json` Schema、权限枚举、`postMessage` RPC 协议、`inject` 哈希审批规则（预留可选 `signature` 字段）。
3. **验收**：五端 CI 均编译通过并可执行一段带内存/超时限制的 QuickJS 脚本；规范文档定稿。

### P1：包管理 + 安全闸门 + 纯前端沙箱

1. 实现 `extra/manifest.rs`、`extra/registry.rs`、`extra/protocol.rs`、`SettingsExtrasView.vue` 与 `ExtraInjectConfirmDialog.vue`。
2. 实现安装 `.nex`（防 Zip Slip + 限额）、导入松散目录、卸载、启停、安全模式（`--safe-mode` + 设置开关 + 崩溃检测）。
3. 实现 `ExtraIframeHost.vue` + `extra-bridge.ts`、`nav:item` 与 `settings:section` 槽位。
4. 实现 `ui:inject-css` 的弹窗确认、哈希校验、挂载与实时卸载。
5. **验收**：纯前端扩展可安装运行且无法访问 `__TAURI_INTERNALS__`；带 `ui:inject-css` 扩展在安装/启用/改文件哈希时必弹确认 Dialog，选取消不会注入，安全模式可跳过。

### P2：QuickJS 后端 + 核心 Host API

1. 实现 `ExtraBackend` trait + `quickjs_runtime.rs` + 退避重试 + 内存/超时限制。
2. 接通 `homeworks:read`/`write`、`vocabulary:*`、`settings:read`、`storage:own`（私有 KV/文件）、受白名单约束 `http.fetch`、`notify`、`log`。
3. 接通 `SnapshotSource::ExtraPlugin` 与 `homework.changed` 事件广播。
4. 诊断包附带扩展摘要。
5. **验收**：一个 TS 后端扩展可响应前端 RPC、读写作业并在时间机器看到 `ExtraPlugin` 快照、死循环会被超时打断不卡死主界面。

### P3：扩展槽位补全 + JS 注入 + 可替换主看板

1. 补全 `board:top`、`board:bottom`、`homework-card:actions`、`homework-card:badge`、`fab:menu`、`app-bar:trailing`、`editor:toolbar`。
2. 实现展示/数据 Hook、Theme Tokens 与可选背景层。
3. 实现 `ui:inject-js` 的强风险确认 Dialog（勾选确认 + 3 秒倒计时，拒绝即不启用）、哈希校验、受控加载（不放宽 `unsafe-inline`/`unsafe-eval`）、审计日志与错误归类。
4. 支持可替换主看板视图（`ui:board-view`）与一键切回原版。
5. **验收**：扩展可往现有界面加按钮/小组件、可替换主看板；`ui:inject-js` 未经勾选与倒计时确认绝不执行，篡改注入文件后自动停用并重弹弹窗，开启安全模式完全跳过。

### P4：开发者体验与生态

1. 发布最小 `@sh2/extra-sdk`（前端桥、后端类型、`esbuild` 模板配置、Mock Runner）与扩展模板仓库。
2. 开发者模式：挂载本地目录免打包、一键重载前后端、实时查看该扩展日志。
3. 视需求增加扩展独立 SQLite、可选桌面专属能力（窗口/快捷键/托盘项）与 `wasmi` 备选运行时适配器。
4. 编写 1～2 个官方示例扩展（如倒计时/课表小组件、主题美化扩展）。

## 风险与对策

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| **`rquickjs` 在 Android / iOS 交叉编译踩坑** | 含 C 源码，移动端工具链可能报错 | 列入 **P0 第一优先级**提前验证；若确实难以维护，立即切换纯 Rust 的 `wasmi`（或评估 `boa_engine`） |
| **iOS App Store 动态代码执行审核（Guideline 2.5.2）** | 上架 App Store 时可能被要求说明或限制 | 纯解释执行无 JIT、严格权限沙箱、不改变 App 核心用途；若确定要上 App Store，需提前评估是否限制远程扩展下载 |
| **`ui:inject-js` 绕过沙箱获取主窗口全部权限** | 恶意扩展可读写文件、改自启、窃取数据 | 清单显式声明 + 强制高风险 Dialog（勾选确认）+ 哈希校验 + 审计日志 + 常驻风险角标 + 安全模式兜底 |
| **主窗口 CSP 被放宽导致 XSS 面扩大** | 影响宿主自身安全 | 禁止改成 `unsafe-inline` / `unsafe-eval`；走独立受控协议或哈希校验注入门控 |
| **注入 CSS/JS 破坏 Vue / `@m3e/web` 升级兼容性** | 升级后界面错位或白屏 | 官方主推 UI Slots + Theme Tokens + 可替换主看板；文档明确注入属于不稳定高级接口 |
| **各端自定义协议 URL 与后台生命周期差异** | 移动端加载失败或定时器失效 | 宿主统一生成协议 URL；后端严格事件驱动，不假设常驻 |
| **扩展误改/损坏用户作业数据** | 数据丢失 | 写操作必经 `AppDataCoordinator` + `normalize_app_data` + `SnapshotSource::ExtraPlugin` 可回滚 |
| **扩展卡死启动** | 用户打不开应用 | 启动崩溃计数 + 自动进入安全模式 + `--safe-mode` 参数 + 设置页一键停用全部 |

## 检查

- `cargo test --manifest-path src-tauri/Cargo.toml`
- `npm run build`
- `npm run format:check`、`npm run format:rust`
- P0 起额外补跑目标移动平台的 Rust/Tauri 构建检查

## 已拍板

1. **`ui:inject-js` 确认门槛 → B**：勾选「我了解风险并信任此扩展来源」+ 3 秒倒计时；开发者模式默认不豁免。
2. **注入权限降级 → A**：不支持 `optional: true` 降级，拒绝注入即拒绝安装/启用整个扩展。
3. **P0 五端编译验证分支 → 直接 `dev` 分支**：利用 `.github/workflows/dev-release.yml` 跑全平台（Windows / macOS / Linux / Android 4 ABI / iOS）编译验证；注意该流水线成功时会替换 GitHub `Canary` 预发布包。
4. **扩展包校验与签名 → 先 SHA-256，之后签名**：第一版仅做本地 SHA-256 防篡改与重审批，`manifest.json` 预留可选 `signature` 字段，后续扩展市场阶段再接入开发者验签。
5. **与未完成“模板”页面的关系 → A**：先各写各的、互不阻塞；后续如有需要再补 `template:source` 适配层。
