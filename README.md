# Co-Partner

AI Native SDLC control plane: durable executable requirements, task dispatch and evidence-based development / validation / independent review loops, independent of a particular AI harness.

> Local v1 candidate: native SQLite + 41 MCP tools, real stdio, authenticated loopback Streamable HTTP, independent native-agent development/review handoff, durable execution and verified local Git delivery tested. Read-only GitHub CI/merge/release adapters are implemented and contract-tested, not verified against a live external account. External mutations are not automated by this service. Actual production GitHub, IdP/TLS, external physical fencing and authorization chain remain required; not ready to publish.

## Version 0.1.4 — 2026-12-26 · Dot 私有结果路径修复候选

macOS 客户端核验系统 `/var` 别名，逐级打开私有结果目录。在文件描述符上核验有效权限（含扩展 ACL），结果完整同步后原子发布，不覆盖已有文件。HTTPS 响应按请求限制，在系统交付响应头及正文片段时检查。本变更不改变 OAuth、项目授权和人工批准流程，不代表部署。

## Dot 手动 MCP 客户端候选 · 2026-12-26

支持发现全部 41 个工具，16 项只读、25 项写入须本人授权后独立执行。无定时领取或执行，不改变服务器角色，不代表已部署。参见[安装、聊天审批边界和验证](docs/feat/dot-mcp-invocations/20261226/manual-mcp.zh-CN.md)。

## CP-01/02/03 统一候选 · 2026-12-25

保留现有 Dot 入口与 41 个 MCP 工具，同时内置同进程标准 OAuth 授权服务器（无需外部服务）、逐需求冻结基准和独立 Git worktree、按阶段授权的人工审核界面。静态工作台通过 WS 查进度、HTTP 执行显式操作。本候选不启用自动执行；外部客户端和 104 需要独立验收。

- [配置、上线前置条件与回退](ops/oauth/OPERATIONS.zh-CN.md)
- [联合验证证据和未覆盖项](ops/oauth/QUALIFICATION.zh-CN.md)

## Version 0.1.3 — 2026-12-24 · 任务观察台整改候选

- 登录与重连使用每次独立的随机 nonce 和短期单次 proof；不再使用共享 Cookie 识别观察会话。注销取消尚未完成的换票，拒绝错绑/重放。
- 当前需求状态按 head_version 的 Run 计算，保留历史执行记录。正文通过版本绑定的 WebSocket 按页读取，支持完整 256KiB UTF-8 内容；切换、撤权和断线时隐藏不再确认的正文。
- 详情按JSON UTF-8序列化预算及稳定行顺序分页，确保合法的100条大验收项完整可读，避免超长WS消息触发的反复断线。
- 所有观察Topic的逻辑页面与delta使用统一真实UTF-8字节预算及原子分片重组；保留原消息上限与稳定分页，长Git引用及完整活跃代理按需读取；全局/单连接缓存与并发输出限额。\n- 登出、会话失效与换身份清空身份相关筛选、关键词、详情与路径；目录跨页选中不缓存私密名称，单独授权查询确认当前项目/代理可见及启用，撤权清空选中。\n- 此候选仅为开发及独立验证输入；未完成私有实例、独立审查及正式交付。

## 任务观察台候选 · 2026-12-24

Svelte 5 + TypeScript 的独立只读工作台：需求列表/看板、项目、代理、验收与事件详情。业务查询和增量走 WebSocket；身份会话、静态文件及现有操作走 HTTP。原 MCP 41 工具不变，不开启自动执行。

独立前端构建目录：`frontend-svelte/`。唯一正式构建命令：`npm ci && npm run build`（Node 24）；生成 `build/`。唯一集成运行入口仍是仓库根构建的 Rust 二进制，不需要启动 Node 或前端开发服务器：

```sh
cargo build --locked --release -p co-partner-bootstrap
# 在原有可信 HTTPS 反代、OAuth issuer/JWKS、loopback 等 serve-http 配置下：
CO_PARTNER_WORKBENCH_ASSETS="$PWD/frontend-svelte/build" target/release/co-partner serve-http /absolute/private/control.db
```

不设 `CO_PARTNER_WORKBENCH_ASSETS` 时保持原服务行为。工作台访问同源 `/`，登录使用已有身份签发的访问令牌，不把令牌放入链接。部署前核对[接口与验收说明](docs/co-partner/1a23345f-766d-47f7-ad7f-86388609f32f/5c64bcbb-e404-4f61-bf16-e466bcb5a7a0/02e10f4b-30ce-4c37-b367-8bc1f2dd3e2f/20261224/workbench.md)，云端/CI、独立实例与正式发布分别验收。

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

Rust workspace, shared data-only contracts, independent layer crates. All application calls must follow the adjacent-layer direction; no sibling business calls or skipped layers. See [AGENTS.md](AGENTS.md) and the [implementation instruction](docs/feat/sdlc-loop-foundation/20261223/implementation-instructions.md).

## Detailed design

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
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/data_dictionary.py --check
```

## Local development MCP stdio

Use an absolute database path in a dedicated Linux OS-account directory (owner-only 0700). New database files are 0600; unsafe existing permissions or links are rejected. Parent directories must be canonical, root/current-account owned, and not writable by another account except trusted sticky ancestors; linked aliases are rejected. Other platforms require a future equivalent ACL implementation. Audit reasons use known operational categories and summaries, otherwise redacted, together with the normalized reason digest; never provide credentials in reason text. Do not expose the following trusted local entry to a remote or untrusted caller. The local operator/administrator flags and principal identity are supplied only by a trusted OS process launcher, not by MCP arguments; they are not network authentication or multi-user isolation. Remote HTTP authentication has a separate verified loopback implementation below; actual production IdP/TLS remains unverified.

```sh
cargo build --locked -p co-partner-bootstrap
# Create /absolute/private as a dedicated owner-only directory (0700) first.
# Local operator provisions an enabled principal; choose your own UUID.
CO_PARTNER_LOCAL_OPERATOR=1 target/debug/co-partner provision-human /absolute/private/co-partner.sqlite 12345678-1234-4234-8234-123456789abc local operator Operator
CO_PARTNER_LOCAL_STDIO=1 CO_PARTNER_PRINCIPAL_ID=12345678-1234-4234-8234-123456789abc CO_PARTNER_LOCAL_ADMIN=1 target/debug/co-partner serve-stdio /absolute/private/co-partner.sqlite
python3 scripts/mcp_stdio_smoke.py target/debug/co-partner
```

To enable actual local Git base verification, the trusted deployment may also set `CO_PARTNER_TRUSTED_GIT_URL` to the exact registered repository URL and `CO_PARTNER_TRUSTED_GIT_CHECKOUT` to an explicit canonical dedicated 0700 trusted local checkout (Linux, no external executor write access, no shared alternate object directory). No tool may configure this mapping. The local Git executable must be installed at /usr/bin/git; no network, fetch or push is performed.

Normal stdio runtime requires only the Rust executable; Python is used for independent protocol smoke testing and engineering gates. All 41 v1 tools are implemented and exercised through native MCP; individual external provider operations still depend on trusted deployment configuration and actual production acceptance. See the checked-in [actual tools/list schema snapshot](docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json).

### Read pagination and decision privacy

Keyset cursors are ten-minute signed continuations of live reads, not a frozen snapshot; state or membership can change between pages. The eligible-only view is a hint; only claim establishes authorization and a lease. A filtered page may be sparse and still have a continuation. Decision questions/answers are bounded project business content, readable only by authorized project members; never place key material, credentials, or bearer tokens in them. An answer does not grant new system permissions; claims still recheck all policy and role boundaries.

The requirement updated_since filter includes its current run and work-item updated timestamps; audit sequence is the lossless append-only incremental monitor. Eligible hints can include previously unverified Git bases for subsequent trusted-manager verification.

### Authenticated Streamable HTTP (local resource server)

For the existing legacy RSA/JWKS compatibility lane, set `CO_PARTNER_HTTP_ENABLED=1`, `CO_PARTNER_HTTP_BIND=127.0.0.1:8080`, `CO_PARTNER_OAUTH_ISSUER=https://your-idp.example`, `CO_PARTNER_OAUTH_RESOURCE=https://your-mcp.example/mcp`, and `CO_PARTNER_OAUTH_JWKS_FILE=/canonical/operator-owned/public-jwks.json`. The public key file contains configured RSA signing keys (RS256, 2048–8192 bits); no token-supplied key/URL is used. Rotate the pinned JWKS through trusted deployment configuration and restart. Provision each principal's exact issuer and subject through trusted CLI before access. The access token must be an RFC9068-style `at+jwt` with exact resource audience, valid exp/iat and optional nbf, and `co-partner:mcp` scope; maximum token lifetime one hour. Admin requires both `co-partner:admin` from the configured issuer and subject explicitly listed in `CO_PARTNER_OAUTH_ADMIN_SUBJECTS`, plus a provisioned HUMAN principal.

Run `co-partner serve-http /absolute/private/co-partner.db` behind a deployment-owned HTTPS reverse proxy. The process refuses non-loopback bind; do not expose plaintext or trust arbitrary forwarded headers. Public OAuth resource metadata is at `/.well-known/oauth-protected-resource/mcp`, native MCP at `/mcp`; credentials stay in Authorization header, are verified on every request and stripped before tool dispatch. Stateless legacy-compatible responses avoid session identity substitution. Browser Origin is restricted to the configured resource origin; Host, body (1MiB), token, concurrency (32 global/8 per subject) and request deadline (60s) are bounded. Agent clients must retain idempotency keys on timeouts. Native installations use the first-party SQLite authorization server and pre-registered clients as described in the linked operations guide. The legacy resource-server lane is intentionally separate. Neither fixture is production acceptance.

The reverse proxy must enforce TLS, strict Host, connection/header/idle timeouts, header size and unauthenticated request-rate limits. The application bounds post-auth request processing to the shorter of 60 seconds and access-token expiry. Static pinned JWKS rotation requires trusted operator deployment/restart; test real IdP issuance/rotation and TLS before public access.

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
