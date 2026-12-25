# Extra 扩展系统接手文档

> 最后更新：2026-12-25  
> 当前分支：`feat/extra-plugins-p2`（基于 `dev` 切出，包含尚未提交的 P2 改动）

## 1. 当前进度总览

| 阶段 | 状态 | 说明 |
| --- | :---: | --- |
| **P0 五端编译验证** | ✅ 已完成 | `rquickjs 0.15` 已通过 Windows / macOS / Linux / Android（4 ABI）/ iOS（`aarch64-apple-ios`）CI 验证；`dev-release.yml` 与 `build.yml` 均已同步 `bindgen` 配置 |
| **P1 包管理与前端沙箱** | ✅ 已完成 | `.nex` 包解压、松散目录导入（带 `m3e-callout` 安全提醒）、`extra://` 协议 + 严格 CSP、安全模式、主题 Token 同步、卸载确认、CSS 注入直接启用 |
| **P2 QuickJS 后端与核心 Host API** | ⚠️ 代码完成 / 待实测提交 | `ExtraBackend` + `QuickJsBackend` + `host_api` + 时间机器 `ExtraPlugin` + `homework.changed` 广播 + 诊断摘要已实现，**Rust 20/20 测试通过、前端构建通过**；尚缺 `http.fetch` 白名单网络代理 |
| **P3 扩展槽位与 `ui:inject-js` 加载器** | ⏳ 未开始 | UI 槽位（`board:top/bottom`、`homework-card:*`、`fab:menu` 等）、可替换主看板、以及 **`ui:inject-js` 主窗口受控执行器**（目前只有校验、哈希审批与强风险弹窗） |
| **P4 SDK 与开发者体验** | ⏳ 未开始 | `@sh2/extra-sdk`、`.nex` 打包脚本、热重载、扩展日志面板 |

## 2. 已拍板的关键决策

1. **全平台统一技术栈**：Windows / Linux / macOS / Android / iOS 五端统一使用 **TS 方案（后端 `rquickjs` 无 JIT 解释器 + 前端 `extra://` + `<iframe sandbox>`）**。
2. **包格式**：打包扩展统一后缀为 **`.nex`**（本质 zip，路径分隔符必须为 `/`）；桌面端另支持**松散目录导入**（点击「选择目录」前弹 `m3e-callout` 安全提醒）。
3. **注入权限分级**：
   - `ui:inject-css`：显式声明即可直接安装与启用，**不弹窗**；卡片常驻「已声明样式注入」标签；安全模式可一键跳过。
   - `ui:inject-js`：**极高风险（非沙箱）**，安装 / 启用 / 文件 SHA-256 变更时必弹 `m3e-dialog`（`m3e-callout variant="error"` + **勾选「我了解风险并信任此扩展来源」+ 3 秒倒计时**）；**不支持 `optional` 降级**（拒绝即不安装/不启用）。
4. **校验与签名**：第一版仅做本地 **SHA-256** 防篡改与重审批；`manifest.json` 预留可选 `signature` 字段，待插件市场阶段接入验签。
5. **与模板页面解耦**：未完成的“模板”页面先独立开发，不阻塞 Extra 系统。
6. **UI 规范**：所有提示/告警块统一使用 `@m3e/web` 原生 `<m3e-callout>`，不手写提示框样式。
7. **权限边界**：`host.getContext` 仅返回 UI 适配必需项（`isMobileLayout`、`isDarkTheme`、`themeTokens`）；`title`、`backgroundOpacity`、`homeworkScale` 仅通过校验了 `settings:read` 的 `settings.read` 返回。

## 3. 代码地图

### Rust 后端（`src-tauri/src/`）
- `extra/mod.rs`：`ExtraManager`（含 `--safe-mode`、崩溃守卫、后端退避）、16 个 Tauri 命令、`TauriHostApi`、`extra_backend_call`、`broadcast_homework_changed`。
- `extra/manifest.rs`：`manifest.json` 校验（ID、相对路径、远程 URL 禁止、`minHostVersion`、显式注入权限、预留 `signature`）。
- `extra/registry.rs`：`.nex` 解压与松散目录读取（防 Zip Slip、拒符号链接、单文件 10 MB / 总 64 MB / 最多 1000 文件）、`registry.json` 原子写、JS 注入哈希审批、CSS 注入加载、私有 KV、连续 3 次启动崩溃自动进安全模式。
- `extra/protocol.rs`：`extra://` 自定义协议，只读托管已启用扩展的 `pkg/frontend/`，附带严格 `Content-Security-Policy`（`connect-src 'none'`、`script-src 'self'`、`object-src 'none'`）。
- `extra/sha256.rs`：零外部依赖纯 Rust FIPS 180-4 SHA-256。
- `extra/host_api.rs`：`HostApiHandler` trait、`dispatch_host_call`、权限强校验（`homeworks:read/write`、`vocabulary:read/write`、`storage:own`）、作业输入解析。
- `extra/backend.rs`：`ExtraBackend` trait、`BackendInvocation`、`BackendBackoffTracker`（10s → 30s → 60s）。
- `extra/quickjs_runtime.rs`：`QuickJsBackend`（16 MB 内存上限、500 ms 超时中断、`ctx.drain_jobs()` 处理 `async/await`、注入冻结的 `ctx` 与 `defineExtraPlugin`）。
- 宿主衔接点：`lib.rs`、`commands.rs`（`AppDataCoordinator::read_app_data_locked` / `mutate_app_data` 与 `homework.changed` 广播）、`time_machine.rs`（`SnapshotSource::ExtraPlugin`）、`diagnostics.rs`（诊断报告附加 `Extra 扩展` 摘要）。

### 前端（`src/`）
- `types/extra.ts`：类型定义与权限辅助函数。
- `services/extra.ts`：invoke 封装、跨端协议 URL 生成（兼容 `tauri dev` 下 Windows/Android 使用 `http://extra.localhost`）、响应式状态。
- `services/extra-bridge.ts`：`postMessage` JSON-RPC 桥接（精确 origin 校验、`host.getContext` / `settings.read` / `storage.*` / `log.*` / `backend.call`）。
- `services/extra-injector.ts`：主窗口 `<style data-extra-style-id="...">` 挂载与实时卸载。
- `components/ExtraIframeHost.vue`：沙箱 `iframe` 宿主、同步 14 个 `--md-sys-color-*` 变量并监听系统深浅色切换。
- `components/ExtraInjectConfirmDialog.vue`：仅针对 `ui:inject-js` 的极高风险确认弹窗（支持 `vA → vB` 更新提示）。
- `views/SettingsExtrasView.vue`、`views/ExtraPageView.vue`：管理页（安全模式、`.nex`/目录导入、卸载确认、风险标签）与 `/extra/:pluginId` 承载页。
- 宿主衔接点：`layouts/AppShell.vue`、`router.ts`、`settings/sections.ts`、`composables/useAppBootstrap.ts`（监听 `extra-app-data-changed` 自动重载数据）、`types/time-machine.ts`、`domain/time-machine.ts`。

## 4. 已知问题与安全重点（接手必看）

1. **【高优先级】Windows WebView2 子 `iframe` 暴露 `window.__TAURI_INTERNALS__`**
   - 现象：在 `hello-extra`（`http://extra.localhost`）的沙箱自检中，实测 `typeof window.__TAURI_INTERNALS__ !== "undefined"`。
   - 根因（已核实本地源码）：`wry-0.57.0/src/webview2/mod.rs:1377` 使用 `AddScriptToExecuteOnDocumentCreated`，该 WebView2 API 不支持 `for_main_frame_only`，导致 Tauri 初始化脚本注入进了所有子 `iframe`。
   - **待确认**：`hello-extra` 中新增的 `probeDirectInvoke()` 最初未加超时，实测时因卡片空白（「啥也木有」）怀疑 `internals.invoke("extra_status")` 在子 `iframe` 里永久挂起不 resolve；**现已给 `probeDirectInvoke()` 补上 2 秒超时**，接手后请第一时间重新导入 `hello-extra` 确认结果是「已被拦截或无响应」还是「可直调（高危！）」。
   - 若确认可直调，必须立即加固（例如改用独立无 Tauri 权限的 child webview 承载插件前端，或在 Rust/ACL 层隔离来源）。
2. **`http://extra.localhost` 下不同扩展共享 `localStorage`**
   - 规范要求扩展持久化必须走宿主 `storage:own`（Rust 侧按 `extras/<plugin-id>/data/kv.json` 物理隔离）；后续可评估独立子域或移除 `allow-same-origin` 替代方案。
3. **`ui:inject-js` 尚未接入主窗口运行时执行器**
   - 目前仅完成清单校验、弹窗确认、SHA-256 审批与篡改重审批；真正加载执行 `inject/script.js` 属于 P3（注意不要为此把主窗口 CSP 放宽为 `unsafe-inline`/`unsafe-eval`）。
4. **`http.fetch` 白名单网络代理未实现**
   - `extra://` 当前通过 `connect-src 'none'` 封死了直连外网；P2 后续需在 Rust 层补受 `manifest.json` 域名白名单约束的 HTTP 代理（复用 `Cargo.toml` 里按平台区分的 `native-tls` / `rustls`）。
5. **本地忽略目录提示**
   - `.gitignore` 当前忽略了 `/docs/` 和 `/examples/`：
     - 规划文档 `docs/extra-plugins-plan.md` 与示例扩展 `examples/extra-plugins/`（`homework-stats`、`class-timer`、`hello-extra`、`css-inject-demo`、`js-inject-demo`）**仅存在于当前本地工作区，不会随 git 提交**。
     - 若需团队协作共享示例或规划文档，请按需调整 `.gitignore` 或另行托管。

## 5. 接手后的推荐动作顺序

1. **先验证 `hello-extra`**：重新导入 `examples/extra-plugins/hello-extra`，查看「直调 invoke 实测」那一行结果（确认 WebView2 子 `iframe` 到底能否真正调用 `extra_status`）。
2. **完成 P2 端到端实测并提交**：
   - 导入 `examples/extra-plugins/homework-stats`，验证统计读取、快速新增作业自动刷新主看板、时间机器显示「Extra 扩展修改」、主看板增删后 `homework.changed` 事件更新。
   - 导入 `examples/extra-plugins/css-inject-demo` 验证免弹窗样式注入与安全模式移除。
   - 导入 `examples/extra-plugins/js-inject-demo` 验证勾选 + 3 秒倒计时弹窗及篡改后重审批。
   - 打开 **设置 → 诊断信息 → 生成报告** 确认含 `Extra 扩展` 摘要。
3. **补完 `http.fetch` 白名单代理**（联网环境引入 HTTP 客户端或复用已有依赖）。
4. **推进 P3**：`ui:inject-js` 受控加载器、更多 UI 槽位（`board:top/bottom`、`homework-card:*`、`fab:menu`、`app-bar:trailing`）、可替换主看板视图（`ui:board-view`）。
5. **推进 P4**：`@sh2/extra-sdk`、`.nex` 打包脚本、扩展日志查看入口、本地开发热重载。

## 6. 常用验证命令

```powershell
# Rust 单元测试（离线可用）
cargo test --manifest-path src-tauri/Cargo.toml --offline --lib extra::

# 前端类型检查与生产构建（Windows PowerShell 策略下用 npm.cmd）
npm.cmd run build

# Prettier 格式检查
npx.cmd prettier --check src/types/extra.ts src/types/time-machine.ts src/domain/time-machine.ts src/services/extra.ts src/services/extra-bridge.ts src/composables/useAppBootstrap.ts
```

## 7. 当前未提交改动清单（`feat/extra-plugins-p2`）

- 修改：`src-tauri/src/commands.rs`、`src-tauri/src/diagnostics.rs`、`src-tauri/src/extra/mod.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/time_machine.rs`、`src/composables/useAppBootstrap.ts`、`src/domain/time-machine.ts`、`src/services/extra-bridge.ts`、`src/services/extra.ts`、`src/types/time-machine.ts`
- 新增：`src-tauri/src/extra/backend.rs`、`src-tauri/src/extra/host_api.rs`、`src-tauri/src/extra/quickjs_runtime.rs`、`EXTRA_HANDOFF.md`

最近验证结果：`cargo test --offline --lib extra::` **20 / 20 通过（0 warnings）**，`npm.cmd run build` 通过。
