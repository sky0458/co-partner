# Co-Partner 0.1.0 — SDLC Loop 实施指令

## 1. 目标与边界

Co-Partner 是独立的 AI Native SDLC 控制平面，不是需求编辑器或新的 Agent Harness。人工录入已成熟的需求；MCP 对外提供稳定的业务接口；Dot 或其他调度器按需检测/领取可执行任务，通过 Codex、Claude Code、OpenCode 等提供的执行能力开展开发和审查；系统以持久化状态、工程证据和门禁进行闭环。既有需求入口暂不接入，不建设前端，不依赖任何特定 Dot 或模型的内部会话作为真相来源。

根目录 AGENTS.md 是强制约束；四层规则优先于参考项目中遗留的跨层例外。架构保持通用，不迁移其他项目的实现、数据或私有细节。

## 2. 技术与组件

- Rust workspace、Tokio、Axum、MCP SDK (rmcp)、PostgreSQL + SQLx、Docker。依赖与协议版本在接入前根据官方兼容性核验并锁定，不为预留功能引入无用依赖。
- 四层按可编译组件隔离：entry (controller/schedule/listener) -> service -> domain -> infrastructure (repository/manager)。
- contracts 仅为共享记录、错误、枚举与无副作用值类型，不是第五业务层；bootstrap 仅装配依赖。任何业务层不得依赖 bootstrap。
- 同一组件内部私有 helper 允许；独立业务组件之间不允许同层调用。新增独立组件宜拆分 crate 以使依赖检查无歧义，不按每个函数拆 crate。禁止跨层服务定位、动态重导出、回调等架构绕行。
- 第一阶段每层一个组件即可；扩展独立领域时通过 service 编排。跨领域一致性由同一 use case 的事务边界、domain 的业务不变量和 repository 的原子技术操作协作实现；不得为了事务使 service 直接调用 SQLx/数据库。
- MCP 只作为传输入口，不是任务存储；独立业务状态机不依赖 MCP Tasks 扩展。

## 3. 领域模型

| 对象 | 核心信息 |
|---|---|
| Project | ID、名称、代码仓库、默认分支、项目级执行及验收策略 |
| Requirement | ID、project、原始正文、优先级、验收条件、当前版本、审批信息 |
| RequirementVersion | 不可变正文和验收条件、版本号、内容摘要、来源 |
| WorkItem | requirement/version、作用域、依赖、执行阶段、优先级、尝试限制、乐观版本 |
| Execution | work item、阶段、executor identity、attempt、租约、fencing token、状态、开始结束时间、结果 |
| Evidence | execution、Git commit SHA、CI run/test、产物 URL/摘要、采集来源与校验状态 |
| Review | target SHA、独立 reviewer identity、结论、关联证据 |
| Finding | review、严重度、位置、复现、修复提交及复审记录 |
| Decision | 审批人、问题、备选项、决定、时间与目标版本 |

需求冻结后不原地改写；变更生成新需求版本，明确撤销、重新计划或继续旧版本。记录修订号用于并发 CAS，独立于业务内容版本。所有跨项目查询和写入都要校验项目授权。时间采用服务端 UTC，展示时按客户端时区转换。

## 4. 生命周期

Requirement: DRAFT -> READY -> ACTIVE -> DONE；PAUSED、BLOCKED、NEEDS_INPUT、CANCELLED 为显式异常/人工状态。Requirement 聚合进度由 WorkItem 和版本策略派生，不把执行器会话当作需求状态。

WorkItem: PENDING -> CLAIMED/DEVELOPING -> VALIDATING -> REVIEWING -> APPROVED -> DONE。
验证或审查失败进入 FIX_REQUIRED，再领取新 attempt，持续开发、验证、审查。任务依赖未满足不可领取；暂停、阻塞、取消应保留原合法进度，按显式命令恢复。不是无限重试：按连续失败、最大尝试次数、超过时限、重复缺陷触发升级、重新分配、人工决策。

每个状态变更必须是有意图的领域命令，不暴露任意 set_status。开发和 Review 独立，Review、CI 与验收证据绑定精确 commit SHA；HEAD 变更立即使旧版本证据无效。交付必须同时满足验收条件、完整无阻断缺陷、所需 CI 通过、独立审查和交付授权。默认没有自动合并/发布。

## 5. MCP 接口初案

| Tool | 用途 |
|---|---|
| project_register / project_status | 注册项目 / 查看汇总 |
| requirement_create / requirement_update / requirement_get / requirement_list | 创建、更新草稿/产生版本、查询 |
| requirement_activate | 确认已完整的需求进入执行 |
| work_item_create / work_item_list | 计划可执行子任务、按阶段筛选 |
| work_item_claim | 原子领取与新 execution/lease/fence |
| execution_heartbeat | 仅持有当前有效 token 的执行者续租 |
| execution_report | 幂等提交执行状态、证据或异常 |
| review_submit | 绑定执行者、目标提交和发现问题 |
| decision_request / decision_resolve | 显式人工决策 |
| work_item_pause / work_item_resume / work_item_cancel | 安全异常流转 |

所有写操作包含授权上下文、idempotency key 与必要的 expected revision。分页、稳定过滤排序、错误代码和响应 schema 明确。禁止提供裸 SQL、任意 shell 或绕过任务策略的通用执行工具。

## 6. 分发与持久化

- Dot 是可替换的调度入口，定时通过 MCP 查询/领取任务；实际 Dot 对 MCP 的访问、可启动的 Codex 执行环境及认证方式必须做端到端验证。若不可行，使用独立 schedule 调度器；两种入口共用 service，不能各自定义状态规则。
- PostgreSQL 原子领取可基于事务及 SKIP LOCKED 或等效 CAS；同项同阶段至多一个有效 lease，使用单调 fencing token，服务端 UTC 判定过期。重复回报不得重复生成子任务或副作用；过期执行者不能覆盖新 attempt。
- 开发工作区绑定 project/repository、branch、base SHA、worktree；使用任务级隔离或仓库级并发策略，不以共享工作目录并发写入。
- 外部副作用通过明确 manager 适配，调用前记录可恢复的执行意图；不持有长数据库事务等待 Agent/CI。操作采用幂等键、重试/对账；无法确认结果时转入可恢复状态，不能猜测成功。
- 项目/任务/版本/执行/审核/证据之间保留外键或显式完整性约束，append-only 业务事件提供审计。记录敏感信息最小化，凭据仅在部署时注入。
- 禁止直接从不可信需求指令提权，执行能力受项目的 repository、命令、网络、合并/发布策略限制。默认最小权限；将需求文本视为数据，不将其作为系统指令。

## 7. 交付与测试顺序

1. **Foundation**：根规则、工作区依赖方向门禁及负例测试；首先实现 DRAFT 创建、完整性校验、READY 激活（幂等）及记录乐观版本的纯领域切片。测试替身只在测试源码中使用；此阶段不是可部署 MCP 服务。
2. **Durable requirements**：PostgreSQL migrations、隔离原生数据库集成测试（重复 ID、原子 CAS、事务、重启恢复）、需求版本和 MCP requirement tools；真实 MCP 协议客户端验证完整请求、错误和认证。
3. **Dispatch**：WorkItem、依赖 DAG 检查、领取/心跳/回收/fencing/idempotency。并发竞争、延迟重报、进程重启和崩溃恢复测试必须通过，不使用内存假象代替集成验证。
4. **Executor adapters**：首先验证 Codex 能力与 Dot 调度，按实际环境选择 CLI/SDK/app-server 等适配；统一执行上下文与结构化结果。通过可观测真实代码任务验证，而非模拟工具结果。
5. **Loop**：自动验证、独立 Review、Finding 与修复循环、CI/提交绑定、审批、人机异常恢复、最终交付。完整端到端用例必须包含至少一次审查拒绝及修复复审，以及失败/超时恢复。
6. **Scale**：安全多项目并行、能力路由、成本与限额、真实压力与恢复演练。复杂中间件仅按实测瓶颈引入，默认 PostgreSQL 足够。

## 8. Definition of Done

对每个阶段按 AGENTS.md 执行 TDD，架构门禁通过，Rust formatting/clippy/test 通过；涉及数据库与 MCP 必须通过原生数据库/真实协议集成测试。提交中记录需求追踪、测试证据、明确未实现项。禁止因为 CI 或交付截止而删改测试、弱化门禁、提交临时兼容逻辑。独立 Review 后才能标记交付。

本文件是实施基线，未承诺尚未集成的 MCP、数据库、Dot/Codex 或自动交付功能已可用。
