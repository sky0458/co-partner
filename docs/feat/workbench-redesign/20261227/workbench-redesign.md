# Co-Partner Web 工作台重构设计与实现记录

- 分支：`feat/workbench-redesign`
- 日期：2026-12-27
- 设计基线：基于已审阅通过的交互原型（`demo` 分支 `docs/demo/20261227/workbench-redesign-demo.html`）

## 1. 重构目标与原则

针对旧版 Web 工作台存在的单文件过重、信息层级扁平、项目/权限/凭据管理与需求观察割裂、多人类邀请与实际单管理员使用模型不匹配等问题，本次重构在不破坏既有四层架构、安全边界与 41 个 MCP 工具契约的前提下，对 Web 工作台及配套观察/管理接口进行了系统性重构：

1. **信息架构清晰**：重构为 5 个主导航模块——**待我处理（Inbox）**、**需求（看板/列表 + 右侧详情抽屉）**、**项目（正式项目/历史归档 + 详情子页）**、**连接与凭据（管理员）**、**设置（个人凭据、安全会话与主题）**，并支持全站 URL 深链与 `⌘K` 全局命令面板。
2. **单管理员人类模型收口**：移除 Web 端多人类邀请与管理员升降权入口（`/ui/invitation`、`InviteHuman`、`RevokeInvite`、`SetAdministrator`、`Topic::ManageInvites`），保留单管理员负责项目、执行器与机器接入邀请的清晰边界；离线恢复与历史账号数据维持向后兼容迁移不变。
3. **实时观察与操作合一**：需求看板按 6 阶段执行流水线（未开始 / 开发 / 验证 / 审查 / 交付 / 已完成）实时同步，抽屉内统一收口概览、正文与验收、执行时间线、证据与审查（含独立人工审查与证据核验）、交付控制、审计与历史版本，所有变更实时经 WebSocket 推送反馈。
4. **移除重型 UI 依赖**：彻底移除 `flowbite` 与 `flowbite-svelte`，以原生 Svelte 5 runes + TypeScript + 统一设计令牌 CSS（浅色/深色/跟随系统三态）实现高可读、低冗余的工程控制台。

## 2. 后端变更摘要（严格遵守四层架构）

所有变更均沿 `entry -> service -> domain -> infrastructure` 单向调用，公共契约仅存放于 `contracts`：

- **`crates/contracts`**
  - [`observer.rs`](../../../crates/contracts/src/observer.rs)：新增 `Topic::Inbox`、`Topic::Executors`，为 `Observation` 增加 `board`、`stage`、`priority_band`、`include_archived` 查询参数；移除不再使用的 `Topic::ManageInvites`。
  - [`web_admin.rs`](../../../crates/contracts/src/web_admin.rs)：移除 `InviteHuman`、`RevokeInvite`、`SetAdministrator`；为 `RotateClientKey` 新增 `grace_seconds: Option<i64>` 轮换宽限期字段。
- **`crates/infrastructure`**
  - [`git_manager.rs`](../../../crates/infrastructure/src/git_manager.rs) / [`git_manager/registry.rs`](../../../crates/infrastructure/src/git_manager/registry.rs)：为 `TrustedGit` 增加 `head_commit(repository, target_ref)`，读取本地受信仓库当前 `HEAD` SHA、提交主题与时间，用于激活需求时自动预填基准提交。
  - [`access_key.rs`](../../../crates/infrastructure/src/access_key.rs) / [`native_admin.rs`](../../../crates/infrastructure/src/native_admin.rs)：基于现有 `mcp_access_keys.expires_at_sec` 零迁移实现密钥轮换宽限期（`1..=604800` 秒，支持立即吊销 `0` 秒及不设宽限保留旧密钥）；同步收口单管理员身份管理命令与错误码。
  - [`observer.rs`](../../../crates/infrastructure/src/observer.rs) / [`tasks.sql`](../../../crates/infrastructure/src/observer/tasks.sql) / [`detail.sql`](../../../crates/infrastructure/src/observer/detail.sql) / [`inbox.sql`](../../../crates/infrastructure/src/observer/inbox.sql)：
    - `tasks.sql` 新增 6 阶段流水线 `stage` 派生、阶段统计 `stageCounts`、优先级分段过滤、归档开关、工作项状态 `workState`、待对账/待决策标记及看板模式分阶段取数；
    - `detail.sql` 改为结构化英文键名输出并保持 100 条大验收项分页及真实 UTF-8 字节预算；
    - 新增 `inbox.sql` 聚合当前登录者的待对账执行、待人工决策、待验证证据、待独立审查与待授权交付事项；
    - 新增 `Topic::Executors` 聚合执行器画像、关联客户端与在途执行状态；
    - 详情元数据按需返回当前项目成员角色 `actorRoles` 与受信仓库 `trustedHead`。
- **`crates/domain` 与 `crates/service`**
  - [`crates/domain/src/control.rs`](../../../crates/domain/src/control.rs) 与 [`crates/service/src/control.rs`](../../../crates/service/src/control.rs)：补充受信仓库 `HEAD` 查询能力及 Web 业务操作编排，支持 `evidenceVerify`、`deliveryPrepare`、`deliveryConfirm`（严格执行独立验证/交付门禁与项目所有者授权校验，不放宽任何域不变量）。
- **`crates/entry`**
  - [`crates/entry/src/workbench.rs`](../../../crates/entry/src/workbench.rs)：移除 `/ui/invitation` 路由；注册 `evidenceVerify`、`deliveryPrepare`、`deliveryConfirm` 到 `/ui/manage/business`；扩展静态 SPA 白名单路由（`/inbox`、`/requirements/:pid/:rid`、`/projects/:pid`、`/connections/:agent`、`/settings`、`/connect`）以支持深链直达与刷新恢复。

## 3. 前端模块化重构（`frontend-svelte/`）

- **构建与路由**：
  - 移除 `flowbite` / `flowbite-svelte`；
  - `svelte.config.js` 配置 `@sveltejs/adapter-static`（`fallback: "index.html"`）与 CSP `mode: "hash"`；
  - `src/routes/+layout.ts`（`ssr: false, prerender: false`）配合 catch-all `src/routes/[...path]/+page.svelte` 处理工作台 SPA 深链，`src/routes/connect/+page.ts` 保留独立预渲染（`build/connect.html`）与 `#invite=` 哈希剥离。
- **核心通信与状态**：
  - `src/lib/live.ts`：保留 `co-partner.observe.v1` WebSocket 协议、单次 nonce/proof 鉴权、分片原子重组与错误重试，新增连接状态监听 `onConnectionChange` 与手动重连 `reconnectNow()`；
  - `src/lib/router.svelte.ts`：统一深链解析、History API 导航、登出/撤权时路径重置（防止跨身份残留旧实体的抽屉状态）；
  - `src/lib/toasts.svelte.ts`：全局轻量提示与撤销/二次确认弹窗协调器；
  - `src/lib/labels.ts`：集中维护中文状态标签、阶段定义、优先级计算与符合域不变量的默认策略模板（`lease` 60–900s、必选验证、独立审查、`BLOCKER` 阻断、所有者交付授权与隔离 worktree）。
- **视图组件拆分**：
  - `src/lib/ui/`：`Icon.svelte`、`Modal.svelte`、`ConfirmModal.svelte`、`ToastHost.svelte`、`MarkdownView.svelte`、`CommandPalette.svelte`；
  - `src/lib/views/`：`AuthGate.svelte`、`InboxView.svelte`、`RequirementsView.svelte`、`RequirementDrawer.svelte`、`RequirementModals.svelte`、`HumanReviewPanel.svelte`、`DeliveryPanel.svelte`、`ProjectsView.svelte`、`ProjectDetailView.svelte`、`ProjectPolicyEditor.svelte`、`ProjectHistoryTab.svelte`、`ConnectionsView.svelte`、`SettingsView.svelte`。
- **安全与性能约束保持**：
  - HttpOnly `SameSite=Strict` Web JWT Cookie + `X-CP-CSRF` + 同源校验，不将令牌写入 `localStorage` / `sessionStorage`；
  - 跨标签页 `BroadcastChannel` 登出联动；撤权或断线时清空缓存的需求对象与敏感正文；
  - 需求搜索防抖保持 `12ms` 以满足 10,000 行数据集热过滤 P95 ≤ 100ms 预算；历史归档搜索防抖保持 `220ms` 并保持防竞态语义；
  - 所有观察订阅 `limit` 严格限制在 `1..=100`。

## 4. 验收范围与边界说明

- 本分支已完成代码实现、前端静态构建、Rust debug/release/qualification-fixtures 编译、后端架构/数据字典/单测/Clippy/Fmt 门禁，以及基于本地临时隔离 SQLite + 自签 HTTPS/WSS + 真实无头 Chrome 的既有全套端到端集成与 10,000 行性能测试。
- 遵守项目协作约束：本次仅适配既有自动化测试脚本，未新增额外前端自动化测试任务；未自动合并或推送至 `main` 分支；真实生产 HTTPS 入口、外部 GitHub 账号联调与正式发布需另行独立验收。
