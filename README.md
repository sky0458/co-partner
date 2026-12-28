# Co-Partner

AI Native SDLC control plane: durable executable requirements, task dispatch and evidence-based development / review / test loops, optionally separating review and test identities, independent of a particular AI harness.

> Local v1 candidate: native SQLite + 42 MCP tools, real stdio, authenticated loopback Streamable HTTP, independent native-agent development/review handoff, durable execution and verified local Git delivery tested. Read-only GitHub CI/merge/release adapters are implemented and contract-tested, not verified against a live external account. External mutations are not automated by this service. Production GitHub, the trusted HTTPS ingress, external physical fencing and the authorization chain require separate acceptance; this branch is not deployed.

## 接入与管理（访问密钥版）

管理员打开「连接与凭据 → 新建接入邀请」，选择已存在的代理、设置权限上限，复制一次性邀请链接。接收人在链接中登记客户端名称，安全保存一次性显示的密钥。Muse、Dot 等客户端只需填入 **Streamable HTTP 地址** 和 **Bearer Access Key**。不需要回调、客户端密钥交换或登录代理；人类账号照常通过网页登录。

- [客户端、管理员与运维接入说明](docs/access-keys.zh-CN.md)
- 历史 OAuth→Access Key 切换需要客户端重新邀请；已接入 Access Key 的现役客户端不因本次 AI-native 流程调整而重新登记。独立 Web 会话、凭据及业务数据保留。

## Version 0.1.8 — 2026-12-28 · 真实外部结案候选（文档里程碑）

- 增加一个 OWNER 显式 co_partner_requirement_close_external：外部真实完成或被替代，区别于平台 DONE；只接受 DRAFT 或完全未执行 READY 双CAS。
- 0019独立不可变结案表保留具体需求版本、Owner、真实记录时间、可选外部发生时间、理由和证据指针。旧Run排队计划真实取消，不创建虚假执行/Review/Test/交付。Web详情与看板/统计及MCP查询同步，原16只读工具不变。
- [真实外部完成与替代结案决策及回退](docs/feat/requirement-external-closure/20261228/decision.zh-CN.md)。旧版本运行库需先备份，新SQLx迁移不可由旧二进制直接解释；未正式发布。

## Version 0.1.7 — 2026-12-28 · AI-native 统一 Agent 流程候选（文档里程碑）

沿用 README 的候选里程碑编号；当前 Cargo 软件包版本仍为 0.1.3，未在本次变更中正式发布新软件包版本。

- 用户在平台外进行需求分析，确认后冻结可执行需求；默认 `DEVELOP → REVIEW → VALIDATE（Test）→ DELIVER`，同一获得项目授权的真实 Agent 可分别领取开发、Review、Test，无需三个角色或换模型。
- 默认 1 位批准者，不强制独立 Review/Test；可以显式启用独立 Review、独立 Test 或多位不同批准者。可信 Git、证据权威核验、租约、项目成员和 OWNER 交付授权保持，不以自述或角色名称代替真实证据。
- 已冻结的旧工作流保留顺序和门禁；仅在满足实际候选、执行状态、双版本 CAS 等条件并经 OWNER 明确同意时迁移；不批量改写历史、不丢弃实际证据、不自动启动领取或交付。
- 混合阶段 DAG 的列表/看板/状态分面和阶段串按每个 Run 的冻结工作流排序；当前策略更新不会改变旧 Run 的显示顺序。追加回归及原 10k WSS 性能实测通过（热筛选 P95 48.5ms、提交可见 P95 62.2ms、HWM 153500 KiB）。
- [当前流程、MCP 客户端与迁移契约](docs/feat/ai-native-unified-agent/20261228/workflow.zh-CN.md)；旧文档中的强制独立与先验证后审查仅描述原流程，不是新建项目默认。云端候选真实端到端门禁已通过：Rust 75 项、Python 16 项、MCP/原流程及五个 AI-native 场景、实际 Release HTTP/WS 与 Chromium；10k 行热筛选 P95 48.2ms、提交到可见 P95 49.6ms，服务 HWM 175304 KiB（未改变原预算）。远端 CI、现役数据快照与正式部署仍需验证。

## Version 0.1.6 — 2026-12-28 · Rust 业务分层候选

- 后端合为一个 Cargo 包和一个对外程序。按业务拆分入口、用例、领域和事务接口，保留独立的外部系统适配层。
- 工作项与审核列表批量读取当前页事实。人工审核从工作台入口移到用例层，领取重放时重读当前租约。
- [架构检查](scripts/architecture_gate.py)在默认构建和资格测试配置下隔离编译真实组件。[决策记录](docs/refactor/rust-business-architecture/20261227/rust-modules.md)说明边界、回归范围和限制。

## Version 0.1.5 — 2026-12-27 · 密钥状态同步修复候选

- 密钥签发、轮换、废弃、删除及停用客户端后，立即通过现有 WebSocket 重新同步对应视图；不再展示过时密钥操作。一次性密钥回执独立显示，不依赖网络同步完成。测试覆盖主动延迟旧消息及新快照，不放宽后台认证门禁。

## Version 0.1.5 — 2026-12-27 · 观察权限与首次登录修复候选

- 执行代理的项目、角色及在途任务计数统一限定在可见项目和选中项目内；收件箱按项目过滤，全局密钥提醒按实际总数分页，不在项目收件箱重复显示。
- 管理员保存首次初始化回执后，确认服务端初始化状态再进入登录；检查失败可以重试，不会短暂显示已失效的初始化表单。
- 最近需求列表先按授权范围分页，使用当前版本的运行记录精确汇总状态；收件箱直接查活跃运行。连续搜索合并为最后的词，单次输入立即查询，不复用其他账号的结果。
- SQLite 0018 只添加按项目的标题覆盖索引，不改动表或业务数据。旧版无法原地打开新版库；部署前须隔离写入、保留并验证一致性快照，在放行写入前决定是否回退。详见[迁移和回退验证](docs/feat/workbench-redesign/20261227/0018-rollout.zh-CN.md)。

## Version 0.1.4 — 2026-12-27 · Web 工作台重构候选

- 按已审阅的交互设计重构 `frontend-svelte/`（Svelte 5 + TypeScript，移除 `flowbite` / `flowbite-svelte` 依赖）：统一为**待我处理（Inbox）、需求（6 阶段实时流水线看板/列表 + 详情抽屉）、项目（正式项目/策略编辑器/成员角色/历史归档）、连接与凭据、设置**五大模块，支持浅色/深色/跟随系统三态、全站 URL 深链与 `⌘K` 命令面板。
- 后端观察协议新增 `Topic::Inbox`（聚合待对账/待决策/待核验/待审查/待交付事项）与 `Topic::Executors`，扩展 `Topic::Tasks` 6 阶段流水线投影与看板分组计数，结构化 `Topic::Detail` 字段并按需返回项目角色与受信仓库 `HEAD` 提交；保留原真实 UTF-8 字节预算、100 条大验收项分页、256KiB 正文分页、分片原子重组及 10,000 行 P95 性能预算。
- Web 管理接口收口为单管理员模型：~~移除 Web 端多人类邀请与管理员升降权入口（`/ui/invitation`、`InviteHuman`、`RevokeInvite`、`SetAdministrator`、`Topic::ManageInvites`）~~；新增客户端访问密钥零迁移宽限期轮换（`grace_seconds`）及工作台业务操作 `evidenceVerify`、`deliveryPrepare`、`deliveryConfirm`。
- 完整设计说明见 [Web 工作台重构设计与实现记录](docs/feat/workbench-redesign/20261227/workbench-redesign.md)。本候选已完成隔离原生 SQLite、架构/数据字典门禁、真实 TLS/WSS Chrome 集成与 10,000 行性能验证；生产部署与外部账号联调仍需单独验收。

## Version 0.1.3 — 2026-12-24 · 任务观察台整改候选

- 登录与重连使用每次独立的随机 nonce 和短期单次 proof；不再使用共享 Cookie 识别观察会话。注销取消尚未完成的换票，拒绝错绑/重放。
- 当前需求状态按 head_version 的 Run 计算，保留历史执行记录。正文通过版本绑定的 WebSocket 按页读取，支持完整 256KiB UTF-8 内容；切换、撤权和断线时隐藏不再确认的正文。
- 详情按JSON UTF-8序列化预算及稳定行顺序分页，确保合法的100条大验收项完整可读，避免超长WS消息触发的反复断线。
- 所有观察Topic的逻辑页面与delta使用统一真实UTF-8字节预算及原子分片重组；保留原消息上限与稳定分页，长Git引用及完整活跃代理按需读取；全局/单连接缓存与并发输出限额。\n- 登出、会话失效与换身份清空身份相关筛选、关键词、详情与路径；目录跨页选中不缓存私密名称，单独授权查询确认当前项目/代理可见及启用，撤权清空选中。\n- 此候选仅为开发及独立验证输入；未完成私有实例、独立审查及正式交付。

## 任务观察台候选 · 2026-12-24

Svelte 5 + TypeScript 的独立只读工作台：需求列表/看板、项目、代理、验收与事件详情。业务查询和增量走 WebSocket；身份会话、静态文件及现有操作走 HTTP。原 MCP 41 工具不变，不开启自动执行。

独立前端构建目录：`frontend-svelte/`。唯一正式构建命令：`npm ci && npm run build`（Node 24）；生成 `build/`。唯一集成运行入口仍是仓库根构建的 Rust 二进制，不需要启动 Node 或前端开发服务器：

```sh
cargo build --locked --release -p co-partner
# 在原有可信 HTTPS 反代、静态访问密钥、loopback 等 serve-http 配置下：
CO_PARTNER_WORKBENCH_ASSETS="$PWD/frontend-svelte/build" target/release/co-partner serve-http /absolute/private/control.db
```

不设 `CO_PARTNER_WORKBENCH_ASSETS` 时保持原服务行为。工作台访问同源 `/`：人类用账号密码登录，服务端签发独立的 HttpOnly Web JWT Cookie。不要把机器访问密钥填进网页登录框。部署前核对[接口与验收说明](docs/co-partner/1a23345f-766d-47f7-ad7f-86388609f32f/5c64bcbb-e404-4f61-bf16-e466bcb5a7a0/02e10f4b-30ce-4c37-b367-8bc1f2dd3e2f/20261224/workbench.md)，云端/CI、独立实例与正式发布分别验收。

## 历史开发阶段快照（以下条目仅表示当时的实现状态）

### 0.1.3 独立审查与整改闭环 — 2026-12-24
- 独立审查发现→后继开发者领取缺陷和前候选→真实修复commit必须继承前候选→重新验证→累计贡献者排除→独立复审关闭阻断项→多人批准才DELIVER/APPROVED。
- 审查批准前即时重核权威证据；同一provider版本矛盾持久CONFLICT，仅更高独立版本可恢复。项目依赖原始tree完全相同条目判为继承，自身越权改变不被豁免。
- 当前真实核心工作流到APPROVED，交付与外部CI认证、其余接口尚未完成。

## 0.1.3 权威证据水位修复 — 2026-12-24
- 独立可信证据目录直接按scope查最新provider revision；最新FAIL即使尚无客户端上报也阻断。0003持久化水位，移除或回滚较新记录不能恢复旧PASS；验证报告、审查领取与重放均重查。

## 0.1.3 真实验证与独立审查领取切片 — 2026-12-24
- 实际候选 VALIDATE 领取并锁定 checkout SHA；证据仅先 REPORTED，独立 VERIFIER + 可信本地记录权威确认精确候选、来源及provider revision。迟到旧PASS不能覆盖新FAIL。
- 最新全部检查通过后进入 REVIEW，累计开发贡献者与已批准 reviewer 不可领取。review_submit/整改/完整交付仍待实现。
- 本地证据根由受信启动者设置 `CO_PARTNER_TRUSTED_EVIDENCE_ROOT` 为 Linux 私有0700目录，独立操作方产生0600 JSON记录；不自动访问任意URI，测试fixture不代表真实外部CI。

## 0.1.3 可信候选开发切片 — 2026-12-24
- 首轮 DEVELOP 成功报告：实际本地 Git 校验工作引用、候选完整提交、基准与依赖祖先、允许路径，形成不可变候选并进入 VALIDATE/QUEUED；未实现后续验证领取和门禁。
- 不确定失败进入 BLOCKED/PENDING；真实候选确认、项目私有资源且无未确认外部操作才释放。
- 领取按100条keyset扫描，跳过不适配能力/资源/依赖/历史；原 assignment 再返回前重新核验当前权限、fence和可信Git。

## 0.1.3 真实领取与续租开发切片 — 2026-12-24
- 首轮 DEVELOP 真正领取、租约/fence、项目私有资源独占、原回执与心跳续租；Git 基准必须在领取时重新核验。
- 32并发原生领取一个赢家，真实有效租约撤权与重授权保持待对账，过期模拟保持资源。当前仅首轮 DEVELOP；VALIDATE/REVIEW、后续重试、外部执行、对账及交付尚未完成，全球共享资源未配可信映射时不发放授权。

## 0.1.3 本地可信 Git 基准开发切片 — 2026-12-24
- 可选可信本地映射实际核验仓库 origin/完整 Git commit/目标引用祖先，0002迁移保存核验事实，未配置仍 UNVERIFIED。
- 仅本地明确配置的受信 checkout，不抓取远端、不保证远端当前ref；执行领取仍须重新核验。

## 0.1.3 身份与成员开发切片 — 2026-12-24
- 受信本地 operator 可预配 EXECUTOR 主体，管理员登记执行档案；所有者设置成员角色并保护最后一位 OWNER。安全撤权将受影响的在途执行原子置为 REVOKED、工作项 BLOCKED，待独立对账前不释放资源；实际领取尚未实现。
- DAG 单节点说明64KiB、最多1000边；策略排他资源为节点不可省略的强制集合，默认 anchor 仅引用完整冻结需求。

## 0.1.3 冻结运行开发切片 — 2026-12-24
- 真正持久化 Run/DAG 及默认 anchor，项目禁用、版本 CAS、路径/依赖限制；基准 OID 尚未通过可信 Git 来源验证，明确 UNVERIFIED。
- 尚未完成领取、执行、审查、交付和远程认证。

## 0.1.3 后续开发切片 — 2026-12-24
- 项目策略追加、项目启停新增两项真实 MCP 工具。
- 本地 SQLite 强制 Linux 专用私有目录与当前账户私有文件，拒绝不安全模式及链接；其他平台 ACL 尚未实现，拒绝启动。
- 独立 JSON Schema 2020-12 验证真实响应，补充字段限制；字节限制仍由 Domain 精确执行。

## Historical development snapshots: 0.1.3 — 2026-12-24
- RMCP 3.17.0 原生 JSON-RPC stdio 握手与五个真实工具，独立客户端跨进程验证 SQLite 幂等原始完整回执。
- 启动检查拒绝伪装 SQLite 内建前缀的触发器，需求版本保留未修改验收项 ID。
- 仅可信本地 OS 启动配置；非远程认证配置。

## Version 0.1.2 — 2026-12-23
- 原生 SQLite 项目注册/查询、需求创建/不可变版本更新/查询五个 Domain 命令；身份/项目授权、幂等和审计同事务，32 个 barrier 并发更新同一 revision 只允许一个成功。
- 启动核验实际 schema catalog 指纹（完整迁移链），删索引或篡改唯一性/partial predicate 的现有数据库拒绝打开。
- 尚未接通真实 MCP 传输及全部生命周期，不能部署为完整 SDLC 服务。

## Version 0.1.1 — 2026-12-23
- 加入 SQLx 原生 SQLite 版本迁移、WAL/FULL/外键/完整性启动检查和隔离文件重启测试；尚未接通业务 MCP。
- 完整中文数据字典与 DDL 注释，生成及覆盖校验纳入 CI。

## Version 0.1.0 — 2026-12-23
- Establish the complete v1 MCP contract, lifecycle, and SQLite schema design (design only, not an application migration).
- Use SQLite + SQLx first, with PostgreSQL deferred behind the same repository contracts. Validate the draft DDL against native SQLite.
- Establish root engineering constraints and strict four-layer dependency design.
- Implement the initial requirement creation and idempotent activation domain slice with test-only storage.
- Establish the architecture and CI gates before infrastructure integration. No production storage or MCP transport yet.

## Architecture

```text
controller / schedule / listener -> service -> domain -> repository / manager
```

One Rust package builds the `co-partner` executable. [Bootstrap](src/bootstrap.rs) wires typed components. [Controllers](src/controller) adapt MCP, HTTP and scheduled work. [Services](src/service) coordinate use cases across independent [domains](src/domain). Domains use [repositories](src/repository) for persistence and [managers](src/manager) for external systems. Only [data contracts](src/contracts) are shared across layers.

See [AGENTS.md](AGENTS.md) for mandatory dependency rules and the [architecture decision](docs/refactor/rust-business-architecture/20261227/rust-modules.md) for the compiler checks and an end-to-end review example.

## Detailed design

- [AI-native current workflow and client contract](docs/feat/ai-native-unified-agent/20261228/workflow.zh-CN.md) (takes precedence for workflow and role semantics)

The following foundation designs describe the original implementation and remain reference material; for phase order, identity separation and policy migration use the current contract above.

- [Complete MCP API v1](docs/feat/sdlc-loop-foundation/20261223/mcp-api-design.md)
- [SQLite data model v1](docs/feat/sdlc-loop-foundation/20261223/data-model-design.md)
- [Workflow and TDD acceptance](docs/feat/sdlc-loop-foundation/20261223/workflow-design.md)
- [中文数据字典](docs/feat/sdlc-loop-foundation/20261223/data-dictionary.zh-CN.md)
- [Design-only SQLite DDL](docs/feat/sdlc-loop-foundation/20261223/schema-design.sql)

To check the schema design against native SQLite without modifying a real database: `python3 docs/feat/sdlc-loop-foundation/20261223/verify-schema-design.py`.

## Developer commands

From the repository root, with Rust stable and Python 3.11+:

```sh
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/architecture_gate.py
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
python3 scripts/data_dictionary.py --check
```

### Read pagination and decision privacy

Keyset cursors are ten-minute signed continuations of live reads, not a frozen snapshot; state or membership can change between pages. The eligible-only view is a hint; only claim establishes authorization and a lease. A filtered page may be sparse and still have a continuation. Decision questions/answers are bounded project business content, readable only by authorized project members; never place key material, credentials, or bearer tokens in them. An answer does not grant new system permissions; claims still recheck all policy and role boundaries.

The requirement updated_since filter includes its current run and work-item updated timestamps; audit sequence is the lossless append-only incremental monitor. Eligible hints can include previously unverified Git bases for subsequent trusted-manager verification.

### Read-only GitHub Actions authority

A trusted deployment may set `CO_PARTNER_GITHUB_BINDINGS_FILE` to an absolute canonical operator-owned JSON file (not simultaneously with the local evidence fixture root). Each entry binds `repository_url`, immutable numeric `repository_id`, `workflow_id`, exact `workflow_path`, reviewed Git blob OID `workflow_blob_sha`, `source` ("github-actions:<workflow_id>"), `check_key` (the whole trusted workflow result), and `allowed_events` (push/workflow_dispatch only). An explicitly provisioned least-privilege `CO_PARTNER_GITHUB_READ_TOKEN` may be supplied by the deployment for private repositories; no token is discovered or taken from an MCP request. The manager reads only the official GitHub HTTPS API; no provider mutation. The operator must audit workflow dependencies, reusable workflows, fixed action references and test policy; a pinned top-level workflow blob alone is not proof that every transitive CI action is trustworthy. New workflow hashes require trusted operator configuration. GitHub Actions result verification is implemented and tested using provider contract fixtures; live GitHub API reachability was not available in the test environment and is an outstanding production acceptance requirement.

GitHub evidence additionally requires the server-created candidate's unique execution work ref and a newly created run after the immutable candidate registration time. Old runs, including reruns of a pre-registration run, cannot be relabeled for a later epoch or different work item. Trigger a fresh workflow on the candidate work branch after reporting it; GitHub timestamps have second precision, so allow the next second. Two complete bounded reads must agree; detected changes are persisted as conflict watermark and a new higher provider revision is required. GitHub provides no atomic multi-query snapshot: this is a bounded observation window, not a distributed lock; a future remote change can still occur after observation. The read-only delivery proof adapter currently has fixture tests for exact fast-forward/two-parent unchanged-tree merge and published release/tag/asset digest; domain delivery wiring and live provider acceptance remain outstanding.

### Verified external delivery (read-only authorities)
Set `CO_PARTNER_LOCAL_VERIFIED_MERGE=1` with the dedicated trusted checkout for an actual local Git target ref authority, or `CO_PARTNER_GITHUB_DELIVERY_BINDINGS_FILE` for a read-only GitHub target/release authority, independently of the selected evidence manager. Delivery prepare only records an explicit OWNER intent and exact expected target/candidate; the external authorized actor performs the actual merge/release outside this application. First version accepts exact fast-forward or a two-parent merge with exact ordered parents and unchanged candidate tree; no squash/rebase inference. Preserve the assigned source ref in the trusted checkout until confirmation, and update trusted target refs separately. Release requires an already independently verified, approved SHA256 artifact set, publication after authorization, exact lightweight candidate tag, and consistent release/asset/ref reads; a deployment without trusted build digest evidence cannot accept VERIFIED_RELEASE. Asset identity is content-addressed by approved digest, with provider ID/name/size checked for observation stability. No release is created by this service.

A trusted actual external effect is committed separately before rechecking current CI and reviews. A changed gate or revoked owner leaves delivery UNKNOWN, not DONE; explicit fresh review, evidence and OWNER reauthorization can accept the same recorded exact effect, never issue it again. Unverifiable external failures or missing observations remain unresolved, not silently marked FAILED. There is no provider-wide transaction across read-only REST calls; authority observations are bounded and re-read, not a distributed lock.

For VERIFIED_RELEASE, configure an explicit ARTIFACT required check in both frozen and current policies. A trusted local build authority may produce an operator-owned record bound to exact repository/project/item/epoch/SHA and an artifact_file basename ending in .artifact in the private evidence directory; PASS requires actual bytes and SHA256 (per file maximum 64MiB, aggregate 128MiB per read). Optional historical checks cannot authorize a release. The GitHub CI-only manager does not provide this artifact provenance. No-effect reconciliation is available only for the trusted local merge authority with unchanged complete private reflog fingerprint and exact target; the operator must exclusively control the local target and stop external action attempts before declaring FAILED. A move and revert is not no-effect; remote GitHub/no proof remains unresolved.

Global shared resource authority: set CO_PARTNER_TRUSTED_RESOURCES_FILE to a canonical operator-owned JSON object with generation (positive integer; begins at 1) and resources (array of objects, each with key for stable global:<physical-id> and projects for allowlisted exact registered project UUIDs). No alias resolution or owner-defined mapping grants rights; omission rejects claims, heartbeat/report/review recheck the same registry. Use only one stable key per physical resource, one shared SQLite service/database, and increment the generation exactly once for each configuration change, and start current-config instances. The SQLite generation and canonical registry digest are persisted by CAS; any old/missing/conflicting configuration is rejected at startup or business transaction, including old replay/heartbeat. Empty resources at a new generation explicitly revoke all global access. A physical resource used outside the service must respect its independent fenced execution/locking protocol; the SQLite lock does not control third-party processes.

Before upgrading to migration 0007, stop all pre-0007 binaries and operator CLI processes; those earlier binaries do not understand resource registry generations. Thereafter generation CAS fences stale instances at every business transaction, including trusted principal provisioning.

[中文部署与正式验收操作手册](docs/feat/sdlc-loop-foundation/20261223/deployment-runbook.zh-CN.md) describes the remaining actual environment, credentials/authorization, external-provider and deployment verification; it is not a claim that those operations were performed.

See also [受信部署占位配置样例（无真实凭据）](docs/feat/sdlc-loop-foundation/20261223/deployment-config.example.zh-CN.md); actual target deployment requires authorization and environment-specific validation.
