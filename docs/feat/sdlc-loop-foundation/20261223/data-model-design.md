# Co-Partner — 数据结构与存储设计 v1

> **历史基础设计（2026-12-23）**：原强制独立、先验证后审查契约仅适用于旧冻结流程。新建/更新项目策略及当前客户端以 [AI-native 现行流程与角色契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md) 为准；其余未被替代的安全、存储及证据约束保留。

## 1. 首期 SQLite，保持 PostgreSQL 演进路径

用户明确：先使用 SQLite，后续接入 PostgreSQL。SQLx 首版仅启用 SQLite；单主机部署、独立本地数据库文件（Docker 持久卷可用，但必须是同主机本地文件系统，不允许多个节点共享网络文件系统）。客户端全部经 MCP 访问，不直接打开数据库文件。启动时检查 SQLite 原生版本（设计最低 3.37 支持 STRICT；实际依赖锁定的版本须通过 JSON、partial index、foreign key、WAL 等功能自检），每连接 foreign_keys=ON 和 busy_timeout=5000ms，文件 journal_mode=WAL，synchronous=FULL 默认优先已确认事务耐久性；不可降级为 :memory: 或关闭外键来提高性能。运行目录与备份独立，权限最小化，文件/备份不入 Git。

SQLite 允许多个读者与一个写事务；所有业务写操作开启 BEGIN IMMEDIATE 获取写权限，再检查幂等/权限/状态、读写及提交；不使用 PostgreSQL 的 FOR UPDATE / SKIP LOCKED。短事务、读连接与有界写请求并发；busy 以稳定 DB_BUSY 返回，有界退避重试同 K，禁止在未确认事务是否提交时换 K 重试。所有外部网络/Agent/CI 都在事务外执行；事务中的时钟采样、哈希和校验有界。不要持写事务进行 LLM 推理。

使用统一 UTC epoch milliseconds（INTEGER），canonical UUID TEXT、bool INTEGER 0/1、revision/version/fence INTEGER、状态 TEXT CHECK、可移植 JSON TEXT+json_valid()；API 中时间转 RFC3339 UTC、64-bit 计数转十进制字符串。所有移植需要的类型转换集中在 repository 的编码/解码，不在 domain 或 service 中加入 SQLite/PG if/else。

未来 PostgreSQL 适配：独立 infrastructure crate/feature 和 migrations/postgres，按同样 repository port 实现短 transaction、行锁、条件更新、partial unique indexes，队列锁（仅用于 claim）可用 SKIP LOCKED；不改变 DTO/method/state。SQLite SQL 不假装可直接在 PG 运行。正式迁移时先暂停新 claim、等待/撤销并核实 lease 和外部操作、静态一致性导出，按项目/外键顺序在目标库导入 UUID/JSON/timestamp；保留所有 ID、版本、fence、audit seq、幂等回执，核对行数、业务校验和/外键/唯一约束及代表性端到端请求，再切换单一写入事实源；不做双写或兼容分支。PG 版本届时按部署约束锁定，并用原生目标版本回归测试。

## 2. 物理关系

```text
principal --< project_member >-- project --< project_policy(version)
                                   |
                                   +--< requirement --< requirement_version(version)
                                                           |
                                                           +--< requirement_run(run_no,policy_version,base_sha)
                                                                 |
                                                                 +--< work_item ---< dependency >--- work_item
                                                                        |
                                                                        +--< execution --< resource_reservation
                                                                        +--< candidate(epoch,sha)
                                                                        |     +--< evidence
                                                                        |     +--< review --< finding
                                                                        +--< decision
                                                                        +--< delivery --< external_operation
project / actor / business aggregate --< audit_event
actor + project scope + tool + key -- idempotency_receipt
```

完整逐列中文数据字典见 [数据字典](data-dictionary.zh-CN.md)，由实际 DDL 自动生成并在 CI 核对。每个 project 绑定单一 repository_url、target_ref（注册后不可变；多个仓库通过多个 Project 管理）；跨仓依赖/组织级身份与跨主机数据库不在首版。全局 principal 由可信身份提供者/部署预配，executor profile 只能由管理员登记，不能从请求字段自认身份。Project 的业务策略为版本化 snapshot，不将当前项目策略覆盖历史 run。各表以 project_id 建立复合外键，防止跨租户的记录关联，即使 globally unique ID 已存在。

## 3. 数据字典（24 表）

物理列、主外键、CHECK、索引以 [schema-design.sql](schema-design.sql) 为准。该文件是可执行设计稿，**不是应用 migration**；禁止在真实业务库执行。

| 表 | 定位与关键数据 |
|---|---|
| principals | 用户/执行主体真实身份：issuer+subject 唯一，kind, enabled；不保存 token 或密码 |
| executor_profiles | 受信登记的 engine/model_label/capabilities、启用和 revision；model_label 只是描述 |
| projects | slug、仓库 URL、目标 ref、当前 policy_version、enabled、revision、时间；一项目一仓库 |
| project_members | (project,principal,role) 成员关系，撤权时间；不能撤掉最后 OWNER（domain） |
| project_policies | (project,version) 不可变 policy JSON + SHA-256、创建者、时间 |
| requirements | 稳定需求 ID、可选 external_ref、head_version、revision、时间；不重复存储派生 lifecycle |
| requirement_versions | (project,requirement,version) 不可变 title、正文、验收条目、有界引用、priority、内容摘要、作者 |
| requirement_runs | UUID、requirement/version、run_no、frozen policy_version、base_sha、delivery_item_id、state、revision、rerun_from |
| run_base_proofs | 每轮实际可信 Git 核验的基准与当时目标 SHA、核验时间；领取必须重新确认，不将历史证明当实时授权。 |
| work_items | DAG 节点：run、plan_key、role、指令/criterion_ids、路径范围、能力、资源键、priority；phase/state、candidate_epoch/sha、fence_seq、revision、available_at、阻塞/暂停原因 |
| work_item_dependencies | 同 run 内有向边 (item,depends_on)，主键去重、反向索引；无环与 anchor 可达性由 plan domain 验证 |
| executions | 一次阶段尝试：item、phase、attempt_no、fence、认证 principal、能力标签快照、lease start/expiry/hard deadline、heartbeat seq、候选快照、工作分支、结果、对账状态 |
| candidates | (item,epoch) 不可变 SHA、开发 execution、贡献者、时间；同 item 当前 epoch/SHA 指针 |
| resource_reservations | 外部排他资源占用，execution、resource_key、释放时间/原因；全局规范 resource_key 未释放时唯一（项目私有资源有项目命名空间） |
| evidence | 候选 epoch/SHA + item + 可选 execution、kind、check_key、来源、URI/摘要、conclusion、verification、可信验证者、来源核验引用、提供方稳定检查标识 provider_subject 与可信顺序 provider_revision |
| evidence_provider_heads | 独立可信最新检查水位，未入库的权威失败也持久化；防删除/回滚权威旧记录导致失真。 |
| reviews | 绑定 candidate target SHA、独立 reviewer、执行、结论、摘要及 criterion_results；execution 唯一 |
| findings | 稳定 fingerprint、原始 review、级别、位置、复现、未解决/已解决、复审记录及修复 SHA |
| review_finding_links | 每次审查报告/解决的缺陷关系，保留重复发现历史但避免重复有效阻断项 |
| review_evidence | 审查采用的证据清单，关联同一 item；epoch/SHA 由 domain 验证 |
| decisions | 由具体 execution 请求的人工决策，问题/选项/自由文本规则、回答、审批人、状态与 revision；同 item 一个 OPEN |
| deliveries | anchor 精确候选 SHA、mode、target ref、expected target SHA、授权者、状态、远端引用、观察结果、revision |
| delivery_evidence | 交付所依赖的凭证，与交付同 item；必须由 domain 检查候选/来源 |
| external_operations | 未来真实 manager 的持久外部调用意图、operation_key、input_digest、provider_ref、状态/对账；关联 execution 或 delivery 二选一 |
| idempotency_receipts | actor + scope + tool + key 主键、规范化参数摘要、原始业务响应、保留期限；与突变同事务记录 |
| audit_events | 全局递增 seq、project、聚合类型/ID、事件类型、真实 actor、request_id、时间、脱敏 payload；非 event sourcing |

不为每个 API 单独建表。JSON 仅承载有界、通常整组读取的不可变数据（正文引用、验收条目、策略、metadata、计划节点属性）。可独立查询、关联、争抢、归档的实体必须关系化；状态、租约、fence、SHA、候选、项目权限、审核事实不得藏在 JSON 内。若以后需按验收标准跨项目全文检索，可基于实测引入索引/FTS，而不是改变业务真相来源。

### Policy JSON 规范（建议默认值，用户确认前不得实施新拦截规则）

```json
{
  "allowed_engines":["codex","claude-code","opencode"],
  "allowed_capabilities":["develop","validate","review"],
  "allowed_paths":["**"],
  "max_parallel_executions":3,
  "max_attempts_per_phase":3,
  "max_failed_attempts_per_item":10,
  "lease":{"default_seconds":300,"min_seconds":60,"max_seconds":900,"hard_deadline_seconds":3600},
  "retry":{"base_seconds":10,"max_seconds":300,"max_reconciliation_seconds":1800},
  "validation":{"required":[{"check_key":"test","kind":"TEST","allowed_sources":["trusted-validator"]},{"check_key":"ci","kind":"CI","allowed_sources":["trusted-ci-manager"]}]},
  "review":{"min_distinct_approvals":1,"blocking_severities":["BLOCKER","HIGH"],"independent":true},
  "delivery":{"allowed_modes":["MANUAL_ACCEPT"],"require_owner_authorization":true},
  "resource_policy":{"require_isolated_worktree":true,"exclusive_keys":[]}
}
```

策略解析拒绝未知字段、负值、无上界、空的必要验收策略或允许自审/关闭身份验证的配置；安全规则（项目授权、fence、独立审查、证据绑定）为系统不变量，不允许项目配置放宽。初始 policy 值是设计建议，不是已启用或已实测。冻结业务 gate 与实时安全授权共同满足。内容、policy、幂等摘要使用固定版本 canonical JSON 规范（对象键递归排序、UTF-8、保持数组顺序、明确 null/缺省），排除 key、传输 request_id 及 volatile server_time；所有相关字段纳入摘要，拒绝非规范数字输入。实现以公共契约测试锁定具体序列化，不让客户端传入计算结果作为真相。

## 4. 数据库与领域共同保证的不变量

| 不变量 | DB 防线 | Domain/Service 防线 |
|---|---|---|
| 当前需求版本存在、运行引用冻结版本 | 复合 FK（循环引用用 deferred FK 同事务创建） | 不可变 version，活动 run 禁止改 head |
| 同需求一个非终态 run | uq_active_requirement_run partial unique | 激活 CAS、rerun_from 检查 |
| 同 run 唯一 anchor | uq_single_anchor | 必须有且全图可达，delivery_item_id 指向 anchor |
| 不同项目/运行不可串联 | project_id/run_id 复合 FK | 所有读取、子资源归属和写操作检查认证项目范围 |
| 同 item 单一 live execution | uq_live_attempt partial unique；unique phase attempt/fence | 原子 claim、严格 fence、有界 lease |
| 一个排他资源只占用一次 | uq_active_resource | 旧执行需对账，不凭 expiry 释放资源 |
| 证据指向真实候选 | candidates 复合 FK；current candidate deferred FK | SHA 真实来源核验、同 epoch 与 check_key |
| Review 不可重复关闭 execution | unique execution | reviewer identity 独立、阻断 finding 复审 |
| 单项一个未解决 fingerprint | uq_open_finding | 重复发现关联 review，独立复审解决 |
| 同 item 一个 OPEN Decision | uq_open_decision | only valid option / free-text、解决后重新排队 |
| 同 run 一个有效/已接受交付意图 | uq_open_delivery / uq_accepted_delivery | anchor gate、授权、目标 ref、未知副作用对账 |
| 命令只成功一次 | receipt composite PK | 规范化请求 hash、身份再授权、同事务响应 |
| 状态变更与审计一致 | 单数据库事务 | 不将日志外部回调作为提交的一部分 |

DB 不是状态机；CHECK 防御非法枚举、空值、版本范围和明显不一致，DAG、角色分离、候选验收、所有合法转换由 domain 判定并用数据库原子写入守护。Repository 不实现是否满足验收等业务决策。审计 append-only，历史版本/candidate/review 不更新；证据 verification、finding resolution 等明确允许更新的字段通过受控命令，审计保留前后变化。默认应用无硬删除入口。

## 5. 幂等、审计与恢复

- 在已验证当前 caller 权限后查 receipt；相同 actor/scope/tool/key + 相同 request_sha256 重放原响应，保留原 request_id 与原租约到期时间；不能重放已撤权数据。相同 key 不同请求 hash 拒绝。仅已提交业务成功（包括 claim 的 no work）存回执；事务回滚、DB_BUSY、权限失败不持久化成功假象。外部 effect 的原意图及回执不得仅按短 TTL 删除。
- 幂等保留：create/activate/report/approve/delivery 等持久命令的 key 随聚合生命周期保留；无工作的轮询回执默认 24 小时，heartbeat 可以按执行关闭后的审计保留期压缩，不在 lease 活跃期间清理。超期轮询 key 只允许无副作用的重新检测，正式执行领取 key 在 run 保留内不得被重新使用。对外只提供逻辑幂等保证，网络上的外部操作通过 durable intent + 对账，不声称全系统 exactly-once。
- audit_events 持久单调 seq（允许间隙），记录变更类型、目标 ID、认证主体、request_id、发生时间、脱敏必要字段；项目 owner 不可改写事件。推荐事件：PROJECT_REGISTERED、POLICY_PUBLISHED、REQUIREMENT_VERSION_CREATED、RUN_ACTIVATED、ITEM_CLAIMED、LEASE_RENEWED、LEASE_EXPIRED、CANDIDATE_CREATED、VALIDATION_RECORDED、REVIEW_SUBMITTED、FINDING_RESOLVED、DECISION_REQUESTED/RESOLVED、DELIVERY_AUTHORIZED/CONFIRMED、EXECUTION_RECONCILED、RUN_CANCELLED/COMPLETED。
- 启动恢复不依赖 RAM：检查 schema/version/config，扫描 expired execution、PENDING reconciliation、UNKNOWN external_operations、未结束 delivery、待重试 item；重启模拟必须保留已提交 evidence/decision/receipt。不吞异常、不将未确认执行标成成功。
- WAL 定期 checkpoint 监测，不复制正在写入的裸 db 文件；使用 SQLite online backup API/等效一致性备份，恢复至隔离目录校验 integrity_check、foreign_key_check、关键统计和摘要后才切换。备份、数据库及 WAL 文件按敏感资产治理；演练必须恢复所有 fence/receipt/audit seq。验收日志仅展示脱敏计数/ID，不暴露私有需求。

## 6. 原生 SQLite 验证与 PostgreSQL 延后

本次仅验证可执行 schema 设计：原生 SQLite、临时文件、WAL、foreign_key_check 和 integrity_check。此设计尚不是应用数据库 migration，不代表 SQLx 的生产持久化、并发领取或故障恢复已实现。实施时先测试缺失状态行为 (Red)，再实现真实 repository (Green)，逐阶段加上 32 并发 claim、断线重放、进程崩溃、旧 fence、跨项目 FK、真实 MCP 访问。不要为了 SQLite/PG 通用而牺牲正确性；使用各自适配器的原生技术能力，复用领域契约和行为测试。

参考：
- SQLite transaction：https://sqlite.org/lang_transaction.html
- SQLite WAL：https://sqlite.org/wal.html
- SQLite foreign keys：https://sqlite.org/foreignkeys.html
- SQLite STRICT：https://sqlite.org/stricttables.html
- PostgreSQL 后续队列锁（非首版）：https://www.postgresql.org/docs/current/sql-select.html
