# Co-Partner — 生命周期、调度和验收设计 v1

> **历史基础设计（2026-12-23）**：原强制独立、先验证后审查契约仅适用于旧冻结流程。新建/更新项目策略及当前客户端以 [AI-native 现行流程与角色契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md) 为准；其余未被替代的安全、存储及证据约束保留。

## 1. 核心原则

需求版本、运行轮次、任务计划、执行尝试、候选代码与证据是不同的对象。MCP 客户端不能直接写任意状态。事件是审计记录，当前状态用结构化表管理，不实施 event sourcing。所有成功变更、执行记录、事件、幂等回执必须同事务提交。工作流由服务器领域规则决定，不信任客户端声称的状态、权限和模型。

## 2. 需求、版本、运行和计划

```text
Requirement (stable identity / head version)
  └─ RequirementVersion 1..N (immutable content)
       └─ Run 1..N (frozen version + policy + base SHA)
            └─ WorkItem DAG (immutable topology)
                 ├─ Execution attempts (per phase)
                 ├─ Candidate epochs (SHA + developer)
                 ├─ Evidence / Review / Finding / Decision
                 └─ Delivery (only for the unique anchor)
```

- DRAFT 是当前 head_version 未启动运行的投影视图；激活成功后，若最新 Run 为 ACTIVE 且尚无 execution，则需求对外投影 READY（已冻结、待领取）；首次领取后投影 ACTIVE。PAUSED/CANCELLING/CANCELLED/DONE 按最新 Run 投影。对旧版本的查询不混入新版本结果。只有一个非终态 Run/Requirement；更新只在无非终态 Run 时创建新 Version；运行失败不修改正文。重新运行已终止的版本必须显式 rerun_from 指向最新终态 run。
- Run.state = ACTIVE, PAUSED, CANCELLING, CANCELLED, DONE。ACTIVE 可以包含 QUEUED/RUNNING/RETRY_WAIT/BLOCKED/NEEDS_INPUT 等任务；需求查询派生 may_need_input/blocked 等摘要，而非额外冗余状态。Run DONE 仅当唯一 anchor 完成合法 Delivery 且所有非 anchor 已 DONE；取消或暂停不计完成。
- 每个计划节点有唯一 key、title、instructions、criterion_ids、depends_on、required_capabilities、allowed_paths、resource_keys；一个 delivery_key 指定唯一 ANCHOR。所有节点都必须是 anchor 或其直接/间接祖先；无循环、未知、自依赖、重复边；必需验收条目必须全部有任务负责。服务端验证 DAG（拓扑排序）和路径/能力策略，节点数量有限。base_sha 必须完整 OID；真实 Git manager 若可用则在事务外核验其存在与 repo/ref 归属，再以 CAS 固定观察结果；暂未接入时标明尚未核验，执行者在实际启动前必须核验该 SHA，失败回报 BLOCKED，不能推断或替换基准。缺省为一个 anchor，直接承担整个需求的 DEVELOP/VALIDATE/REVIEW/DELIVER。
- 拆分任务的 DONE 是经过验证与审查的成果交接，不意味着已经合并/发布。ANCHOR 必须在隔离分支整合所有 dependency_outputs，并对整合后的精确 SHA 完整执行验证+独立审查，即使每个子任务曾通过。
- 计划冻结，运行内不偷偷增删节点。发现影响需求范围、拓扑或验收标准的问题，提出决策；明确取消旧 run，保留历史，再创建新版本/运行。

## 3. WorkItem 双轴状态机

避免把 REVIEWING、FIX_REQUIRED、PAUSED 等阶段/阻塞混成一个巨大枚举。phase = DEVELOP / VALIDATE / REVIEW / DELIVER；state = QUEUED / RUNNING / RETRY_WAIT / PAUSED / BLOCKED / NEEDS_INPUT / APPROVED / CANCELLED / DONE。APPROVED 仅 anchor，phase=DELIVER，表示可申请交付；其他节点最后仍保留 REVIEW phase + DONE。FIX_REQUIRED 是状态转换原因与待处理 Finding，不额外存储重复状态。对外可派生显示 DEVELOPING/VALIDATING/REVIEWING。

| 当前 phase/state | 命令 / 条件 | 新 phase/state |
|---|---|---|
| DEVELOP/QUEUED 或已到期 RETRY_WAIT | claim；依赖 DONE、策略允许、能力匹配、没有资源冲突 | DEVELOP/RUNNING，新 attempt/fence |
| DEVELOP/RUNNING | report SUCCESS + 完整候选 OID | VALIDATE/QUEUED，candidate_epoch + 1；记录 contributor；旧 epoch 不再满足门禁 |
| VALIDATE/QUEUED | 合法 validator claim | VALIDATE/RUNNING |
| VALIDATE/RUNNING | report SUCCESS 且当前 epoch/SHA 必需验证证据齐备 | REVIEW/QUEUED |
| VALIDATE/RUNNING | CODE_DEFECT | DEVELOP/QUEUED，原因 FIX_REQUIRED |
| REVIEW/QUEUED | 独立 reviewer claim | REVIEW/RUNNING |
| REVIEW/RUNNING | review_submit REQUEST_CHANGES | DEVELOP/QUEUED，产生未解决 Finding；旧审批作废 |
| REVIEW/RUNNING | APPROVE，但需要更多独立身份 | REVIEW/QUEUED，已审批记录保留，只允许未审核的独立主体领取 |
| REVIEW/RUNNING | APPROVE，全部审查门禁满足，非 anchor | REVIEW/DONE，成果 SHA 不可变 |
| REVIEW/RUNNING | APPROVE，全部门禁满足，anchor | DELIVER/APPROVED |
| DELIVER/APPROVED | owner delivery_prepare（冻结策略与当前安全策略均通过） | DELIVER/APPROVED，持久化授权意图 |
| DELIVER/APPROVED | delivery_confirm 验证指定交付结果且全任务完成 | DELIVER/DONE，Run DONE |
| 任意 RUNNING | transient failure/ABORTED，且确认外部安全状态 | 原 phase/RETRY_WAIT；计算 available_at |
| 任意 RUNNING | FATAL 或副作用不确定 | 原 phase/BLOCKED；明确 reason, reconcile |
| 任意 RUNNING | NEEDS_INPUT，确认外部安全状态 | 原 phase/NEEDS_INPUT；原子创建 Decision |
| NEEDS_INPUT | decision_resolve，条件满足 | 原 phase/QUEUED |
| QUEUED/RETRY_WAIT/BLOCKED | pause（无 live lease） | 原 phase/PAUSED，保存 paused_from 和原因 |
| PAUSED 或可解除 BLOCKED/RETRY_WAIT | resume 且所有前置条件满足 | 恢复原合法状态（已到期 RETRY_WAIT 可 QUEUED）；禁止绕过开放 Decision/对账/依赖 |
| 任意非终态 | cancel | CANCELLED；撤销 lease；外部副作用可能留待对账；依赖者不可运行 |
| RUNNING lease过期或身份被撤销 | 原子标记 EXPIRED/REVOKED，fence 失效 | BLOCKED(RECONCILIATION_REQUIRED)；已证明无副作用才进入 RETRY_WAIT |

成功、失败或审查结论仅由列出的命令产生；任意未列转移返回 INVALID_TRANSITION。终态 DONE/CANCELLED 不重开。过期、取消或撤权之后旧 execution 的 report/heartbeat/evidence_add 均拒绝。scope 隔离也不能保证外部工具停止；资源只有在对账后安全释放。已结束执行不可复活。

### Run 控制

- Run PAUSED 阻止新 claim、activate、delivery_prepare/confirm(ACCEPTED)，允许此前有效 lease 心跳、结束、证据、审查回报；结算结果不会使暂停中的 Run 自动开始交付。resume 只改变 run，不取消任务阻塞。
- requirement_cancel 原子进入 CANCELLING、取消未完成任务、撤销 live lease、禁止新领取/交付。若不存在待对账 execution/外部操作，直接 CANCELLED；否则对账结论明确且证据入库后归为 CANCELLED（外部已发生事实留存，不宣称消失）。已完成非 anchor 不回滚。
- 已有授权交付且远端结果 UNKNOWN 时，禁止新交付意图/新 run；先 reconcile/confirm 事实。取消不能撤回已经发生的 Git merge 或 release。
- 项目 disabled 阻止新激活、领取和交付授权；已经有效的 lease 可报告。凭据禁用、项目角色撤销、紧急安全策略撤权必须原子废止受影响执行，旧 fence 不可再写；不自动释放仍可能占用的资源。冻结的业务质量策略不可在中途降低，但当前安全授权必须实时满足。

## 4. 领取、执行与租约

默认租约 300s，合法范围 60–900s（项目策略可缩窄）；每 60s 建议续租，续租依据服务时钟而非客户端时间。执行不允许无限存活：每阶段最大时长和最大尝试次数在策略配置（初始建议各阶段最多 3 次失败、整个 item 最多 10 次有失败的尝试，外加多审查身份时的合法成功尝试；实际执行策略须确认）。claim 按 priority DESC, available_at ASC, created_at ASC, id ASC 稳定排序；retry delay 使用 bounded exponential backoff with jitter，默认 10s–5min；避免忙轮询，返回 retry_after_ms。调度者与领取者可能不同；不能在声称代表他人的情况下领取。

### Claim 原子事务（SQLite）

1. 认证后开启短事务 BEGIN IMMEDIATE；按 (actor,scope,tool,key) 查询幂等回执，重复输入直接返回原结果，不重新发配。重新检查项目/身份/角色、运行 ACTIVE、当前策略授权。
2. 从可执行任务候选中选一项（可传 work_item_id）；仅 phase DEVELOP/VALIDATE/REVIEW，QUEUED 或已到期 RETRY_WAIT、所有依赖 DONE、符合能力、阶段尝试限制、审查者独立性、项目并发限制（计算所有 active lease，expired 尚未回收也保守计入）。不可领取时返回 {claimed:false,reason,retry_after_ms}；不让无任务错误触发无限重试。
3. 同事务检查独占 resource_keys；开发工作目录绝不共享写入，验证/审查基于只读候选版本，外部高风险资源（同部署目标等）使用持久化 reservation。资源冲突返回未领取或继续选择下一候选。
4. fence_seq 原子 +1，分配 execution_id、attempt_no（该 item+phase 单调序号，不能因开发轮次重置），更新 item RUNNING + revision；写入 active execution、reservation、审计、幂等回执及 assignment。DB 唯一索引禁止同一 item 两个 active execution；resource reservation 唯一索引禁止多个未释放的同 key。
5. COMMIT 后返回。关闭连接或进程重启不会丢失已提交执行。调用者若未收到结果，用原 key 重放；回执是原领取快照，不能当作续租，必须校验当前 expiry 并通过 heartbeat 取得最新有效状态。
6. 领取后才允许运行外部工具；同一 execution work_ref 唯一（例如 co-partner/<run-id>/<item-id>/<fence>，按 Git ref 规则校验），写权限限定隔离工作分支；不持数据库事务执行 Git、Codex、CI 或网络。初次 DEVELOPMENT 从 run base_sha，修复从上一候选 + 当前缺陷/失败证据；anchor 同时取得所有 dependency output SHA。只读 VALIDATE/REVIEW 工作区不得改变 candidate 或发布。旧执行即使仍能写其旧分支，也不能覆盖新分支或交付。

### Heartbeat、report、reaper

- 最初 heartbeat_seq = 0；heartbeat 提供严格更大的 seq，服务端检查 auth、execution_id、work_item 当前 fence、active 状态以及 now < lease_expires_at；成功将 expiry 更新为 min(now+lease_duration, hard_deadline)。重复相同 key 返回原响应，旧序列或失效租约拒绝。客户端必须在失去 lease 后停止后续外部操作；网络断开不能假定仍持有。
- report 同事务验证 fence、角色、当前 candidate_epoch、SHA、状态、当前授权；终结 execution、更新 item、追加 evidence/review/event、回执。阶段转换与执行终态原子，无外部 I/O。report 如果提交成功响应丢失，原 key 返回同一结果；新 key 对已终结执行不得再次推进。
- 对账 schedule 周期（建议 15s）扫描 expired 活跃执行；每批有界；在短写事务二次检查到期。将 execution EXPIRED 和 item BLOCKED 原子持久化；生成待核验外部操作/占用，取消或通知调用者。若可信证据明确未启动或已停止且无共享副作用，释放 reservation 并按 retry 策略重排；未知不得重复启动同一外部意图。无需将失效执行标为成功。
- SQLite 独立进程不能共享跨主机的同一 DB 文件；多客户端通过同一 MCP endpoint，单主机服务。WAL 支持读写并发但写入串行，所有变更用 BEGIN IMMEDIATE，禁止长事务。数据库切换 PostgreSQL 后改为短行锁/CAS 模式，领域语义和测试不变。
- 客户端提交的 executor/model/workspace/commit 不能作为真实性证明；使用认证 actor 匹配登记绑定，外部 Git/CI manager 在必要阶段核验。凭据按任务最小权限，不由 MCP payload 传递。

## 5. Candidate、验证、审查、缺陷

candidate_epoch 是一次成功 DEVELOP 的单调版本，不等于 RequirementVersion；每次成功开发回报（即使相同 SHA）都创建不可变候选记录。WorkItem 持当前 epoch 指针。所有门禁证据都必须绑定当前 item、epoch 和完整 SHA；旧 epoch 继续可追溯但不能复用通过结论。没有可核验的 candidate，不允许验证、审查或交付通过。Git SHA 内容不可变；PR/目标分支 HEAD 改变时，交付 manager 比对准确候选和目标 ref，不接受旧审查套用到新提交。

- 验证策略：必需 checks（例如 formatting、clippy、test、architecture、CI）按项目配置的稳定 check_key 区分；每项在候选上有 PASS、可信 VERIFIED 来源，且其最新可信结论不是 FAIL。来源冲突返回门禁失败。LOG/INFO、客户端口头声明、未经验证的测试结果不能充当通过。
- 审查身份：当前 REVIEW execution owner 不能等于该 item/epoch 的任一开发贡献者；对 anchor 使用所有依赖祖先已批准候选的贡献者 + anchor 自身贡献者集合；通过同一服务器认证 principal 判定，而非模型名、session、客户端自报角色。身份不明不得审批。独立性保障基于受信认证主体、权限和实际工具执行证据；不同自报模型名、同一会话的角色扮演不算独立。部署须分离开发与审查凭证，不能通过发放同一主体的别名凭证伪造独立性。多人策略要求 distinct principal；一次 review attempt 只生成一个不可变 Review。
- reviewer 提交结构化 findings（fingerprint + location + severity + 描述 + 复现）；同一 item 相同未解决 fingerprint 不复制为多个有效阻断项；后续新发现事件保留审查历史。默认 BLOCKER/HIGH 必须关闭，其他根据冻结策略。Review 请求变更即进入修复；新候选必须由独立 reviewer 明确列 resolved_finding_ids，保存 resolution_review_id 和 resolution_sha；不能由开发者自行关闭。若批准人数暂不足，保持 REVIEW/QUEUED；禁止同一 actor 重复凑数。
- 验收 criterion IDs：每个验收条目由计划节点负责，候选通过需要可追踪证据或审查确认其相关标准。最终 anchor 审查整合后所有验收条目；不得只证明 CI 通过。

## 6. Delivery 与外部副作用

默认手动交付，三种 mode 在冻结项目策略声明：
- MANUAL_ACCEPT：owner 明确认可精确候选 SHA，记录人工认可，Run DONE 表示工程验收完成，不宣称 merge/release。
- VERIFIED_MERGE：实际合并由授权外部执行方进行；delivery_prepare 持久化 SHA、expected target base/ref、授权人、模式；delivery_confirm 由可信 Git manager/VERIFIER 核实目标历史存在候选（或核实 squash/rebase 对应可验证且已重新验证/审查的新结果；首版只支持直接精确 SHA/merge ancestry 证据，不支持 squash/rebase 推断）。如果目标变化导致候选需重整，取消旧意图，按新 run/候选验证；不得用旧批准覆盖新提交。
- VERIFIED_RELEASE：同上，需可信 release ID/产物 digest/目标 SHA 验证。首版不自动发布。

delivery_prepare 前检查 run ACTIVE、当前安全 policy、冻结验收门禁、所有任务 DONE（除 anchor APPROVED）、候选 SHA/epoch 一致；写入单个有效 Delivery authorization。prepare 不调用 Git。外部操作（未来自动 adapter）使用 external_operations 持久意图、provider idempotency key、remote reference；创建后由 worker 在事务外执行，再对账回写。禁止声称数据库事务能实现外部服务 exactly-once。

delivery_confirm 只能针对当前授权记录；ACCEPTED 需模式对应 evidence，记录 observed_sha 和确认人，原子更新 Delivery、anchor、Run、事件、幂等回执。FAILED 明确无未确认副作用时允许重新 prepare；UNKNOWN 强制保持对账阻塞，不能再发起另一外部操作直到核实。暂停/取消期间允许记录已发生事实，不能将已取消的 Run 擅自转为 DONE；需要人工明确下一步。

## 7. 四层落地

| Entry | Service（用例编排，不互调） | Domain（独立业务规则，不互调） | Infrastructure（不互调） |
|---|---|---|---|
| ProjectController | ProjectService | ProjectDomain / IdentityDomain | ProjectRepository / IdentityRepository |
| RequirementController | RequirementService | RequirementDomain / PlanDomain | RequirementRepository / RunRepository |
| WorkItemController, LeaseReaperSchedule | DispatchService | WorkItemDomain / ExecutionDomain | WorkItemRepository / ExecutionRepository |
| ExecutionController, ExternalEventListener | ExecutionService | ExecutionDomain / WorkItemDomain / EvidenceDomain / DecisionDomain | AttemptRepository / EvidenceRepository / ExecutorManager / GitManager / CiManager |
| ReviewController | ReviewService | ReviewDomain / WorkItemDomain / EvidenceDomain | ReviewRepository / FindingRepository |
| DecisionController | DecisionService | DecisionDomain / WorkItemDomain | DecisionRepository |
| DeliveryController, ReconcileSchedule | DeliveryService | DeliveryDomain / RunDomain / EvidenceDomain | DeliveryRepository / ExternalOperationRepository / GitManager |
| AuditController | AuditQueryService | AuditDomain | AuditRepository |

表中多 Domain 对应由其 service 顺序编排，不意味着任何一个 Domain 调另一个 Domain；Infrastructure 名称是能力分类，不强制一表一 crate。一组强耦合不变量由同一个 Domain aggregate 判断；例如 claim/report 的事务原子边界由 ExecutionDomain 通过一个事务型 repository port 执行原子命令，service 先协调其他 domain 获取受信任快照，然后在事务内再次 CAS/校验，避免跨库事务假象。跨聚合写入要求同一事务：使用共享的技术性 TransactionScope（无 SQLx 类型、业务层不直接访问数据库）；service 通过 Domain 暴露的事务用例边界组织同一个 scope，domain 只将 scope 传给自己的 repository。具体连接由 Infrastructure 事务 runner 管理，不能让 service 依赖 repo/manager 或绕过四层。实施时若无法证明共享 scope 的边界安全，将强耦合操作收敛为单一 domain 命令+原子 repository port，不添加同层调用和间接重导出。

## 7.1 独立审查补充的门禁不变量

- **累计贡献者**：候选的贡献主体集合由本项历次已纳入代码的候选及递归纳入的依赖候选记录生成；保守地包括历次开发者。A 开发、B 修复继承 A 内容，A 不得承担独立审查。Anchor 对其整合的全部祖先输出同样递归校验，不只比较末次 developer。不能用客户端自报作者或 Git display name 作为身份。
- **可信 Git 候选**：实际启动前核验 base SHA 的仓库与引用；开发成功后真实 Git manager 核验候选存在，属于该项目仓库及分配的 work_ref，包含冻结基准和纳入的前置输出；实际 diff 必须在允许路径内。若 manager 暂未接入，只能处于待核验/阻塞，不能认定已满足验证与交付门禁。
- **证据先后**：同一可信提供方的同一检查对象用其稳定 subject + 经核验的有序 revision 比较；客户端提交时间及 id 不代表提供方新旧。更新的可信 FAIL/UNKNOWN 立即阻止该门禁，迟到旧 PASS 不能覆盖。若无法获得可信排序或存在同版本矛盾，必须对账后才可通过；不同提供方检查不得互相覆盖。
- **交付重新核验**：delivery_prepare 仅记录授权意图。真正外部操作前与 delivery_confirm 时再次核验当前 epoch/SHA、最新可信 CI/Evidence、审查、未解决缺陷、目标引用的预期 SHA、项目启用与当前授权；任一不成立不得标记 DONE。若外部操作已经发生，保留事实和证据，转入对账/阻塞，不宣称回滚或成功。
- **资源键作用域**：占用键采用全局规范键。项目私有资源使用包含项目 UUID 的命名空间，共享仓库或部署目标使用统一、不可由请求任意指定的规范 ID；不同项目同一真实资源必须争用同一全局唯一索引；独立工作树不因共用仓库而被无谓串行。策略的 exclusive_keys 是每个节点的强制集合，客户端可以列出已允许的标签但不能绕过任意一项；project:<label> 由服务器加项目 UUID，global:<id> 须在实际领取前由可信资源 manager 证明与真实共享目标一致，无法证明则拒绝提供执行授权。失效执行未核实停止，不释放占用。

## 8. TDD 与验收矩阵（每条有公共接口/数据库/端到端证据）

| 编号 | 场景 | 必须成立 |
|---|---|---|
| T01 | 手动新建 / 更新 / 激活 | DRAFT 不可领；完整计划和版本冻结、默认单 anchor；同 key 不重复创建 |
| T02 | 计划错误 | 环、未知边、不可及节点、漏验收项、非法路径、错误 anchor 全拒绝且无半计划 |
| T03 | 版本竞争 | 两客户端相同 expected_revision 仅一成功；激活后无法修改旧正文 |
| T04 | SQLite 两连接竞争 | 32 并发 claim 同一 item 至多一个有效 execution，fence 唯一；不同 worktree 的 item 可并行执行 |
| T05 | 重启恢复 | 进程退出后 reconnect 可读取已提交 plan、lease、event、回执；过期由 reaper 回收，不靠内存计时 |
| T06 | 丢包 / 重放 | 完成提交后断开，原 key 返回原结果，异参同 key 拒绝；新 key 不重复推进 |
| T07 | 过期 / 撤权 | 旧 fence 报告、心跳、证据、review 均拒绝；未核实副作用不重领 |
| T08 | 独占资源 | 任务 scope 互斥；过期但未核实仍不得释放；明确停止后才释放 |
| T09 | 失败修复循环 | 原阶段 transient backoff、CODE_DEFECT 回开发、超过尝试限阻塞；无无限循环 |
| T10 | 安全审查 | 开发身份/祖先贡献者不得审批；有效证据必须同 epoch/SHA；独立复审关闭阻断 finding |
| T11 | 候选变更 | 即使同 SHA 新 epoch，旧证据/审批失效；整合 SHA 必须重新验证和独立审查 |
| T12 | 人工决策、暂停恢复、取消 | 决策解决回原 phase，无越权流转；暂停不抢占执行；取消保留事实和对账 |
| T13 | 交付安全 | 无权限、未审查、证据缺失、错误 SHA、未知远端结果均不可 DONE；人工认可不等同 merge |
| T14 | 权限和隔离 | 跨项目猜 ID、cursor 重用、伪造 principal/模型/能力、越权 verify 和 role revoke 受控 |
| T15 | SQLite 原生集成 | WAL、foreign_keys、busy timeout、事务 rollback、文件重启、真实唯一/FK/check/partial index；分离连接，不用 :memory: 替代 |
| T16 | MCP 真实协议 | 初始化/协商/tools/list/output schema、成功/业务错误/断线重试、并发 client、凭据、大小与分页上限 |
| T17 | 端到端真实工具 | Dot 或 schedule 真正 claim，Codex 真开发，独立审查真实修复，CI 真实产物，最终合法交付 |
| T18 | 全链一致性 | fault injection 在状态/attempt/event/receipt 写入期间崩溃，全部提交或回滚；外部意图和对账可恢复 |

TDD 顺序：先领域不变量正反例，后原生 SQLite integration、真实 MCP compatibility、真实工具 end-to-end；架构门禁、format、clippy、tests 按 AGENTS.md 均通过。独立 Review 必须由不同身份完成。当前文档和 schema 验证不等同业务已实现，不提供模拟成功。
