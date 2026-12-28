# Rust 业务组件与编译边界

已在重构分支实现，待独立评审。基线为 `main` 的 `1df569e58be15eba8b08f6629f786837f98be117`。

## 问题

以前修改一次人工审核，需要同时理解工作台处理器、通用 Service、9,632 行的领域文件和 148 个方法的事务接口。领取、重放、续约和证据查询各自有不同的授权时机。维护者很难从一个入口确认哪些操作已经提交，失败后能否重试。六个包可以阻止部分越层依赖，却不能阻止包内独立组件互调。合包以后，仅查看 Cargo 依赖边还会漏掉这些调用。

## 决定

沿用[根规则](../../../../AGENTS.md)和[工作流设计](../../../feat/sdlc-loop-foundation/20261223/workflow-design.md)的状态与事务约束。仅取代[原实施说明](../../../feat/sdlc-loop-foundation/20261223/implementation-instructions.md)中按组件新建 crate 的建议。一个不可发布的 Cargo 包提供一个程序。库目标使集成测试可以使用生产模块。版本号和对外协议保持基线口径。

参考 `sky0458/fin-repo` 的 `bond-allocation` 在 `0535d164` 的偏好保存流程。Resource 适配请求，Handler 显式协调多个领域，DomainModel 决定变更，Repository 保存事实。这里用 Rust 模块和具体类型表达同样的责任。只有跨适配器或需限制读写能力时才引入 trait。

| 修改目的 | 首先看的位置 | 职责 |
| --- | --- | --- |
| 改 MCP、HTTP、WS、CLI 或定时入口 | [controller](../../../../src/controller) | 解析、会话、传输预算、协议错误映射 |
| 改某个用例的执行顺序 | [service](../../../../src/service/mod.rs) | 显式组合领域能力，单领域用例允许简单委托 |
| 改可领取、可审核、可交付条件 | [domain](../../../../src/domain/mod.rs) | 业务决定、状态变更、原子命令与失败路径 |
| 改查询或落库方式 | [repository](../../../../src/repository/transaction) | 按业务拆分事务接口，统一连接、条件更新、行映射与提交 |
| 改 Git、证据或资源适配 | [manager](../../../../src/manager) | 观察外部系统并返回可核验事实 |
| 改对外字段 | [contracts](../../../../src/contracts) | 共享协议类型与错误。数据库行在 [records](../../../../src/repository/records.rs) 内维护 |

[组合根](../../../../src/bootstrap.rs)装配领域及服务。身份、项目、需求、运行、工作项、调度、执行、证据、审核、交付、决策、审计、观察和历史各有独立组件。共享的领取扫描位置与回收进度只注入调度域。

### 沿人工审核定位一次变更

1. [HTTP 入口](../../../../src/controller/workbench/human_review.rs)解析请求并把未领取、已撤权等用例结果映射成原有响应。
2. [ReviewService](../../../../src/service/review.rs)核实人工审核资格，领取 REVIEW 工作项，再重读当前执行。回执保持不可变，续约后的最新截止时间来自本次读取。
3. [租约规则](../../../../src/domain/execution/review_lease.rs)检查执行人、阶段、状态、fence 与时限。首屏证据读取失败时，已提交的租约保留，原键重试仍要通过这些检查。
4. [提交](../../../../src/domain/review/submit.rs)在写锁下复查候选和独立性。[评估规则](../../../../src/domain/review/assessment.rs)确定验收项覆盖、证据引用与可关闭的问题。MCP 提交共用这些规则，人工入口另验人工资格。

### 事务与外部效果

- [领取](../../../../src/domain/dispatch/claim.rs)预读后按有界游标扫描，写锁内复核并提交租约。需要工作树时，另开写事务，先取数据库写权限再取 Git 锁，准备前后复核。失败保留待清理状态。
- [主体停用](../../../../src/domain/identity.rs)根据仓储事实保护最后管理员和项目 OWNER。执行撤销、会话失效、审计及回执共用事务。独立的[身份管理命令](../../../../src/domain/identity/administration.rs)保留自己的[写事务](../../../../src/repository/identity/admin_write.rs)和秒级时钟。轮换失败回滚原密钥变更，回执只存可重放的脱敏字段。
- [外部交付](../../../../src/domain/delivery/external.rs)先独立提交已确认的外部操作和审计事实，后续校验失败仍能对账。禁止把整个过程合并到一个可回滚的数据库事务中。
- [工作项查询](../../../../src/domain/work/query.rs)按[页批量读事实](../../../../src/repository/transaction/page_facts.rs)，保留原始顺序和过滤后空页的继续游标。资格提示不能授权领取。

## 备选和代价

保留六包有普通构建时的依赖保护，但不能解决组件归属和同层隔离。每项业务各建包能加强物理隔离，却会持续增加清单、依赖与构建维护成本。仅搜索 import 速度快，但会错过别名、宏展开和方法调用。

因此单包构建之外，CI 运行[架构检查](../../../../scripts/architecture_gate.py)。它按 Cargo 实际解析的依赖和配置编译每一层，并分别编译每个 Service 和 Domain。检查过程中只提供允许的依赖和组件私有模块。新增独立组件时，层入口中让私有模块声明紧邻具名导出。领域通用规则使用私有导入。未分类、编译失败或检查未执行都会使门禁失败。生产构建和资格测试构建分别执行。

代价是额外编译时间。普通 Cargo 构建本身无法阻止所有越层引用。门禁也无法判断 SQL 中是否混入业务政策，或私有辅助函数是否已经变成另一套业务组件。事务接口按能力拆分，底层仍共享具体 SQLite 事务，因此领域内可见的方法范围仍需关注。引入第二种存储、出现真实绕行或检查耗时超出 CI 预算时，应重新评估事务抽象和编译门禁。

## 验证与边界

- 在 Linux、Rust stable 1.101.0 上，按 [README](../../../../README.md#developer-commands)运行格式、Clippy、测试和架构检查。格式和 Clippy 通过。默认与 qualification-fixtures 两套配置均通过实际模块编译。16 项[架构测试](../../../../scripts/test_architecture_gate.py)覆盖正常相邻依赖、跨域编排、嵌套模块、别名、重导出、宏、同层方法、基础设施互调及反向引用。
- 基线通过 71 个 Rust 测试，当前通过 73 个，无忽略项。原内存原型在仓库内没有生产调用方，十个用例迁到[持久化生命周期测试](../../../../tests/durable_requirement/lifecycle.rs)。正式 ID 由服务端生成，两个原先检查客户端 ID 为空或重复的测试改为检查外部引用。额外覆盖审核重放与稀疏游标，轮换场景增加失败回滚和原操作号重试。旧 crate 的 Rust 导入路径不再提供，仓库外私有消费者无法从本仓库核实。
- [集成验收](../../../../.github/workflows/integrated-qualification.yml)对隔离临时库运行真实 MCP、HTTP、工作台、并发过期、工作树和四个历史提交的迁移。历史二进制使用对应归档和独立构建目录，避免复用同名旧包的缓存。本地已验证 41 个 MCP 工具清单及 schema、工作台、原生 SQLite 和精确筛选的多仓库工作树用例。从 688a04f、520f7ab、9ba7014、d1311fd 四个提交的迁移均通过。原有迁移和前端源码保持不变。
- [观察器验收](../../../../.github/workflows/observation.yml)使用发布构建、Chromium 和一万行数据。20 个样本的热筛选 P95 为 47.1 ms，提交请求至可见 P95 为 113.6 ms，分别满足 100 ms 和 250 ms 原预算。分页检查另用 `python3 scripts/measure_read_keyset.py --rows 10000 --rounds 10 --binary <fixture程序>`，测试构建下 MCP 首页 P95 为 29.5 ms。无同条件对照，不推断加速比例。
- 本地验收只使用隔离环境和测试凭证。真实外部账户、部署环境和独立评审另行验收。合并前锁定待评审提交，按当前 CI 结果核对。
