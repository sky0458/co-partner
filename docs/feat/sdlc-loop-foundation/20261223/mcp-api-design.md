# Co-Partner — MCP 功能与接口契约 v1

> **历史基础设计（2026-12-23）**：原强制独立、先验证后审查契约仅适用于旧冻结流程。新建/更新项目策略及当前客户端以 [AI-native 现行流程与角色契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md) 为准；其余未被替代的安全、存储及证据约束保留。

> 设计基线（尚未实现）。与 data-model-design.md、workflow-design.md 及 schema-design.sql 共同构成 0.1.x 的目标契约；根 AGENTS.md 始终优先。旧实施指令的接口初案以本设计收敛。用户明确首期使用 SQLite + SQLx，后续接入 PostgreSQL；不改变 MCP/领域契约。

## 1. 产品定位与客户端责任

Co-Partner 是需求、计划、执行、验证、独立审查与交付的持久化事实源；支持人工录入，不包含需求编辑器、LLM 对话 UI、代码工作台，也不要求调用方使用特定 Harness。调用者可以是 ChatGPT/Dot、Codex、Claude Code、OpenCode、独立 schedule 或其他可通过 MCP 访问的执行器。

**拉取优先**：调度器定期读取项目、查询可领取任务，由实际执行主体以自己的认证身份调用 claim，领取后才调用开发工具，定期 heartbeat，并回传证据。若 Dot 只能负责调度，不能代表独立开发者或审查者伪造身份；必须通过各自受授权的执行主体令牌/外部适配器完成。Dot 是否具备 MCP 与 Codex 调用能力须实测；不具备时用独立调度器，协议不变。服务端不阻塞 MCP 调用等待长期开发。

## 2. MCP 协议与通用约定

- 以官方 MCP 标准 Streamable HTTP 单端点 `/mcp` 为主要部署方式；支持初始化与版本/能力协商、tools/list、tools/call、标准 JSON-RPC 错误；生产构建不开放本地 stdio；仅隔离资格测试构建包含该 fixture。协议和 rmcp 版本在实施时依据 SDK 实际互操作测试锁定，不硬编码尚不兼容的版本。
- 所有工具前缀统一 `co_partner_`，下文表格省略此前缀；例如 `co_partner_requirement_create`。业务 API v1 独立于 MCP 协议版本。tools/list 返回稳定的名称、description、inputSchema、outputSchema 与保守的 readOnlyHint/destructiveHint/idempotentHint；annotation 不是授权依据。
- 采用封闭 JSON Object schema（additionalProperties: false），显式 required、枚举、长度、数量限制、格式；Rust serde 类型与 JSON Schema 从同一契约实现，schema snapshot 作为 CI 门禁。输出统一 structuredContent，兼顾旧客户端提供其 JSON 文本；不依赖 MCP Tasks 扩展。暂不提供 prompts/resources：工具查询即能满足首版，后续增加只读资源 URI 不改变现有工具。长时任务由业务 execution 持久化。
- JSON-RPC id、MCP session id、业务 idempotency_key 与 execution_id 完全不同。调用被取消、HTTP 断开或 MCP 会话结束，不等于撤销已提交业务事务或停止外部执行。
- MCP 机器对接只有一种：HTTPS 下以 Authorization: Bearer 传递已登记客户端的访问密钥。不接收浏览器 JWT、Basic 或旧机器令牌。身份和角色由服务端关联；详见[接入与切换指南](../../../access-keys.zh-CN.md)。
- 请求体默认 1 MiB，单个需求正文 256 KiB，单项说明 64 KiB，验收标准最多 100 条，每条最多 4 KiB；Plan 最多 100 个节点，最多 1,000 条边，证据 URL/路径与报告摘要有上限。大日志/附件只保存元数据和授权受控的引用/摘要，不开放任意文件读写。
- UUID 由服务器生成，API 使用规范小写 UUID 字符串；用户可给 external_ref（项目内唯一，非全局身份）。正整数 revision/version/fence/seq 在 JSON 使用规范十进制字符串，避免 JS 53 位整数精度损失；DB 使用有符号 64 位整数，溢出拒绝。时间为服务端 RFC3339 UTC（毫秒），数据库为 UTC epoch milliseconds。
- 所有项目内工具显式 project_id；所有写指令必须携带 idempotency_key（UUID 或 16–128 字符随机值）。改现有聚合传 expected_revision（表中 R）；claim 用原子选取与 fence；heartbeat/report/review_submit 用 E（执行证明）而非 aggregate revision；不能用任意 set_status。每次新的业务意图用新 key；网络重试原 key + 原参数。修改已确认 key 的参数返回 IDEMPOTENCY_CONFLICT。
- 列表统一 keyset 分页：limit 默认 50，1–100；cursor 不透明、签名且绑定 project、筛选、排序与访问身份，错误/过期拒绝；按创建时间/ID 或事件 seq 稳定排序，不使用 offset。active/eligible 是实时视图而非分页快照，claim 必须重新检查。
- 业务错误返回工具结果 isError:true + structuredContent，不将正常的业务冲突包装为 JSON-RPC 协议错误；无法识别工具/无效 JSON-RPC 使用 MCP/JSON-RPC 标准错误。无工作可领取是成功结果，不是错误。

### 2.1 通用输入和输出

表中 P = project_id；K = idempotency_key；R = expected_revision（要修改的 Project/Requirement/Run/WorkItem/Decision/Delivery）；E = execution_id + fence（字符串），且身份必须为该执行的 owner；L = limit?,cursor?。问号表示可选，其余必填。列表筛选不接受 SQL、任意字段名或排序表达式。

每个工具结构化成功返回：
```json
{"api_version":"1","request_id":"server-generated-id","server_time":"2026-12-23T14:00:00.000Z","ok":true,"result":{}}
```
失败返回：
```json
{"api_version":"1","request_id":"server-generated-id","server_time":"2026-12-23T14:00:00.000Z","ok":false,"error":{"code":"REVISION_CONFLICT","message":"Record changed; refresh before retrying.","retryable":false,"details":{"current_revision":"5"}}}
```
outputSchema 对 success/error 做互斥约束；result 为表中定义的 DTO；List<T> = {items:T[],next_cursor:string|null}。权限失败不得暴露异项目 ID、状态或存在性；不返回 SQL、堆栈、密钥。

### 2.2 共享 DTO 字段字典

| DTO | 字段（省略统一 project_id 时仍须返回） |
|---|---|
| Project | id, slug, name, repository_url, target_ref, enabled, policy_version, revision, created_at, updated_at |
| Policy | version, digest, policy（详见 data-model） |
| PrincipalProfile | principal_id, kind, display_name, engine?, model_label?, capabilities[], enabled, revision（模型标签非身份证明） |
| Requirement | id, external_ref?, head_version, priority, revision, derived_status, latest_run_id?, created_at, updated_at |
| RequirementVersion | requirement_id, version, title, body_markdown, acceptance_criteria[{id,text}], references[{label,uri,sha256?}], content_sha256, created_by, created_at |
| PlanInput | items[{key,title,instructions,criterion_ids[],depends_on[],required_capabilities[],allowed_paths[],resource_keys[]}], delivery_key；见工作流；省略时生成一个主任务 |
| Run | id, requirement_id, requirement_version, run_no, policy_version, policy_digest, base_sha, base_verification (UNVERIFIED/VERIFIED，由可信 Git 核验状态决定，尚未接通 manager 时为 UNVERIFIED), state, revision, delivery_item_id, created_at, ended_at? |
| WorkItem | id, run_id, plan_key, title, instructions, criterion_ids[], dependency_ids[], allowed_paths[], required_capabilities[], resource_keys[], role (CHANGE/ANCHOR), phase, state, blocked_reason?, paused_from?, priority, attempt_counts, candidate_sha?, candidate_epoch, revision, available_at, active_execution_id? |
| Execution | id, work_item_id, phase, attempt_no, fence, actor_id, engine?, model_label?, state, leased_at, lease_expires_at, heartbeat_seq, last_heartbeat_at?, candidate_epoch?, candidate_sha?, external_ref?, outcome_code?, summary?, ended_at? |
| Assignment | project, policy（冻结版本）, requirement_version, run, work_item, dependency_outputs[{work_item_id,sha}], unresolved_findings[], resolved_decisions[], execution, workspace_spec{repository_url,target_ref,base_sha,checkout_sha,candidate_source_ref,work_ref,allowed_paths}, effective_resource_keys（冻结与当前策略实际占用合集）, lease_expires_at；不返回凭据 |
| Evidence | id, item_id, execution_id?, candidate_epoch, candidate_sha, kind, source, check_key?, external_ref?, uri?, sha256?, conclusion, metadata, verification, provider_subject?, provider_revision?, verified_by?, verified_at?, created_at |
| Review | id, execution_id, work_item_id, candidate_epoch, target_sha, reviewer_id, verdict, summary, criterion_results[{criterion_id,conclusion,evidence_ids[]}], finding_ids[], resolved_finding_ids[], created_at |
| Finding | id, review_id, severity, fingerprint, location?, description, reproduction?, status, resolution_review_id?, resolution_sha? |
| Decision | id, run_id, item_id?, question, options[{id,label}], allow_free_text, status, response?, requested_by, resolved_by?, revision, created_at, resolved_at? |
| Delivery | id, run_id, work_item_id, candidate_epoch, candidate_sha, target_ref, expected_target_sha, mode, state, authorized_by, external_ref?, observed_sha?, revision, created_at, ended_at? |
| AuditEvent | seq, project_id, aggregate_type, aggregate_id, event_type, actor_id, request_id, occurred_at, payload（脱敏） |

Acceptance criterion ID 在一个 RequirementVersion 内稳定唯一；变更版本保持未修改条目的 ID。Git SHA 为可验证的完整 40/64 位十六进制 OID，不接受短 SHA，算法与项目仓库一致。不能用本地分支名/PR URL 替代 SHA。references、evidence URI 只作为引用，默认不自动抓取；必须限制受支持协议（https、受控 artifact URI）、授权及允许的源。工作区路径为仓库相对规范路径，拒绝绝对路径和穿越路径。

## 3. 工具完整清单

角色：OWNER 所有者；EDITOR 需求维护；DISPATCHER 调度；DEVELOPER、VALIDATOR、REVIEWER、VERIFIER 对应独立执行或证据验证；READER 只读。OWNER 不代表有权冒充其他执行身份，也不能绕过独立 Review；全局 ADMIN 仅负责注册项目/身份，默认不读取其他项目正文。所有角色都必须先有项目 membership；多角色实际操作仍受不相容身份约束。读接口按角色/任务授权返回所需数据，不能仅校验 UUID。

### A. 项目、身份和策略（8）

| Tool | Input | Result / 行为 | 权限 |
|---|---|---|---|
| project_register | K, slug,name,repository_url,target_ref,owner_principal_id,policy | Project, Policy；原子创建项目、策略 v1 与指定 owner membership（已预配 HUMAN principal） | ADMIN |
| project_list | L, enabled? | List<Project>（只允许成员项目） | authenticated |
| project_get | P | Project, Policy, status_summary{requirements_by_status,items_by_phase_state,live_executions,open_decisions,open_deliveries} | READER及其他成员 |
| project_policy_update | P,K,R,policy,reason | Project, Policy；创建不可变策略版本；运行中 run 使用旧快照，安全撤权立即生效 | OWNER |
| project_set_enabled | P,K,R,enabled,reason | Project；disabled 禁止新激活/领取/交付授权，不撤销正在运行的 lease；紧急撤权由成员/身份操作处理 | OWNER |
| project_member_set | P,K,R,principal_id,roles[],enabled,reason | Project, membership; enabled=true 替换角色集合，false 撤销该成员全部角色；不允许取消最后 OWNER；撤权本事务废止其未完成的相应执行 | OWNER |
| executor_register | K, principal_id, engine,model_label?,capabilities[],enabled,expected_revision?,reason | PrincipalProfile；principal 必须由安全环境预配，不能自注册提权；更新必须带 expected_revision | ADMIN |
| executor_list | P,L,phase?,enabled? | List<PrincipalProfile>（只返回项目授权执行者） | OWNER/DISPATCHER |

strategy 策略的新门禁必须经用户明确确认后实施；上面的 rule 快照不能放宽当前安全控制。凭据管理归部署/IdP，不提供凭据读写 MCP tool。

### B. Requirement 和 Run（9）

| Tool | Input | Result / 行为 | 权限 |
|---|---|---|---|
| requirement_create | P,K,external_ref?,title,body_markdown,acceptance_criteria[],references[]?,priority? | Requirement, RequirementVersion v1（DRAFT）；external_ref 项目内唯一 | EDITOR/OWNER |
| requirement_update | P,K,R,requirement_id,title,body_markdown,acceptance_criteria[],references[]?,priority?,reason | Requirement, 新不可变 RequirementVersion；有非终态 run 时拒绝，先暂停仅不能修改冻结版本，须明确取消/结案后再改 | EDITOR/OWNER |
| requirement_get | P,requirement_id,version?,run_id? | Requirement, 指定/当前 version, Run? | authorized member |
| requirement_list | P,L,status? (DRAFT/READY/ACTIVE/PAUSED/CANCELLING/CANCELLED/DONE),external_ref?,priority?,updated_since? | List<Requirement> | authorized member |
| requirement_history | P,L,requirement_id,kind (VERSIONS/RUNS) | List<RequirementVersion> 或 List<Run>，按 kind 明确输出 | authorized member |
| requirement_activate | P,K,R,requirement_id,version,base_sha,plan?,rerun_from? | Requirement, Run, WorkItem[]；一次事务校验验收、计划 DAG、base SHA 与策略后冻结运行；相同 key 返回既有结果 | OWNER/明确授权 EDITOR |
| requirement_pause | P,K,R,run_id,reason | Run；禁止新 claim，已运行执行可正常报告；不篡改冻结版本 | OWNER/DISPATCHER |
| requirement_resume | P,K,R,run_id,reason | Run；仅解除运行级暂停，保留单项阻塞/暂停 | OWNER/DISPATCHER |
| requirement_cancel | P,K,R,run_id,reason | Run（CANCELLING/CANCELLED）, outstanding reconciliation IDs；撤销所有有效租约，保留证据；不等同于停止远端进程 | OWNER |

没有单独 work_item_create：计划在 activate 一次性提交/校验/冻结，避免部分任务或循环依赖向执行者暴露。缺省 plan 产生单一 delivery anchor；非终态运行禁止偷偷添加节点。若需求变化，明确取消当前 run 并生成新版本/运行，不修改旧证据。

### C. WorkItem、领取（6）

| Tool | Input | Result / 行为 | 权限 |
|---|---|---|---|
| work_item_list | P,L,run_id?,requirement_id?,phase?,state?,eligible_only?,capabilities? | List<WorkItem>；eligible_only 仅提示，最终由 claim 检查；读取当前真实 phase | project member，按角色与范围 |
| work_item_get | P,work_item_id | WorkItem, latest Execution?, dependency outputs, current findings | project member |
| work_item_claim | P,K,work_item_id?,phase?,capabilities?,lease_seconds? | {claimed:true,assignment:Assignment} 或 {claimed:false,reason,retry_after_ms}；一次只领一个符合认证执行者能力与角色的阶段 | DEVELOPER/VALIDATOR/REVIEWER |
| work_item_pause | P,K,R,work_item_id,reason | WorkItem；仅无 live lease 的非终态条目；RUNNING 返回 ACTIVE_EXECUTION | OWNER/DISPATCHER |
| work_item_resume | P,K,R,work_item_id,reason | WorkItem；只能恢复自身 PAUSED/可解除 BLOCKED 或 RETRY_WAIT；若有决策、权限、依赖或对账未完成则拒绝 | OWNER/DISPATCHER |
| work_item_cancel | P,K,R,work_item_id,reason | WorkItem；撤销 live lease，依赖者不可领取，run 不可能 DONE，需取消重规划；不把取消视为成功依赖 | OWNER |

DELIVER 不由开发/审查执行主体 claim；由 Delivery 专用工具和外部操作对账机制管理。Dispatcher 只能协调，不能领取后将 execution_id/token 当成另一主体的权限。capabilities 参数只能进一步限制服务器登记能力，不能增加权限。默认租约 300s（策略 60–900s），建议每 60s heartbeat；实际 client 周期可配置，不采用 300s 长阻塞响应。

### D. Execution 与证据（8）

| Tool | Input | Result / 行为 | 权限 |
|---|---|---|---|
| execution_get | P,execution_id | Execution, evidence summary | execution owner/authorized project role |
| execution_list | P,L,work_item_id?,run_id?,state?,phase? | List<Execution> | authorized project role |
| execution_heartbeat | P,K,E,heartbeat_seq,progress_summary? | Execution（含新 lease_expires_at）；严格单调 seq，过期/撤销/旧 fence 拒绝 | 当前 execution owner |
| execution_report | P,K,E,outcome,summary,external_ref?,candidate_sha?,evidence_ids[]?,failure_code?,decision_request? | Execution, WorkItem, Decision?；开发成功必须给完整 candidate SHA，验证成功必须满足证据门禁；REVIEW 成功必须用 review_submit | 当前 execution owner |
| execution_reconcile | P,K,execution_id,outcome (STOPPED/NO_EFFECT/EFFECT_OBSERVED/UNKNOWN),evidence_ids[],reason | Execution, WorkItem, Run；对已失效执行核对远端停止/副作用；UNKNOWN 保持阻塞 | VERIFIER/OWNER，有对应可信或明确人工证据 |
| evidence_add | P,K,E,kind,source,check_key?,external_ref?,uri?,sha256?,conclusion,metadata?,candidate_sha? | Evidence（REPORTED）；仅当前有效 execution，绑定 item/epoch；DEVELOP 阶段无已提交 candidate 时只允许非门禁日志，开发提交通过 report 锁定 | 当前 execution owner |
| evidence_verify | P,K,evidence_id,verification,source_check_ref,reason | Evidence；必须由可信 manager 或受授权且独立的 verifier 出具来源核验，不能凭空改 VERIFIED | VERIFIER/system manager |
| evidence_list | P,L,work_item_id?,execution_id?,candidate_sha?,kind?,verification? | List<Evidence> | project member |

outcome = SUCCEEDED / FAILED / BLOCKED / NEEDS_INPUT / ABORTED。仅 heartbeat 表达进度。outcome FAILED 分类 TRANSIENT（当前 phase 重试）、CODE_DEFECT（回 DEVELOP）、FATAL（BLOCKED）；分类由规则与可信结果确定，客户端只是提出。NEEDS_INPUT 必填 decision_request={question,options[{id,label}],allow_free_text}。ABORTED 不等同于用户取消任务，按重试/对账策略。外部调用未明确成功或失败时，不能自动视为无副作用。

Evidence.kind: COMMIT / TEST / CI / LOG / BUILD / ARTIFACT / RECONCILIATION / DELIVERY; conclusion=PASS/FAIL/UNKNOWN/INFO; verification=REPORTED/VERIFIED/REJECTED；只有可信已核验且匹配当前 epoch/SHA、必需检查标识的 EVIDENCE 才能通过对应门禁。TEST/CI 等被用作门禁的条目必填 check_key；每个项目策略定义数据源与检查标识。对账和交付证据不是执行器随意上传的通过证明：非执行场景由可信 manager 或 VERIFIER 以 evidence_attest 入库（见下一组），人工接受不伪装成 provider 验证。

### E. Review、Decision、Delivery、审计（9）

| Tool | Input | Result / 行为 | 权限 |
|---|---|---|---|
| review_submit | P,K,E,target_sha,verdict,summary,findings[{severity,fingerprint,location?,description,reproduction?}],resolved_finding_ids[],criterion_results[{criterion_id,conclusion,evidence_ids[]}],evidence_ids[]? | Review, Finding[], WorkItem；只接受 REVIEW 阶段；拒绝/通过均结束该 attempt；阻断发现/证据/身份验证决定可否通过 | 当前独立 REVIEWER |
| review_list | P,L,work_item_id?,target_sha? | List<Review> | project member |
| finding_list | P,L,work_item_id?,status?,severity? | List<Finding> | project member |
| decision_list | P,L,run_id?,work_item_id?,status? | List<Decision> | project member |
| decision_resolve | P,K,R,decision_id,option_id?,free_text?,reason | Decision, WorkItem?；二选一且符合选项约束；解决后按原阶段重新排队，不越过门禁 | OWNER |
| evidence_attest | P,K,run_id,work_item_id,execution_id?,candidate_epoch,candidate_sha?,kind,source,check_key?,external_ref?,uri?,sha256?,conclusion,source_check_ref,reason | Evidence；限定 RECONCILIATION/DELIVERY 或外部可信 CI/TEST；验证外部来源后 VERIFIED；人工仅记录 MANUAL_ATTEST source，不冒称外部系统核验 | VERIFIER/system manager；MANUAL_ATTEST 为 OWNER 明确确认 |
| delivery_get | P,run_id,L | List<Delivery>；按 run 查询授权及交付历史 | authorized project member |
| delivery_prepare | P,K,run_id,R,candidate_sha,expected_target_sha,mode,reason | Delivery（AUTHORIZED），仅精确 SHA 所有门禁已通过、当前安全政策和显式授权允许时生成；不自动合并/发布 | OWNER |
| delivery_confirm | P,K,delivery_id,R,outcome,observed_sha?,external_ref?,evidence_ids[],reason | Delivery, Run；outcome ACCEPTED/FAILED/UNKNOWN；核验约定的交付结果，不能仅凭 URL 或任意 sha 标记 DONE | OWNER/授权 VERIFIER |

另有 `co_partner_audit_list(P,L,aggregate_type?,aggregate_id?,after_seq?) -> List<AuditEvent>`（授权成员），为增量监控与故障追踪；不公开认证信息、正文和敏感日志。总计 41 个工具（含审计）。首阶段按能力分批暴露；tools/list 不宣称未实现的能力；实际部署不暴露空壳接口。内部 reaper、外部 manager listener、对账 worker 经 entry -> service 调用相同用例，不额外开放任意状态修改。

Review verdict=APPROVE / REQUEST_CHANGES；REQUEST_CHANGES 必须描述至少一项可行动 finding。APPROVE 必须覆盖节点全部负责的 criterion（anchor 覆盖整份冻结需求），criterion conclusion=PASS/FAIL/UNKNOWN，每个 PASS 引用适用证据或独立审核依据；FAIL/UNKNOWN 不得当作通过。severity=BLOCKER/HIGH/MEDIUM/LOW/INFO，阻断级别由冻结策略规定，默认 BLOCKER/HIGH；阻断 finding 只能由独立复审确认关闭。APPROVE 如仍有阻断缺陷、缺少必需 evidence 或审查人数不足，则拒绝通过门禁；允许当前合规独立审查记为 APPROVE 但继续 REVIEW 等待其他身份，不提前完成 WorkItem。

### 3.1 常见字段中文释义与可信证据补充

| 字段 | 中文业务含义 |
|---|---|
| project_id / requirement_id / run_id / work_item_id / execution_id | 项目、稳定需求、冻结运行轮次、任务节点、执行尝试 UUID；各自独立，不可混用 |
| idempotency_key / expected_revision | 同一业务意图的重试键 / 聚合预期修订号；与内容版本不同 |
| principal_id / owner_principal_id / actor_id / reviewer_id | 认证主体、项目所有者、实际调用者、独立审查者；不接受自报身份提升权限 |
| slug / name / repository_url / target_ref | 项目标识、名称、绑定代码仓库、Git 目标引用 |
| policy / policy_version / enabled / reason | 业务策略、不可变策略版本、启用标志、操作原因 |
| version / head_version / requirement_version / run_no / rerun_from | 不可变内容版本、当前版本、冻结运行版本、运行轮次、重运行来源 |
| title / body_markdown / external_ref / priority | 标题、需求正文、外部引用、调度优先级（0～100） |
| acceptance_criteria / references / criterion_ids / criterion_results | 验收标准、授权引用、任务负责验收 ID、逐项核验结论 |
| plan / plan_key / delivery_key / depends_on / dependency_outputs | 冻结 DAG 计划、节点键、唯一交付节点、依赖边、前置候选输出 |
| allowed_paths / required_capabilities / resource_keys | 允许仓库路径、所需能力、规范排他资源键 |
| phase / state / status / blocked_reason / paused_from | 执行阶段、独立状态、派生或对应状态筛选、阻塞原因、暂停原状态 |
| engine / model_label / capabilities | 登记执行引擎、非身份模型标签、登记能力 |
| fence / attempt_no / lease_seconds / lease_expires_at / heartbeat_seq | 单调栅栏令牌、阶段尝试序号、租约时长秒数、服务端到期 UTC 时刻、心跳序号 |
| progress_summary / summary / outcome / outcome_code / failure_code | 进度摘要、结果摘要、业务结果及分类、失败类别 |
| base_sha / candidate_sha / candidate_epoch / target_sha / expected_target_sha / observed_sha | 基准完整 SHA、候选完整 SHA、候选轮次、审查目标、授权预期交付目标、远端实际观察 SHA |
| evidence_id / evidence_ids / kind / source / check_key / sha256 / uri / metadata | 证据标识及关联集合、类型、真实来源、检查标识、内容摘要、授权引用、脱敏元数据 |
| verification / source_check_ref / provider_subject / provider_revision | 可信来源核验状态、核验凭证、提供方稳定检查对象、经提供方核验的有序版本 |
| verdict / findings / severity / fingerprint / location / description / reproduction / resolved_finding_ids | 审查结论、缺陷集合、严重度、稳定指纹、位置、描述、复现、复审关闭项 |
| decision_id / question / options / allow_free_text / option_id / free_text | 人工决策、问题、备选项、是否自由回答、所选项或自由回答（二选一） |
| delivery_id / mode / observed_sha / external_ref | 交付意图、授权交付模式、可信实际 SHA、外部系统引用 |
| limit / cursor / updated_since / after_seq / aggregate_type / aggregate_id | 有界分页大小、签名不透明游标、更新时间筛选、审计序号、聚合类型与标识 |
| claimed / assignment / retry_after_ms / eligible_only | 是否领到任务、冻结执行上下文、退避毫秒数、仅筛选可能可领取项 |
| api_version / request_id / server_time / ok / result / error | 业务契约版本、请求关联标识、服务器时间、成功标志、业务结果、结构化错误 |

详细数据库字段及枚举中文业务含义、类型、可空性、默认值、约束见 [中文数据字典](data-dictionary.zh-CN.md)。证据的 provider_subject 与 provider_revision 只能由可信 manager/核验路径派生，不新增客户端自行声明“最新”的参数。不支持有序来源时不得假设后到 PASS 更新；必须对账。交付确认及独立审查遵循工作流 §7.1 的累计贡献者和再次核验不变量。

## 4. 业务错误码全集（稳定机器可读）

| Code | 语义 / 客户端行为 |
|---|---|
| INVALID_ARGUMENT / LIMIT_EXCEEDED | 入参不合法/超限，修正后用新 key |
| AUTHENTICATION_REQUIRED / FORBIDDEN / NOT_FOUND | 认证/授权失败或资源不存在；不得探测其他项目 |
| ALREADY_EXISTS | unique 冲突（如 external_ref）；查询既有对象 |
| REVISION_CONFLICT | 并发修改；刷新当前对象后重新决策 |
| IDEMPOTENCY_CONFLICT | 相同 key 改了规范化参数；不可盲目重试 |
| INVALID_TRANSITION / ACTIVE_EXECUTION | 当前状态不允许命令；按状态机处理 |
| PROJECT_DISABLED / RUN_PAUSED / DEPENDENCY_UNMET | 等待合法条件，不得绕行 |
| PLAN_INVALID / PLAN_CYCLE / PLAN_FROZEN | 违反计划 DAG 或冻结规则 |
| LEASE_EXPIRED / STALE_FENCE / EXECUTION_REVOKED | 立即停止本次提交/外部操作，从服务器重新领取 |
| HEARTBEAT_SEQUENCE_CONFLICT | 旧序列或不同内容重用；读取执行状态 |
| CANDIDATE_MISMATCH / EVIDENCE_REQUIRED / EVIDENCE_UNVERIFIED | 对准候选提交并补齐可信证据 |
| REVIEW_CONFLICT / REVIEW_INDEPENDENCE_REQUIRED / FINDING_UNRESOLVED | 不能自审或有未解决阻断问题 |
| DECISION_REQUIRED / RECONCILIATION_REQUIRED / DELIVERY_GATE_FAILED | 需要决策/对账/验收；禁止直接改 DONE |
| RETRY_LIMIT_REACHED | 按策略升级人工或改变执行分配 |
| CURSOR_INVALID / CURSOR_EXPIRED | 从首屏或保存的 audit seq 重查 |
| DB_BUSY / SERVICE_UNAVAILABLE | 可使用原 key 有界退避重试；不知道是否成功先重放 |
| INTERNAL_ERROR | 不泄露实现；保留 request_id，诊断确认后重试 |

## 5. 典型客户端调用链

1. 人工 project_register / requirement_create；补充正文、验收和引用后 requirement_activate。若只想登记不立即执行，保留 DRAFT。
2. Dot 每隔可配置周期 project_list -> work_item_list，发现 DEVELOP。真实 developer principal 用新 K claim，取得 Assignment（冻结正文、计划及 base SHA、依赖成果、workspace spec）。
3. 执行器在隔离 worktree/branch 开发，持续 heartbeat；execution_report(SUCCEEDED,candidate_sha)。下一阶段自动进入 VALIDATE queued。
4. Validator claim 当前 epoch；上传/核验证据，通过后 report。必要时外部 CI 可信 manager 使用 attest；失败根据分类进入 RETRY_WAIT 或 DEVELOP。
5. 独立 REVIEWER claim，review_submit；若发现阻断缺陷，产生 Findings 并回到 DEVELOP，新 candidate epoch 使旧验收与审批无效。直到在同一 SHA 上取得完整证据和独立 Review。
6. 子任务达到 DONE 后，anchor 领取并整合依赖成果，独立验证/Review 整合后的确切 SHA。OWNER delivery_prepare/confirm；MANUAL_ACCEPT 仅代表人工确认，不宣称 Git merge；VERIFIED_MERGE 需提供可信目标分支证据。所有完成条件达成才 Run DONE。
7. 新需求继续按相同机制；任何时刻通过 requirement_get、work_item_get、execution_list、audit_list 恢复上下文；不依赖 Agent 私有会话历史。

## 6. 外部规范参考

- MCP Tools：https://modelcontextprotocol.io/specification/2026-07-28/server/tools
- MCP Authorization：https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization
- SQLite locking/transactions/wal 参考见数据设计。实际部署以支持的正式协议与 SDK 测试为准。
