# AI-native 统一 Agent：流程、授权与客户端契约

- 状态：实现候选，云端原生数据库、MCP/WS/HTTP、浏览器和完整本地门禁已实测通过；远端 CI 与正式部署仍待验收。未部署。
- 提出日期：2026-12-28。
- 取代基础设计中强制每一阶段配独立 Agent 及先验证后审查的默认设定，不取代其他身份、证据、数据库和交付约束。旧冻结运行仍按照其原工作流执行。

## 问题与决定

AI-native 的需求分析在平台外，需求一经明确批准再以独立版本进入平台。现有项目若把开发、验证和 Review 都视为必须由不同执行身份承担，个人项目即使有合格的通用 Agent 也可能在第二阶段失去领取资格。角色枚举和阶段枚举的机械一一对应，不能代表真实能力或业务授权。替代方案是维持旧流程并手工授予三角色，操作虽少改代码，却依然无法解决独立贡献者排除，以及每个项目重复设置的根因。直接移除 Review/Test 则会丢失实际验收和缺陷整改循环，不采用。

**新默认：** 需求分析 → Develop → Review → Test → Owner 交付。只有前三个执行阶段由 Agent 按阶段领取；平台不替用户分析需求或批准交付，也不自动启用定时任务。每阶段具备真实租约、结构化结论和证据；同一实际认证主体可以承担不同阶段，但不将它们合并成一次执行，也不得冒充不同身份。

## 角色与策略

| 实现协议角色 | 新流程用途 |
|---|---|
| `OWNER` | 显式业务决策、策略/成员管理、真实交付授权；不默认成为执行或证据核验身份。 |
| `EDITOR` / `DISPATCHER` | 需求版本与调度职责；不默认拥有开发、Review 或 Test 权限。 |
| `DEVELOPER`（通用 Agent） | 在新冻结及现行策略下，按真实成员关系和执行档案领取 Develop、Review、Test；无法越过技术能力、路径、资源和显式独立性限制。 |
| `REVIEWER` / `VALIDATOR` | 可选专职 Review / Test；仍保留明确的权限边界，不能因此领取 Develop。 |
| `VERIFIER` | 独立证据核验及受控的专用核验操作；授权不能替代可信来源。 |
| `READER` | 只读。 |

`human-review` 档案只参与 Review。项目成员关系、启用状态、真实认证主体、Access Key 权限上限、冻结和现行安全范围逐次校验。模型名、客户端显示名及自报能力都不是身份凭据，不得靠注册另一个名字制造独立性。

新建 `project_register` 或显式更新 `project_policy_update` 时，服务器把缺省或 null `workflow` 规范化为新默认 `{"independent_test":false}`。缺省 `review` 为单个批准者、`independent:false`、阻断 `BLOCKER`/`HIGH`；明示传入的独立性和批准数不被默认覆盖。示意仅展示相关字段，不是完整 policy 请求：

```json
{
  "workflow": {"independent_test": false},
  "review": {
    "min_distinct_approvals": 1,
    "blocking_severities": ["BLOCKER", "HIGH"],
    "independent": false
  }
}
```

- `review.independent:true`：审查人不能是当前或继承的开发贡献者；`min_distinct_approvals` 计不同、有效的真实审查主体，不按执行次数或模型名计数。独立 Review 与多个批准者是两个不同设置。
- `workflow.independent_test:true`：Test 执行者不能是当前或继承的开发贡献者，也不能是当前候选已经批准的 Review 主体。
- 冻结策略与现行策略的独立性取严格方；角色、技术范围和资源等实时安全限制同时满足。普通项目策略更新不得偷偷改变旧运行的冻结质量门禁。
- 技术能力标签仍限制实际任务技能，如 `rust`；新工作流不再让 `develop`/`review`/`validate`/`test` 这种阶段标记造成同一通用 Agent 的机械领取阻塞。旧运行仍使用原阶段能力规则。
- `validation.required` 保持非空，阻断严重度必须包含 `BLOCKER`，隔离 worktree、所有者交付授权保持强制。切勿通过放宽这些条件解决领取失败。

## MCP 客户端操作顺序

认证、HTTP、密钥生命周期见 [Access Key 接入说明](../../../access-keys.zh-CN.md)。先 `initialize`、`tools/list`，通过真实 schema 决定字段；不要照搬历史快照或猜测下一阶段。`co_partner_` 以下省略前缀的工具名均指真实 MCP 工具。调用命令使用同一意图的幂等键、真实项目 ID、完整候选 SHA、相应当前 revision 或 lease fence 字符串。

1. **需求分析及批准**：在平台外完成讨论。`requirement_create` / `requirement_update` 持久化草稿或新版本，真实获得批准后才 `requirement_activate`，锁定需求、验收项、Git base ref/SHA、策略及 DAG。需求 READY 不等于自动领取授权。
2. **Develop**：`work_item_claim`，使用返回的 assignment、隔离 worktree、真实 Git refs、lease/fence，保持 `execution_heartbeat`。做实际实现和开发阶段 TDD/CI；`execution_report` 成功时使用完整 `candidate_sha`，由可信 Git 核实祖先、允许路径、候选及执行。未确认的外部副作用先独立对账，不自行宣称执行完成。
3. **Review**：读取真实队列，重新 `work_item_claim` 领取 `REVIEW`。新流程允许默认同一真实 Agent 执行。对候选作真正代码审查，检查需求、实现、缺陷和现有开发阶段测试/CI 证据；在 `review_submit` 填准确 `target_sha`、`verdict` (`APPROVE` 或 `REQUEST_CHANGES`)、结构化 findings、验收逐项结论及证据引用。新流程 Review 必须真实逐项审查；可以引用已有且当前可信的证据，但不强制为将来的最终 Test 预先提供测试证据。旧流程批准前仍须具备可信证据。Review 已通过不等于最终 Test 或交付成功，不能因为后面有 Test 而假定测试已经通过。若需要修复，必须返回 Develop，形成真实新 epoch，再 Review、Test；不可在 Review/Test 偷换候选。
4. **Test**：重新领取 `VALIDATE`（协议名保留，UI 显示 Test）。针对 Review 通过的相同候选，真实执行要求的测试及验收，记录不可伪造的结果。使用 `evidence_add` 报告、受信 provider 核验并引用精确候选证据；以 `execution_report` 提交验证结果。失败不能冒充 PASS，出现新代码修复必须重新形成候选并重新审查和测试。
5. **Owner 交付**：子工作项和 anchor 的真实门禁通过后，Owner 才使用 `delivery_prepare` / `delivery_confirm` 对精确候选作真实授权和确认；`MANUAL_ACCEPT` 仅代表人工接受，不宣称 Git merge/release。其他允许的交付模式仍要求受信 Git/发布证据；外部有副作用的操作不由平台自动发起。只有整个运行满足冻结门禁后才是 DONE。

必须读取当前任务实际阶段和状态；历史旧运行可能仍为 `DEVELOP → VALIDATE → REVIEW → DELIVER`。空领取表示当前无合格任务或尚未满足门禁，不等于服务故障；观察接口的可领取提示不构成真实授权。

## 同一 Agent ≠ 自证可信

`evidence_add` 先持久化为 REPORTED。新流程下，获授权的通用或合格专职 Agent 可以**请求**受信 provider 对当前 Review/Test 的 TEST/CI/BUILD/ARTIFACT 执行核验（`evidence_verify` / `evidence_attest`，由服务端可信 manager 获取或校验真实外部记录）。它不能任意宣布自己的报告 VERIFIED，不能伪造 provider_subject/revision、证据内容、时间、候选或其他执行身份。服务端以真实凭据归因、校验当前项目、冻结/现行安全策略、候选 SHA/epoch、可信来源及最近结果，防止旧 PASS 覆盖最新 FAIL。附加的独立 VERIFIER、MANUAL_ATTEST、对账和人工交付仍按原权限及真实证据规则，不能使用 Agent 的自述代替。

## 历史冻结运行的显式迁移

旧存储中的 `workflow` 缺省或 null 是 legacy 标记。原有 `review.independent` 及批准数保留。新建/更新项目策略写入新字段；普通更新不会改写已有 run 的 policy_version/digest、阶段和历史。保留旧角色的现有授权即可继续旧流程；不应该直接取消、重做或抹除完成的阶段来“升级”。

仅 Owner 可以在现有 `co_partner_project_policy_update` 命令同时提交 `migrate_run`。示意（用 `project_get`/运行实际 revision、完整策略和实际 ID 替换占位符）：

```json
{
  "project_id": "<project UUID>",
  "idempotency_key": "<stable-key-for-this-intent>",
  "expected_revision": "<current project revision>",
  "policy": {"...": "以完整实际策略对象替换此示意"},
  "reason": "明确的迁移原因、保留或变更独立门禁的理由",
  "migrate_run": {
    "run_id": "<legacy run UUID>",
    "expected_run_revision": "<current run revision>"
  }
}
```

`policy` 应为实际冻结策略对象，仅按明确授权补充 `workflow` 或调整 Review 独立性/批准数，保留其余技术和业务门禁；同时核对整个项目现行策略不会因本次迁移被意外更改。默认取旧冻结与现行 Review 独立性 Boolean OR、批准人数更严格者。若确实要降低独立性/批准人数，需 Owner 明确选择、注明理由。没有完整冻结/现行策略或版本信息时停止而不盲写；发现策略冲突时应继续原冻结流程或先明确决策如何安全处理，不重新扩大现行安全范围。

服务端仅允许可迁移的 ACTIVE legacy run，且不能存在活动租约、未解决对账或打开的交付。已 DONE/CANCELLED 节点不改；尚未开发或待重试的开发节点保持原状态；已实际开发成功、后续 Review/Test 尚未产生真实 attempt 的 queued/retry-wait VALIDATE 节点可转 REVIEW。检查原开发 execution、候选 SHA/epoch 与当前状态，原真实证据、候选和历史原样保留。无法满足条件则拒绝，继续原冻结流程；不能以迁移丢弃失败事实。项目 CAS、运行 CAS、不可变策略版本、阶段变更和审计应同事务结算，并记录旧/新策略版本、摘要及真实转换项。新阶段以新版本/fence 防止旧租约或旧状态操作复活。

## 交付验收与限制

- 隔离真实 SQLite 旧库升级后账号/项目/需求/运行/审计/证据不丢失；验证默认通用 Agent 全链路、明确独立 Review/Test、多批准者、权限撤销、跨项目拒绝、候选改变、异常恢复、可信来源失败及迁移 CAS/不可迁移反例。
- Web 工作台真实显示阶段及旧流程提示、默认为通用 Agent，Migration 需要 Owner 明确确认、提交理由和完整版本信息；MCP `tools/list` 和实际服务契约必须一致。UI 单测与 synthetic Chromium 不能替代实际后端入口验收。
- 旧库策略数据不进行静默批量改写；升级回退必须保留一致的备份和当前授权/写入边界，禁止把生产数据库用于开发测试。
- 不引入新的自动执行、定时调度或外部自动 Git 合并/发布；无需引入新第三方服务。完整正式环境验收、CI 和生产切换须独立完成，不能以本记录声称已经部署。

### 当前独立门禁收紧

已测试但尚未交付的 AI-native anchor 在项目策略收紧后重新检查真实 Review 批准者和最终 Test 执行者。原审查不再满足要求时回到 REVIEW；审查仍有效但 Test 不够独立时回到 VALIDATE。同一候选 SHA/epoch、原执行/证据/审查记录均保留；已完成依赖节点与未知外部交付效果不改写。显式独立 Test 必须用当前 Test execution 绑定、租约开始后核验的真实 provider 证据；同一 provider subject 的 revision 需要超过该候选租约前已核验的水位，不能将此前 PASS 换一个主体再次提交。默认同 Agent 模式仍允许独立可信的同候选 CI/测试证据。

### 候选验收与回退

同一云端候选执行 Rust 75 项、Python 16 项、架构双配置真实编译、Clippy/format、SQLite 47 表及未改动升级链、前端 10 项与真实 Chromium，以及新旧 MCP、五种真实 AI-native 流程、DAG/资源、真实 60s 租约过期、交付与 Access Key/JWT。默认生产 Release 10,000 行 TLS/WSS 实测原门禁通过：热筛选 P95 48.2ms、提交至可见 P95 49.6ms、Rust HWM 175304 KiB。无新增依赖、SQL DDL 或历史迁移改动。现役数据库不可据此宣称已验收；新的策略 JSON 含 workflow 字段，旧二进制不认识此字段，已产生新版本策略或新运行后不得直接用旧程序处理。正式切换必须先验证停写的全库备份和恢复，并在没有业务写入时才允许原样回退，避免丢失新事实。
