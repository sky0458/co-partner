-- Co-Partner v1 SQLite physical design only — not an application migration.
-- Execute on a disposable database to validate structural constraints.
-- Application-managed timestamps are UTC epoch milliseconds. Canonical UUID/OID,
-- JSON shapes, string bounds and business transitions are validated by domains.
PRAGMA foreign_keys = ON;
BEGIN;

-- 字典：认证主体：由可信认证环境预配，不存储凭据或密码。
CREATE TABLE principals (
    -- 字典：id — 认证主体 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：issuer — 认证签发方的稳定标识；与 subject 组成真实身份。
    issuer TEXT NOT NULL,
    -- 字典：subject — 签发方内唯一主体标识。
    subject TEXT NOT NULL,
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('HUMAN','EXECUTOR','SCHEDULER','SYSTEM')),
    -- 字典：display_name — 便于人阅读的主体显示名称，不用作认证凭证。
    display_name TEXT NOT NULL,
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL CHECK (created_at_ms >= 0),
    UNIQUE (issuer,subject)
) STRICT;

-- 字典：执行器档案：登记已预配主体的引擎、能力和启用状态，不以模型标签证明身份。
CREATE TABLE executor_profiles (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT PRIMARY KEY REFERENCES principals(id),
    -- 字典：engine — 受信任登记或冻结的执行器引擎标签。
    engine TEXT NOT NULL,
    -- 字典：model_label — 模型描述标签，仅用于展示与审计，不能证明身份。
    model_label TEXT,
    -- 字典：capabilities_json — JSON 数组：经授权的执行能力标签。
    capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json) AND json_type(capabilities_json)='array'),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL
) STRICT;

-- 字典：项目：绑定单一代码仓库与目标引用，持有当前策略指针。
CREATE TABLE projects (
    -- 字典：id — 项目 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：slug — 项目唯一、人可读的 URL 友好短标识。
    slug TEXT NOT NULL UNIQUE,
    -- 字典：name — 项目显示名称。
    name TEXT NOT NULL,
    -- 字典：repository_url — 经允许的项目 Git 仓库 URL，注册后不可变。
    repository_url TEXT NOT NULL,
    -- 字典：target_ref — Git 完整目标引用，注册项目时确定；交付严格匹配。
    target_ref TEXT NOT NULL,
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    -- 字典：policy_version — 项目策略正整数版本；Run 指向冻结快照。
    policy_version INTEGER NOT NULL CHECK (policy_version >= 1),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    FOREIGN KEY (id,policy_version) REFERENCES project_policies(project_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;

-- 字典：项目成员角色：授权与撤销历史，禁止撤销最后 OWNER（领域规则）。
CREATE TABLE project_members (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：role — 角色分类，项目角色或任务角色；以所在表 CHECK 为准。
    role TEXT NOT NULL CHECK (role IN ('OWNER','EDITOR','DISPATCHER','DEVELOPER','VALIDATOR','REVIEWER','VERIFIER','READER')),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：revoked_at_ms — 成员撤权时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    revoked_at_ms INTEGER,
    PRIMARY KEY (project_id,principal_id,role)
) STRICT;
-- 字典：按主体查找未撤销的项目成员资格
CREATE INDEX ix_member_principal ON project_members(principal_id,project_id) WHERE revoked_at_ms IS NULL;

-- 字典：项目策略：不可变版本及内容摘要，Run 冻结使用指定版本。
CREATE TABLE project_policies (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：version — 所属聚合单调递增的正整数内容版本。
    version INTEGER NOT NULL CHECK (version >= 1),
    -- 字典：policy_json — 规范化 JSON 对象：执行、租约、验证、审查及交付策略；按版本冻结。
    policy_json TEXT NOT NULL CHECK (json_valid(policy_json) AND json_type(policy_json)='object'),
    -- 字典：digest — 策略规范 JSON 的 SHA-256 摘要（64 位十六进制字符）。
    digest TEXT NOT NULL CHECK (length(digest)=64),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,version)
) STRICT;

-- 字典：需求稳定标识：当前内容版本指针与乐观并发修订号。
CREATE TABLE requirements (
    -- 字典：id — 需求稳定标识 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：head_version — 当前需求内容版本号，必须引用真实不可变版本。
    head_version INTEGER NOT NULL CHECK (head_version >= 1),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,external_ref),
    FOREIGN KEY (project_id,id,head_version) REFERENCES requirement_versions(project_id,requirement_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;
-- 字典：项目需求按最近更新稳定分页
CREATE INDEX ix_requirements_project ON requirements(project_id,updated_at_ms DESC,id);

-- 字典：需求不可变内容版本：正文、验收条目、引用、优先级及作者。
CREATE TABLE requirement_versions (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 稳定需求 UUID，非内容版本或执行标识。
    requirement_id TEXT NOT NULL,
    -- 字典：version — 所属聚合单调递增的正整数内容版本。
    version INTEGER NOT NULL CHECK (version >= 1),
    -- 字典：title — 需求或任务标题，当作数据而非执行系统指令。
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    -- 字典：body_markdown — 冻结的标准 Markdown 需求正文。
    body_markdown TEXT NOT NULL,
    -- 字典：acceptance_json — JSON 数组：验收项稳定 ID 与业务描述。
    acceptance_json TEXT NOT NULL CHECK (json_valid(acceptance_json) AND json_type(acceptance_json)='array'),
    -- 字典：references_json — JSON 数组：有界授权引用 label/URI/可选 SHA-256，不自动访问。
    references_json TEXT NOT NULL CHECK (json_valid(references_json) AND json_type(references_json)='array'),
    -- 字典：priority — 调度优先级整数，0–100，大值优先。
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    -- 字典：content_sha256 — 该需求版本规范化业务内容的 SHA-256（64 位十六进制字符）。
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256)=64),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,requirement_id,version),
    FOREIGN KEY (project_id,requirement_id) REFERENCES requirements(project_id,id)
) STRICT;

-- 字典：运行轮次：冻结需求版本、策略及基准提交；一个需求至多一轮非终态。
CREATE TABLE requirement_runs (
    -- 字典：id — 运行轮次 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 稳定需求 UUID，非内容版本或执行标识。
    requirement_id TEXT NOT NULL,
    -- 字典：requirement_version — 运行冻结的需求内容版本号，正整数。
    requirement_version INTEGER NOT NULL,
    -- 字典：run_no — 同需求的运行轮次序号，正整数，保留历史。
    run_no INTEGER NOT NULL CHECK (run_no >= 1),
    -- 字典：policy_version — 项目策略正整数版本；Run 指向冻结快照。
    policy_version INTEGER NOT NULL,
    -- 字典：base_sha — 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。
    base_sha TEXT NOT NULL CHECK (length(base_sha) IN (40,64)),
    -- 字典：delivery_item_id — 该运行唯一交付 anchor 的工作项 UUID。
    delivery_item_id TEXT NOT NULL,
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('ACTIVE','PAUSED','CANCELLING','CANCELLED','DONE')),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：activated_by — 激活运行的授权主体 UUID。
    activated_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：rerun_from_id — 可选重运行来源：同需求最新已终止的 Run UUID。
    rerun_from_id TEXT,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,requirement_id,id),
    UNIQUE (project_id,requirement_id,run_no),
    FOREIGN KEY (project_id,requirement_id,requirement_version) REFERENCES requirement_versions(project_id,requirement_id,version),
    FOREIGN KEY (project_id,policy_version) REFERENCES project_policies(project_id,version),
    FOREIGN KEY (project_id,requirement_id,rerun_from_id) REFERENCES requirement_runs(project_id,requirement_id,id),
    FOREIGN KEY (project_id,id,delivery_item_id) REFERENCES work_items(project_id,run_id,id) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
-- 字典：同一需求最多一个非终态运行
CREATE UNIQUE INDEX uq_active_requirement_run ON requirement_runs(project_id,requirement_id) WHERE state IN ('ACTIVE','PAUSED','CANCELLING');
-- 字典：项目运行状态及时间分页
CREATE INDEX ix_run_project_state ON requirement_runs(project_id,state,created_at_ms,id);

-- 字典：计划节点：冻结 DAG 的执行粒度，阶段和运行状态独立维护。
CREATE TABLE work_items (
    -- 字典：id — 计划节点 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：plan_key — 冻结计划内唯一节点键，对依赖输入进行稳定映射。
    plan_key TEXT NOT NULL,
    -- 字典：role — 角色分类，项目角色或任务角色；以所在表 CHECK 为准。
    role TEXT NOT NULL CHECK (role IN ('CHANGE','ANCHOR')),
    -- 字典：title — 需求或任务标题，当作数据而非执行系统指令。
    title TEXT NOT NULL,
    -- 字典：instructions — 冻结的节点工程指令，属不可信业务数据。
    instructions TEXT NOT NULL,
    -- 字典：criterion_ids_json — JSON 数组：该节点负责的冻结验收条目 ID。
    criterion_ids_json TEXT NOT NULL CHECK (json_valid(criterion_ids_json) AND json_type(criterion_ids_json)='array'),
    -- 字典：allowed_paths_json — JSON 数组：节点授权的规范仓库相对路径范围。
    allowed_paths_json TEXT NOT NULL CHECK (json_valid(allowed_paths_json) AND json_type(allowed_paths_json)='array'),
    -- 字典：required_capabilities_json — JSON 数组：领取节点所需的登记能力。
    required_capabilities_json TEXT NOT NULL CHECK (json_valid(required_capabilities_json) AND json_type(required_capabilities_json)='array'),
    -- 字典：resource_keys_json — JSON 数组：经过规范化的排他资源键，非任意客户端授权。
    resource_keys_json TEXT NOT NULL CHECK (json_valid(resource_keys_json) AND json_type(resource_keys_json)='array'),
    -- 字典：priority — 调度优先级整数，0–100，大值优先。
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    -- 字典：phase — 工作阶段（开发、验证、审查、交付），独立于状态。
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW','DELIVER')),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('QUEUED','RUNNING','RETRY_WAIT','PAUSED','BLOCKED','NEEDS_INPUT','APPROVED','CANCELLED','DONE')),
    -- 字典：block_reason — 阻塞原因编码/描述，说明需要决策、对账或其他合法前置条件。
    block_reason TEXT,
    -- 字典：paused_from — 暂停前状态，恢复时只允许回到合法状态。
    paused_from TEXT CHECK (paused_from IN ('QUEUED','RETRY_WAIT','BLOCKED')),
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL DEFAULT 0 CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：fence_seq — 工作项单调递增栅栏序号，授予执行时原子增加。
    fence_seq INTEGER NOT NULL DEFAULT 0 CHECK (fence_seq >= 0),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：available_at_ms — 任务最早可领取时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    available_at_ms INTEGER NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,run_id,id),
    UNIQUE (project_id,run_id,plan_key),
    FOREIGN KEY (project_id,run_id) REFERENCES requirement_runs(project_id,id),
    FOREIGN KEY (project_id,id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK ((state='PAUSED') = (paused_from IS NOT NULL)),
    CHECK (phase<>'DELIVER' OR role='ANCHOR'),
    CHECK (state<>'APPROVED' OR (phase='DELIVER' AND role='ANCHOR')),
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
-- 字典：每轮运行最多一个交付 anchor
CREATE UNIQUE INDEX uq_single_anchor ON work_items(project_id,run_id) WHERE role='ANCHOR';
-- 字典：领取候选的阶段、优先级、可用时间及 ID 顺序
CREATE INDEX ix_claim_queue ON work_items(project_id,phase,priority DESC,available_at_ms,created_at_ms,id)
    WHERE state IN ('QUEUED','RETRY_WAIT');
-- 字典：按运行与状态读取工作项
CREATE INDEX ix_item_run_state ON work_items(project_id,run_id,state,id);

-- 字典：任务依赖边：同一运行内前置节点关系；无环及 anchor 可达性由领域校验。
CREATE TABLE work_item_dependencies (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：depends_on_id — 本节点前置依赖的工作项 UUID；禁止自依赖和跨 Run。
    depends_on_id TEXT NOT NULL,
    PRIMARY KEY (project_id,run_id,work_item_id,depends_on_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,run_id,depends_on_id) REFERENCES work_items(project_id,run_id,id),
    CHECK (work_item_id <> depends_on_id)
) STRICT;
-- 字典：反向查找依赖该项的节点
CREATE INDEX ix_dependency_reverse ON work_item_dependencies(project_id,run_id,depends_on_id,work_item_id);

-- 字典：独立执行尝试：租约、隔离引用、fence 和外部对账记录。
CREATE TABLE executions (
    -- 字典：id — 独立执行尝试 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：phase — 工作阶段（开发、验证、审查、交付），独立于状态。
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW')),
    -- 字典：attempt_no — 同工作项同阶段单调递增尝试序号，开发轮次变化也不重置。
    attempt_no INTEGER NOT NULL CHECK (attempt_no >= 1),
    -- 字典：fence — 该次执行的栅栏令牌，旧执行不能使用过期或被撤销的令牌写入。
    fence INTEGER NOT NULL CHECK (fence >= 1),
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：engine — 受信任登记或冻结的执行器引擎标签。
    engine TEXT,
    -- 字典：model_label — 模型描述标签，仅用于展示与审计，不能证明身份。
    model_label TEXT,
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('LEASED','RUNNING','SUCCEEDED','FAILED','BLOCKED','NEEDS_INPUT','ABORTED','EXPIRED','REVOKED')),
    -- 字典：lease_duration_ms — 租约有效时长，单位毫秒，自项目策略取得。
    lease_duration_ms INTEGER NOT NULL CHECK (lease_duration_ms > 0),
    -- 字典：leased_at_ms — 租约授予时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    leased_at_ms INTEGER NOT NULL,
    -- 字典：lease_expires_at_ms — 租约到期时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    lease_expires_at_ms INTEGER NOT NULL,
    -- 字典：hard_deadline_ms — 执行不可延长的硬截止时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    hard_deadline_ms INTEGER NOT NULL,
    -- 字典：heartbeat_seq — 执行心跳严格递增序号，初始为 0。
    heartbeat_seq INTEGER NOT NULL DEFAULT 0 CHECK (heartbeat_seq >= 0),
    -- 字典：last_heartbeat_at_ms — 最后一次成功续租时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    last_heartbeat_at_ms INTEGER,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：work_ref — 由服务端分配的本次执行唯一隔离 Git 引用。
    work_ref TEXT NOT NULL,
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：outcome_code — 结构化执行结论/失败分类，不以任意字符串改变工作流。
    outcome_code TEXT,
    -- 字典：summary — 有界执行或审查摘要，不保存凭据及大段敏感日志。
    summary TEXT,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    -- 字典：reconciliation_state — 失效执行的外部副作用核对状态。
    reconciliation_state TEXT NOT NULL DEFAULT 'NOT_REQUIRED' CHECK (reconciliation_state IN ('NOT_REQUIRED','PENDING','RESOLVED')),
    -- 字典：reconciliation_outcome — 可信证据确认的外部结果；UNKNOWN 不能释放资源或当作成功。
    reconciliation_outcome TEXT CHECK (reconciliation_outcome IN ('STOPPED','NO_EFFECT','EFFECT_OBSERVED','UNKNOWN')),
    -- 字典：reconciled_by — 完成外部副作用核对的授权主体 UUID。
    reconciled_by TEXT REFERENCES principals(id),
    -- 字典：reconciled_at_ms — 完成外部对账时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    reconciled_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,work_item_id,phase,attempt_no),
    UNIQUE (project_id,work_item_id,fence),
    UNIQUE (project_id,work_ref),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (lease_expires_at_ms > leased_at_ms AND lease_expires_at_ms <= hard_deadline_ms),
    CHECK ((state IN ('LEASED','RUNNING')) = (ended_at_ms IS NULL))
) STRICT;
-- 字典：每个工作项最多一个有效执行
CREATE UNIQUE INDEX uq_live_attempt ON executions(project_id,work_item_id) WHERE state IN ('LEASED','RUNNING');
-- 字典：扫描到期活跃执行
CREATE INDEX ix_execution_expiry ON executions(lease_expires_at_ms,id) WHERE state IN ('LEASED','RUNNING');
-- 字典：按项目和执行主体查询状态历史
CREATE INDEX ix_exec_project_actor ON executions(project_id,principal_id,state,leased_at_ms);
-- 字典：扫描等待外部对账的执行
CREATE INDEX ix_exec_reconcile ON executions(project_id,reconciliation_state,ended_at_ms) WHERE reconciliation_state='PENDING';

-- 字典：候选提交：每次开发成功形成不可变 epoch 和精确提交，累计贡献者由历史候选及依赖候选递归追溯。
CREATE TABLE candidates (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：epoch — 工作项不可变候选轮次，正整数。
    epoch INTEGER NOT NULL CHECK (epoch > 0),
    -- 字典：sha — 不可变候选 Git 完整对象 ID（40/64 位）。
    sha TEXT NOT NULL CHECK (length(sha) IN (40,64)),
    -- 字典：development_execution_id — 生成该候选的开发执行 UUID。
    development_execution_id TEXT NOT NULL,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,work_item_id,epoch),
    UNIQUE (project_id,work_item_id,epoch,sha),
    UNIQUE (project_id,development_execution_id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,development_execution_id) REFERENCES executions(project_id,work_item_id,id)
) STRICT;

-- 字典：独占资源占用：旧执行失效后仍占用，直到证据确认安全释放；使用全局规范资源键。
CREATE TABLE resource_reservations (
    -- 字典：id — 独占资源占用 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：resource_key — 全局规范排他资源标识；项目私有键含项目命名空间，共享部署目标使用相同规范键。
    resource_key TEXT NOT NULL,
    -- 字典：reserved_at_ms — 资源占用开始时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    reserved_at_ms INTEGER NOT NULL,
    -- 字典：released_at_ms — 确认资源可安全释放时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    released_at_ms INTEGER,
    -- 字典：release_reason — 通过对账确认安全释放的原因。
    release_reason TEXT,
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    UNIQUE (project_id,execution_id,resource_key)
) STRICT;
-- 字典：全局相同资源键同时最多一条未释放预约
CREATE UNIQUE INDEX uq_active_resource ON resource_reservations(resource_key) WHERE released_at_ms IS NULL;

-- 字典：工程证据：绑定候选 epoch/SHA、来源及独立核验，不以客户端时间判断可信证据新旧。
CREATE TABLE evidence (
    -- 字典：id — 工程证据 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('COMMIT','TEST','CI','LOG','BUILD','ARTIFACT','RECONCILIATION','DELIVERY')),
    -- 字典：source — 证据真实来源类别/标识，只有受信任核验允许通过门禁。
    source TEXT NOT NULL,
    -- 字典：check_key — 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。
    check_key TEXT,
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：uri — 有界且受授权的证据引用 URI；绝不自动任意下载。
    uri TEXT,
    -- 字典：sha256 — 证据对象内容 SHA-256（64 位十六进制字符）。
    sha256 TEXT CHECK (length(sha256)=64),
    -- 字典：conclusion — 工程证据结论，不表示自身已经独立核验。
    conclusion TEXT NOT NULL CHECK (conclusion IN ('PASS','FAIL','UNKNOWN','INFO')),
    -- 字典：metadata_json — 有界脱敏 JSON 对象：可附可信来源相关结构信息，不藏关键业务状态。
    metadata_json TEXT NOT NULL CHECK (json_valid(metadata_json) AND json_type(metadata_json)='object'),
    -- 字典：verification — 证据来源核验状态，门禁只接纳合规已核验结果。
    verification TEXT NOT NULL CHECK (verification IN ('REPORTED','VERIFIED','REJECTED')),
    -- 字典：source_check_ref — 可信系统/独立验证者核验凭证引用。
    source_check_ref TEXT,
    -- 字典：provider_subject — 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。
    provider_subject TEXT,
    -- 字典：provider_revision — 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。
    provider_revision INTEGER CHECK (provider_revision >= 0),
    -- 字典：verified_by — 来源核验的真实授权主体 UUID。
    verified_by TEXT REFERENCES principals(id),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (kind IN ('LOG','RECONCILIATION') OR candidate_sha IS NOT NULL),
    CHECK (verification='REPORTED' OR (verified_by IS NOT NULL AND verified_at_ms IS NOT NULL AND source_check_ref IS NOT NULL)),
    CHECK ((provider_subject IS NULL) = (provider_revision IS NULL))
) STRICT;
-- 字典：寻找精确候选、门禁来源及可信版本的证据
CREATE INDEX ix_evidence_gate ON evidence(project_id,work_item_id,candidate_epoch,candidate_sha,kind,check_key,verification,provider_subject,provider_revision,id);
-- 字典：按执行查询证据历史
CREATE INDEX ix_evidence_execution ON evidence(project_id,execution_id,created_at_ms,id);

-- 字典：独立审查记录：绑定候选 SHA、审查人、结论和验收逐项证据。
CREATE TABLE reviews (
    -- 字典：id — 独立审查记录 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：target_sha — 审查绑定的精确候选 Git SHA，不接受短 SHA。
    target_sha TEXT NOT NULL CHECK (length(target_sha) IN (40,64)),
    -- 字典：reviewer_id — 实际独立审查主体 UUID，不可为当前或继承贡献者。
    reviewer_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：verdict — 审查结论：批准或请求修改。
    verdict TEXT NOT NULL CHECK (verdict IN ('APPROVE','REQUEST_CHANGES')),
    -- 字典：summary — 有界执行或审查摘要，不保存凭据及大段敏感日志。
    summary TEXT NOT NULL,
    -- 字典：criterion_results_json — JSON 数组：验收 ID、结论与证据 ID；必须覆盖责任范围。
    criterion_results_json TEXT NOT NULL CHECK (json_valid(criterion_results_json) AND json_type(criterion_results_json)='array'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,target_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha)
) STRICT;
-- 字典：按候选和独立审查主体筛查结论
CREATE INDEX ix_review_gate ON reviews(project_id,work_item_id,candidate_epoch,target_sha,reviewer_id,verdict);

-- 字典：审查缺陷：稳定指纹、级别及独立复审关闭凭证。
CREATE TABLE findings (
    -- 字典：id — 审查缺陷 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：origin_review_id — 首次报告该缺陷的 Review UUID。
    origin_review_id TEXT NOT NULL,
    -- 字典：severity — 缺陷严重程度；阻断级别由冻结策略决定。
    severity TEXT NOT NULL CHECK (severity IN ('BLOCKER','HIGH','MEDIUM','LOW','INFO')),
    -- 字典：fingerprint — 稳定缺陷指纹，同任务未关闭相同指纹不可重复。
    fingerprint TEXT NOT NULL,
    -- 字典：location — 可定位的代码路径/行号等缺陷位置，可为空。
    location TEXT,
    -- 字典：description — 缺陷业务描述及影响，有界文本。
    description TEXT NOT NULL,
    -- 字典：reproduction — 缺陷复现条件或步骤，有界文本。
    reproduction TEXT,
    -- 字典：status — 缺陷是否待关闭或独立复审已关闭。
    status TEXT NOT NULL CHECK (status IN ('OPEN','RESOLVED')),
    -- 字典：resolution_review_id — 确认修复的独立复审 UUID。
    resolution_review_id TEXT,
    -- 字典：resolution_sha — 独立复审验证通过的修复候选完整 Git SHA。
    resolution_sha TEXT CHECK (length(resolution_sha) IN (40,64)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：resolved_at_ms — 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    resolved_at_ms INTEGER,
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,origin_review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,resolution_review_id) REFERENCES reviews(project_id,work_item_id,id),
    CHECK ((status='RESOLVED' AND resolution_review_id IS NOT NULL AND resolution_sha IS NOT NULL AND resolved_at_ms IS NOT NULL)
        OR (status='OPEN' AND resolution_review_id IS NULL AND resolution_sha IS NULL AND resolved_at_ms IS NULL))
) STRICT;
-- 字典：同一工作项相同缺陷指纹只能有一个未关闭项
CREATE UNIQUE INDEX uq_open_finding ON findings(project_id,work_item_id,fingerprint) WHERE status='OPEN';
-- 字典：按工作项、状态、严重度筛选缺陷
CREATE INDEX ix_finding_status ON findings(project_id,work_item_id,status,severity,id);

-- 字典：审查与缺陷关系：本次报告或关闭哪条缺陷，保留重复报告历史。
CREATE TABLE review_finding_links (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：review_id — 关联审查 UUID。
    review_id TEXT NOT NULL,
    -- 字典：finding_id — 关联缺陷 UUID。
    finding_id TEXT NOT NULL,
    -- 字典：relation — 审查报告或确认解决该缺陷的关系类别。
    relation TEXT NOT NULL CHECK (relation IN ('REPORTED','RESOLVED')),
    PRIMARY KEY (project_id,review_id,finding_id,relation),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,finding_id) REFERENCES findings(project_id,work_item_id,id)
) STRICT;

-- 字典：审查证据关系：本次审查引用的同项目、同任务证据。
CREATE TABLE review_evidence (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：review_id — 关联审查 UUID。
    review_id TEXT NOT NULL,
    -- 字典：evidence_id — 关联工程证据 UUID。
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,review_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;

-- 字典：人工决策：执行期间需要用户回答的结构化问题及结论。
CREATE TABLE decisions (
    -- 字典：id — 人工决策 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：question — 需要人工决策的具体问题。
    question TEXT NOT NULL,
    -- 字典：options_json — JSON 数组：可选择的稳定 option ID 和中文标签/展示名称。
    options_json TEXT NOT NULL CHECK (json_valid(options_json) AND json_type(options_json)='array'),
    -- 字典：allow_free_text — 是否允许自由回答，0=不允许、1=允许。
    allow_free_text INTEGER NOT NULL CHECK (allow_free_text IN (0,1)),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('OPEN','RESOLVED','CANCELLED')),
    -- 字典：response_json — 结构化决策回答，选项与自由文本二选一。
    response_json TEXT CHECK (json_valid(response_json)),
    -- 字典：requested_by — 发起人工决策的真实主体 UUID。
    requested_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：resolved_by — 作出决策的授权主体 UUID。
    resolved_by TEXT REFERENCES principals(id),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：resolved_at_ms — 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    resolved_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    CHECK (state<>'RESOLVED' OR (response_json IS NOT NULL AND resolved_by IS NOT NULL AND resolved_at_ms IS NOT NULL))
) STRICT;
-- 字典：同一工作项最多一个开放人工决策
CREATE UNIQUE INDEX uq_open_decision ON decisions(project_id,work_item_id) WHERE state='OPEN';
-- 字典：按运行和决策状态分页
CREATE INDEX ix_decision_run ON decisions(project_id,run_id,state,created_at_ms,id);

-- 字典：交付意图与确认：仅唯一 anchor，授权冻结目标提交，确认前重核最新门禁。
CREATE TABLE deliveries (
    -- 字典：id — 交付意图与确认 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT NOT NULL CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：target_ref — Git 完整目标引用，注册项目时确定；交付严格匹配。
    target_ref TEXT NOT NULL,
    -- 字典：expected_target_sha — 授权时预期目标 Git 引用的完整 SHA，后续重核 CAS 条件。
    expected_target_sha TEXT NOT NULL CHECK (length(expected_target_sha) IN (40,64)),
    -- 字典：mode — 交付方式，人工认可、可信合并或可信发布；区别于实际结果。
    mode TEXT NOT NULL CHECK (mode IN ('MANUAL_ACCEPT','VERIFIED_MERGE','VERIFIED_RELEASE')),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN','ACCEPTED','FAILED','CANCELLED')),
    -- 字典：authorized_by — 显式授权交付的真实 OWNER UUID。
    authorized_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：confirmed_by — 根据可信结果完成合法确认的主体 UUID。
    confirmed_by TEXT REFERENCES principals(id),
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：observed_sha — 可信目标系统实际观测的完整 SHA；不等同候选已验收。
    observed_sha TEXT CHECK (length(observed_sha) IN (40,64)),
    -- 字典：reason — 授权、失败或其他操作原因，结构化记录事实。
    reason TEXT NOT NULL,
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((state IN ('ACCEPTED','FAILED','CANCELLED')) = (ended_at_ms IS NOT NULL)),
    CHECK (state<>'ACCEPTED' OR confirmed_by IS NOT NULL)
) STRICT;
-- 字典：同一运行最多一个未穷尽交付意图
CREATE UNIQUE INDEX uq_open_delivery ON deliveries(project_id,run_id) WHERE state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN');
-- 字典：同一运行最多一次确认验收交付
CREATE UNIQUE INDEX uq_accepted_delivery ON deliveries(project_id,run_id) WHERE state='ACCEPTED';

-- 字典：交付证据关系：证明实际交付结果及其来源。
CREATE TABLE delivery_evidence (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：delivery_id — 关联交付意图 UUID。
    delivery_id TEXT NOT NULL,
    -- 字典：evidence_id — 关联工程证据 UUID。
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,delivery_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,delivery_id) REFERENCES deliveries(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;

-- 字典：外部副作用意图：记录操作唯一键、状态与远端结果，未知结果必须对账。
CREATE TABLE external_operations (
    -- 字典：id — 外部副作用意图 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT,
    -- 字典：delivery_id — 关联交付意图 UUID。
    delivery_id TEXT,
    -- 字典：operation_kind — 外部副作用操作分类，必须来自受控适配器。
    operation_kind TEXT NOT NULL,
    -- 字典：operation_key — 持久且唯一的外部幂等操作键。
    operation_key TEXT NOT NULL,
    -- 字典：input_digest — 规范操作参数 SHA-256 摘要（64 位十六进制字符）。
    input_digest TEXT NOT NULL CHECK (length(input_digest)=64),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('INTENDED','SENT','SUCCEEDED','FAILED','UNKNOWN','CANCELLED')),
    -- 字典：provider_ref — 外部系统返回的稳定操作引用，用于对账。
    provider_ref TEXT,
    -- 字典：outcome_summary — 有界远端结果摘要，未知时不得推认为成功。
    outcome_summary TEXT,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,operation_key),
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    FOREIGN KEY (project_id,delivery_id) REFERENCES deliveries(project_id,id),
    CHECK ((execution_id IS NOT NULL) <> (delivery_id IS NOT NULL))
) STRICT;
-- 字典：扫描待发送/已发送/结果未知的远端操作
CREATE INDEX ix_external_reconcile ON external_operations(project_id,state,updated_at_ms,id) WHERE state IN ('INTENDED','SENT','UNKNOWN');

-- 字典：幂等回执：同主体、作用域、工具、键与参数摘要绑定原始成功响应。
CREATE TABLE idempotency_receipts (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：scope_key — 幂等作用域；GLOBAL 或实际 project_id。
    scope_key TEXT NOT NULL,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT REFERENCES projects(id),
    -- 字典：tool_name — 稳定 MCP 工具名称，不接受任意 SQL/状态指令。
    tool_name TEXT NOT NULL,
    -- 字典：idempotency_key — 同一次业务意图的客户端幂等键；重试使用同值。
    idempotency_key TEXT NOT NULL,
    -- 字典：request_sha256 — 规范业务请求参数 SHA-256，不含传输 ID 与易变时刻。
    request_sha256 TEXT NOT NULL CHECK (length(request_sha256)=64),
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK (json_valid(result_json) AND json_type(result_json)='object'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：purge_after_ms — 幂等回执允许清理时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    purge_after_ms INTEGER,
    PRIMARY KEY (principal_id,scope_key,tool_name,idempotency_key),
    CHECK ((project_id IS NULL AND scope_key='GLOBAL') OR (project_id IS NOT NULL AND scope_key=project_id))
) STRICT;
-- 字典：枚举可到期幂等回执
CREATE INDEX ix_receipt_purge ON idempotency_receipts(purge_after_ms) WHERE purge_after_ms IS NOT NULL;

-- 字典：追加审计事件：记录事实与脱敏元数据，不作为事件溯源状态表。
CREATE TABLE audit_events (
    -- 字典：seq — 审计全局自增序号，用于不透明分页和增量读取。
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT REFERENCES projects(id),
    -- 字典：aggregate_type — 事件所属业务聚合类别。
    aggregate_type TEXT NOT NULL,
    -- 字典：aggregate_id — 事件关联聚合标识。
    aggregate_id TEXT NOT NULL,
    -- 字典：event_type — 发生的明确业务事实类型。
    event_type TEXT NOT NULL,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_id — 服务端生成的相关请求标识，便于链路诊断。
    request_id TEXT NOT NULL,
    -- 字典：payload_json — 脱敏审计事件 JSON 对象，不包含密钥、完整敏感正文。
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json) AND json_type(payload_json)='object'),
    -- 字典：occurred_at_ms — 审计事实发生时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    occurred_at_ms INTEGER NOT NULL
) STRICT;
-- 字典：按项目全局序号增量审计
CREATE INDEX ix_audit_project_seq ON audit_events(project_id,seq);
-- 字典：按聚合读取其审计历史
CREATE INDEX ix_audit_aggregate ON audit_events(project_id,aggregate_type,aggregate_id,seq);

COMMIT;

-- 运行基准可信 Git 证明。未存在证明的 Run 一律不能发放执行授权。
-- 字典：运行基准证明：可信 Git manager 实际核验的仓库基准及当时目标提交；每次领取重新核验。
CREATE TABLE run_base_proofs (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：base_sha — 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。
    base_sha TEXT NOT NULL CHECK (length(base_sha) IN (40,64)),
    -- 字典：observed_target_sha — 可信 manager 核验时观察到的完整目标引用提交 OID。
    observed_target_sha TEXT NOT NULL CHECK (length(observed_target_sha) IN (40,64)),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,run_id),
    FOREIGN KEY (project_id,run_id) REFERENCES requirement_runs(project_id,id),
    CHECK (length(base_sha)=length(observed_target_sha))
) STRICT;

-- 独立权威提供方最新观察水位；即使尚无客户端 evidence 也不能丢失已观察的新失败。
-- 字典：证据提供方水位：按候选及检查来源持久化独立可信最新版本，旧结果不得覆盖新失败。
CREATE TABLE evidence_provider_heads (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT NOT NULL CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('COMMIT','TEST','CI','BUILD','ARTIFACT')),
    -- 字典：source — 证据真实来源类别/标识，只有受信任核验允许通过门禁。
    source TEXT NOT NULL,
    -- 字典：check_key — 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。
    check_key TEXT NOT NULL,
    -- 字典：provider_subject — 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。
    provider_subject TEXT NOT NULL,
    -- 字典：provider_revision — 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。
    provider_revision INTEGER NOT NULL CHECK (provider_revision > 0),
    -- 字典：conclusion — 工程证据结论，不表示自身已经独立核验。
    conclusion TEXT NOT NULL CHECK (conclusion IN ('PASS','FAIL','UNKNOWN','INFO','CONFLICT')),
    -- 字典：sha256 — 证据对象内容 SHA-256（64 位十六进制字符）。
    sha256 TEXT CHECK (length(sha256)=64),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER NOT NULL,
    PRIMARY KEY(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject),
    FOREIGN KEY(project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha)
) STRICT;
-- 字典：服务端分页签名配置：单实例本地私有数据库仅保存不可公开的游标签名密钥。
CREATE TABLE cursor_signing (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：signing_key — 32 字节高熵服务端 HMAC 密钥；启动时由系统随机源生成，禁止 API 暴露。
    signing_key BLOB NOT NULL CHECK(length(signing_key)=32)
) STRICT;
-- 字典：项目全局稳定创建时间与标识分页
CREATE INDEX ix_project_page ON projects(created_at_ms,id);
-- 字典：认证主体创建时间与标识分页
CREATE INDEX ix_principal_page ON principals(created_at_ms,id);
-- 字典：需求按项目与创建时间稳定分页
CREATE INDEX ix_requirement_page ON requirements(project_id,created_at_ms,id);
-- 字典：工作项按项目与创建时间稳定分页
CREATE INDEX ix_work_page ON work_items(project_id,created_at_ms,id);
-- 字典：执行记录按项目修订租约授予时间及标识分页
CREATE INDEX ix_execution_page ON executions(project_id,leased_at_ms,id);
-- 字典：任务最近执行按租约时间及栅栏顺序读取
CREATE INDEX ix_execution_latest ON executions(project_id,work_item_id,leased_at_ms DESC,fence DESC);
-- 字典：证据按项目创建时间与标识分页
CREATE INDEX ix_evidence_page ON evidence(project_id,created_at_ms,id);
-- 字典：审查按项目创建时间与标识分页
CREATE INDEX ix_review_page ON reviews(project_id,created_at_ms,id);
-- 字典：缺陷按项目创建时间与标识分页
CREATE INDEX ix_finding_page ON findings(project_id,created_at_ms,id);
-- 字典：决策按项目创建时间与标识分页
CREATE INDEX ix_decision_page ON decisions(project_id,created_at_ms,id);
-- 字典：交付按项目、运行、创建时间与标识分页
CREATE INDEX ix_delivery_page ON deliveries(project_id,run_id,created_at_ms,id);

-- 外部提供方事实全局唯一绑定交付意图；历史事实不允许被另一个项目或授权重复认领。
-- 字典：全局唯一外部交付事实引用，禁止同一提供方实际操作跨交付意图重复认领
CREATE UNIQUE INDEX uq_external_delivery_provider_ref ON external_operations(provider_ref) WHERE delivery_id IS NOT NULL AND provider_ref IS NOT NULL;
-- 字典：全局共享资源注册配置代际及规范摘要；所有数据库事务比对启动配置，旧实例不得继续授权。
CREATE TABLE resource_registry (
    -- 字典：singleton — 固定单例1；约束整库仅有一个当前受信配置代际。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：generation — 受信部署配置代际，正整数且严格单调逐代CAS。
    generation INTEGER NOT NULL CHECK(generation>0),
    -- 字典：registry_digest — 规范全局资源注册及项目授权列表SHA256摘要，64位小写十六进制。
    registry_digest TEXT NOT NULL CHECK(length(registry_digest)=64),
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL
) STRICT;

-- 可空的冻结阶段能力矩阵；旧行 NULL，保留其每阶段共用能力的语义。
ALTER TABLE work_items ADD COLUMN phase_required_capabilities_json TEXT
    CHECK (phase_required_capabilities_json IS NULL OR
      (json_valid(phase_required_capabilities_json) AND json_type(phase_required_capabilities_json)='object'));

-- 不回填历史快照；旧版本与活跃运行保持原项目基线。快照创建后业务入口不可修改。
ALTER TABLE requirement_versions ADD COLUMN repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object'));
ALTER TABLE requirement_runs ADD COLUMN repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object'));

-- 工作区生命周期和实际路径只记录新绑定的执行，历史记录原样保留。
ALTER TABLE executions ADD COLUMN workspace_phase TEXT CHECK(workspace_phase IS NULL OR workspace_phase IN ('PENDING','ACTIVE','RETIRED','RETAINED'));
ALTER TABLE executions ADD COLUMN workspace_path TEXT;
-- 字典：按工作区状态、执行状态定位需要安全回收的执行，避免扫描历史。
CREATE INDEX idx_execution_worktree_retirement ON executions(workspace_phase,state,id) WHERE workspace_phase IN ('PENDING','ACTIVE');

-- 有限重试只针对已结束执行上的临时故障；未知身份、脏工作区绝不删除。
ALTER TABLE executions ADD COLUMN workspace_cleanup_attempts INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_attempts BETWEEN 0 AND 6);
ALTER TABLE executions ADD COLUMN workspace_cleanup_after_ms INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_after_ms>=0);
-- 字典：按退避截止时刻索引已结束执行的待清理工作区，公平分页，不扫描活跃租约
CREATE INDEX idx_execution_worktree_next_cleanup ON executions(workspace_cleanup_after_ms,id)
    WHERE workspace_phase IN ('PENDING','ACTIVE') AND state NOT IN ('LEASED','RUNNING');

-- Native first-party OAuth 2.1 authorization server, separated from legacy principal credentials.
-- 字典：原生OAuth：唯一固定签发方（singleton 固定1，原生使用不透明令牌摘要，不保存签名密钥）。
CREATE TABLE oauth_configuration (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：issuer — 认证签发方的稳定标识；与 subject 组成真实身份。
    issuer TEXT NOT NULL UNIQUE
) STRICT;
-- 字典：原生OAuth：真人登录名及Argon2id口令摘要，独立角色绑定。
CREATE TABLE oauth_accounts (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT PRIMARY KEY REFERENCES principals(id),
    -- 字典：login_name — 明确登记的本地登录名。
    login_name TEXT NOT NULL UNIQUE,
    -- 字典：password_phc — Argon2id加盐口令摘要，禁止回显。
    password_phc TEXT NOT NULL,
    -- 字典：is_admin — 是否由本机明确登记为独立全局管理员，不继承项目角色。
    is_admin INTEGER NOT NULL CHECK(is_admin IN (0,1)),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;
-- 字典：原生OAuth：独立预登记客户端与授权者、执行主体关系。
CREATE TABLE oauth_clients (
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT PRIMARY KEY,
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT,
    -- 字典：grantor_id — 实际登录并授权的本地真人主体。
    grantor_id TEXT REFERENCES oauth_accounts(principal_id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT REFERENCES principals(id),
    -- 字典：secret_digest — 高熵客户端秘密的SHA256摘要。
    secret_digest TEXT,
    -- 字典：client_type — 客户端类型及可用授权方式。
    client_type TEXT NOT NULL CHECK(client_type IN ('WORKBENCH','PUBLIC','CONFIDENTIAL','SERVICE','HUMAN_CONSOLE')),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    CHECK ((client_type='WORKBENCH' AND redirect_uri IS NOT NULL AND actor_id IS NULL AND grantor_id IS NULL AND secret_digest IS NULL)
        OR (client_type='HUMAN_CONSOLE' AND redirect_uri IS NOT NULL AND actor_id=grantor_id AND grantor_id IS NOT NULL AND secret_digest IS NULL)
        OR (client_type='PUBLIC' AND redirect_uri IS NOT NULL AND actor_id IS NOT NULL AND grantor_id IS NOT NULL AND secret_digest IS NULL)
        OR (client_type='CONFIDENTIAL' AND redirect_uri IS NOT NULL AND actor_id IS NOT NULL AND grantor_id IS NOT NULL AND secret_digest IS NOT NULL)
        OR (client_type='SERVICE' AND redirect_uri IS NULL AND actor_id IS NOT NULL AND grantor_id IS NULL AND secret_digest IS NOT NULL))
) STRICT;
-- 字典：每个主体仅有一个有效独立客户端；撤销后仅允许新ID重新登记。
CREATE UNIQUE INDEX uq_oauth_live_client_actor ON oauth_clients(actor_id) WHERE enabled=1 AND actor_id IS NOT NULL;
-- 字典：原生OAuth：有界、一次性短期授权交互记录。
CREATE TABLE oauth_pending (
    -- 字典：request_digest — 授权页面绑定随机值摘要。
    request_digest TEXT PRIMARY KEY,
    -- 字典：csrf_digest — 跨站伪造防护一次性随机值摘要。
    csrf_digest TEXT NOT NULL,
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT NOT NULL REFERENCES oauth_clients(client_id),
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT NOT NULL,
    -- 字典：resource — 精确受保护资源 URI。
    resource TEXT NOT NULL,
    -- 字典：oauth_scope — 核准 OAuth 权限范围。
    oauth_scope TEXT NOT NULL,
    -- 字典：oauth_state — 客户端发起授权的关联参数。
    oauth_state TEXT NOT NULL,
    -- 字典：pkce_challenge — S256 PKCE公开挑战。
    pkce_challenge TEXT NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL
) STRICT;
-- 字典：查找过期授权交互。
CREATE INDEX ix_oauth_pending_expiry ON oauth_pending(expires_sec);
-- 字典：原生OAuth：按客户端/授权人/资源隔离的授权家族。
CREATE TABLE oauth_grants (
    -- 字典：grant_id — 一次独立授权家族不透明标识。
    grant_id TEXT PRIMARY KEY,
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT NOT NULL REFERENCES oauth_clients(client_id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：grantor_id — 实际登录并授权的本地真人主体。
    grantor_id TEXT REFERENCES oauth_accounts(principal_id),
    -- 字典：resource — 精确受保护资源 URI。
    resource TEXT NOT NULL,
    -- 字典：oauth_scope — 核准 OAuth 权限范围。
    oauth_scope TEXT NOT NULL,
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT,
    -- 字典：pkce_challenge — S256 PKCE公开挑战。
    pkce_challenge TEXT,
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
-- 字典：查找绝对到期授权家族。
CREATE INDEX ix_oauth_grants_expiry ON oauth_grants(expires_sec);
-- 字典：限制同客户端主体活动授权数量。
CREATE INDEX ix_oauth_grants_actor ON oauth_grants(client_id,actor_id);
-- 字典：原生OAuth：授权码与不透明令牌的不可逆摘要、消费和有效期。
CREATE TABLE oauth_tokens (
    -- 字典：token_digest — 令牌的SHA256单向摘要。
    token_digest TEXT PRIMARY KEY,
    -- 字典：grant_id — 一次独立授权家族不透明标识。
    grant_id TEXT NOT NULL REFERENCES oauth_grants(grant_id) ON DELETE CASCADE,
    -- 字典：token_kind — 授权码、访问或刷新令牌类型。
    token_kind TEXT NOT NULL CHECK(token_kind IN ('CODE','ACCESS','REFRESH')),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER
) STRICT;
-- 字典：核对授权家族下令牌。
CREATE INDEX ix_oauth_tokens_grant ON oauth_tokens(grant_id);
-- 字典：原生OAuth：有界持久登录速率保护（singleton 固定1，限速窗口，无签名密钥）。
CREATE TABLE oauth_login_rate (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
-- 字典：原生OAuth：账号摘要对应的短期限速窗口。
CREATE TABLE oauth_account_rate (
    -- 字典：login_digest — 用于限速的登录名摘要，不存放原始输入。
    login_digest TEXT PRIMARY KEY,
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
-- 字典：原生OAuth：管理员操作、授权与撤销审计，不含秘密。
CREATE TABLE oauth_admin_events (
    -- 字典：id — 原生OAuth UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT REFERENCES principals(id),
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT,
    -- 字典：event_name — 仅记录明确操作类型。
    event_name TEXT NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;

-- Original native accounts without an independent recovery credential remain NULL.
-- Enrollment is only during authenticated self-change or genuine new account enrollment.
ALTER TABLE oauth_accounts ADD COLUMN recovery_digest TEXT CHECK(recovery_digest IS NULL OR length(recovery_digest)=64);
ALTER TABLE oauth_accounts ADD COLUMN credential_revision INTEGER NOT NULL DEFAULT 1 CHECK(credential_revision>=1);
ALTER TABLE oauth_accounts ADD COLUMN credential_checkpoint TEXT;
ALTER TABLE oauth_accounts ADD COLUMN restore_locked INTEGER NOT NULL DEFAULT 0 CHECK(restore_locked IN (0,1));
ALTER TABLE oauth_admin_events ADD COLUMN credential_checkpoint TEXT;

-- Web-first administration: operator-created one-time enrollment, never first visitor wins.
-- 字典：一次性Web初始化授权：本机可信操作员签发、消费后永久关闭、持久限速。
CREATE TABLE oauth_web_setup (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：ticket_digest — 高熵一次性授权的SHA256摘要，不存原值。
    ticket_digest TEXT CHECK(ticket_digest IS NULL OR length(ticket_digest)=64),
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL DEFAULT 0,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL DEFAULT 0,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK(attempt_count>=0)
) STRICT;
INSERT INTO oauth_web_setup(singleton) VALUES(1);
-- 字典：人类独立登记邀请：真实管理员签发，本人设置密码，短时可撤销。
CREATE TABLE oauth_web_invites (
    -- 字典：id — 人类独立登记邀请 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：ticket_digest — 高熵一次性授权的SHA256摘要，不存原值。
    ticket_digest TEXT NOT NULL UNIQUE CHECK(length(ticket_digest)=64),
    -- 字典：login_name — 明确登记的本地登录名。
    login_name TEXT NOT NULL,
    -- 字典：display_name — 便于人阅读的主体显示名称，不用作认证凭证。
    display_name TEXT NOT NULL,
    -- 字典：is_admin — 是否由本机明确登记为独立全局管理员，不继承项目角色。
    is_admin INTEGER NOT NULL CHECK(is_admin IN(0,1)),
    -- 字典：invited_by — 真实签发邀请的人类管理员主体UUID。
    invited_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
-- 字典：每个登录名同一时刻只有一条未消费未撤销的邀请。
CREATE UNIQUE INDEX uq_oauth_pending_invite_login ON oauth_web_invites(login_name) WHERE consumed_sec IS NULL AND revoked_sec IS NULL;
ALTER TABLE requirements ADD COLUMN archived_at_ms INTEGER;
ALTER TABLE requirements ADD COLUMN archived_by TEXT REFERENCES principals(id);

-- 字典：授权管理幂等凭据：仅非秘密结果及请求摘要，重试不得重复签发秘密。
CREATE TABLE oauth_web_receipts (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：operation_id — 客户端幂等意图ID，不含秘密。
    operation_id TEXT NOT NULL,
    -- 字典：request_digest — 授权页面绑定随机值摘要。
    request_digest TEXT NOT NULL,
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK(json_valid(result_json)),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    PRIMARY KEY(principal_id,operation_id)
) STRICT;

-- External historical evidence: never creates or substitutes a Run, Lease or Review.
-- 字典：外部历史补录预览：真实管理员、批次、内容和计划短时绑定。
CREATE TABLE historical_import_previews (
    -- 字典：id — 外部历史补录预览 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL,
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：plan_digest — 实际预览计划和匹配状态SHA256。
    plan_digest TEXT NOT NULL CHECK(length(plan_digest)=64),
    -- 字典：expires_at_ms — 实际到期UTC毫秒时间。
    expires_at_ms INTEGER NOT NULL,
    -- 字典：consumed_at_ms — 预览实际确认UTC毫秒时间。
    consumed_at_ms INTEGER
) STRICT;
-- 字典：真实管理员的有界预览与到期。
CREATE INDEX ix_historical_preview_actor ON historical_import_previews(actor_id,expires_at_ms);
-- 字典：真实历史补录批次：不可变请求及响应摘要。
CREATE TABLE historical_import_batches (
    -- 字典：id — 真实历史补录批次 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK(json_valid(result_json) AND json_type(result_json)='object'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;
-- 字典：独立历史项目元数据：无关联则不具运行权限。
CREATE TABLE historical_projects (
    -- 字典：id — 独立历史项目元数据 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：external_key — 外部事实稳定键，不可重复覆盖。
    external_key TEXT NOT NULL UNIQUE,
    -- 字典：name — 项目显示名称。
    name TEXT NOT NULL,
    -- 字典：repository_url — 历史仓库URL元数据，绝不构成可访问Git目录的信任。
    repository_url TEXT,
    -- 字典：owner_principal_id — 实际明确选择且可登录的真人UUID。
    owner_principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：linked_project_id — 明确关联真实项目UUID；空为独立不可执行。
    linked_project_id TEXT UNIQUE REFERENCES projects(id),
    -- 字典：linked_batch_id — 实际明确建立关联的真实补录批次UUID。
    linked_batch_id TEXT REFERENCES historical_import_batches(id),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL REFERENCES historical_import_batches(id),
    -- 字典：imported_at_ms — 真实补录时间，不表示外部完成。
    imported_at_ms INTEGER NOT NULL,
    CHECK((linked_project_id IS NULL)=(linked_batch_id IS NULL))
) STRICT;
-- 字典：外部历史事实：永不创建虚假执行状态。
CREATE TABLE historical_tasks (
    -- 字典：id — 外部历史事实 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：history_project_id — 独立历史项目UUID。
    history_project_id TEXT NOT NULL REFERENCES historical_projects(id),
    -- 字典：external_key — 外部事实稳定键，不可重复覆盖。
    external_key TEXT NOT NULL,
    -- 字典：external_status — 明确外部证据状态，绝非本系统执行DONE。
    external_status TEXT NOT NULL CHECK(external_status IN('COMPLETED','CANDIDATE_DELIVERED','DEVICE_UNVERIFIED','PARTIAL','UNKNOWN')),
    -- 字典：payload_json — 不可变外部证据JSON，保留来源、提交、CI与有据时间。
    payload_json TEXT NOT NULL CHECK(json_valid(payload_json) AND json_type(payload_json)='object'),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL REFERENCES historical_import_batches(id),
    -- 字典：imported_by — 实际确认补录的管理员UUID。
    imported_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：imported_at_ms — 真实补录时间，不表示外部完成。
    imported_at_ms INTEGER NOT NULL,
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision>=1),
    -- 字典：archived_at_ms — 逻辑归档时间，空为活跃；永不抹除历史。
    archived_at_ms INTEGER,
    UNIQUE(history_project_id,external_key),
    CHECK(coalesce(json_extract(payload_json,'$.external_status')=external_status AND json_extract(payload_json,'$.key')=external_key,0))
) STRICT;
-- 字典：历史项目、外部状态及归档分页。
CREATE INDEX ix_historical_tasks_project_status ON historical_tasks(history_project_id,external_status,archived_at_ms,imported_at_ms,id);
-- 字典：外部历史归档恢复追加审计。
CREATE TABLE historical_archive_events (
    -- 字典：operation_id — 客户端幂等意图ID，不含秘密。
    operation_id TEXT PRIMARY KEY,
    -- 字典：task_id — 独立历史任务UUID，不可领取。
    task_id TEXT NOT NULL REFERENCES historical_tasks(id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：reason — 授权、失败或其他操作原因，结构化记录事实。
    reason TEXT NOT NULL,
    -- 字典：archived — 历史归档状态，不抹除事实。
    archived INTEGER NOT NULL CHECK(archived IN(0,1)),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK(revision>=2),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE(task_id,revision)
) STRICT;

-- 0016 independent browser sessions
-- 字典：独立浏览器 JWT 私有签发密钥；仅本机保护库访问，轮换使旧会话失效。
CREATE TABLE web_jwt_signing (
    -- 字典：singleton — 固定1，唯一当前Web签发密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：key_id — Web JWT 签发密钥唯一随机版本；不是密钥本身。
    key_id TEXT NOT NULL UNIQUE,
    -- 字典：signing_key — 本机独立256位密码学随机签发密钥，私有库保护且不得输出或作为 OAuth 令牌。
    signing_key BLOB NOT NULL CHECK(length(signing_key)=32),
    -- 字典：created_sec — 真实创建时刻UTC epoch 秒。
    created_sec INTEGER NOT NULL
) STRICT;
-- 字典：浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。
CREATE TABLE web_jwt_sessions (
    -- 字典：id — 浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：key_id — Web JWT 签发密钥唯一随机版本；不是密钥本身。
    key_id TEXT NOT NULL,
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：jti_digest — 独立随机 jti 的 SHA256 摘要，绑定会话与黑名单。
    jti_digest TEXT NOT NULL UNIQUE CHECK(length(jti_digest)=64),
    -- 字典：csrf_digest — 同源写入CSRF随机证明SHA256摘要，非身份凭据。
    csrf_digest TEXT NOT NULL CHECK(length(csrf_digest)=64),
    -- 字典：credential_revision — 每次真实凭据换入的正整数代次。
    credential_revision INTEGER NOT NULL,
    -- 字典：is_admin — 会话签发时的管理员状态，必须与当前真人状态一致。
    is_admin INTEGER NOT NULL CHECK(is_admin IN(0,1)),
    -- 字典：created_sec — 真实创建时刻UTC epoch 秒。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — Web JWT 固定七日绝对到期UTC epoch 秒。
    expires_sec INTEGER NOT NULL CHECK(expires_sec=created_sec+604800),
    -- 字典：revoked_sec — 真实撤销UTC epoch秒；保留至绝对有效期。
    revoked_sec INTEGER,
    -- 字典：revoke_reason — 服务端限定撤销原因；不含凭据。
    revoke_reason TEXT,
    CHECK((revoked_sec IS NULL)=(revoke_reason IS NULL))
) STRICT;
-- 字典：浏览器本人会话、到期及撤销的有限分页。
CREATE INDEX ix_web_session_principal ON web_jwt_sessions(principal_id,expires_sec,revoked_sec);
-- 字典：浏览器会话新增、撤销、密钥轮换的独立追加审计。
CREATE TABLE web_jwt_events (
    -- 字典：id — 浏览器会话新增、撤销、密钥轮换的独立追加审计。 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT REFERENCES principals(id),
    -- 字典：target_id — 此次审计涉及的真人主体UUID，允许全局轮换为NULL。
    target_id TEXT REFERENCES principals(id),
    -- 字典：session_id — 公开可撤销会话 UUID，非 JWT 或 jti。
    session_id TEXT,
    -- 字典：event_name — 仅记录明确操作类型。
    event_name TEXT NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;

-- Hard cut-over: no copying/converting bearer secrets, grants or machine clients.
DROP TABLE oauth_pending;
DROP TABLE oauth_tokens;
DROP TABLE oauth_grants;
DROP TABLE oauth_clients;
ALTER TABLE oauth_configuration RENAME TO identity_configuration;
ALTER TABLE oauth_accounts RENAME TO identity_accounts;
ALTER TABLE oauth_admin_events RENAME TO identity_admin_events;
ALTER TABLE identity_admin_events ADD COLUMN key_id TEXT;
ALTER TABLE identity_admin_events ADD COLUMN previous_key_id TEXT;
ALTER TABLE oauth_login_rate RENAME TO identity_login_rate;
ALTER TABLE oauth_account_rate RENAME TO identity_account_rate;
ALTER TABLE oauth_web_setup RENAME TO identity_web_setup;
ALTER TABLE oauth_web_invites RENAME TO identity_web_invites;
ALTER TABLE oauth_web_receipts RENAME TO identity_web_receipts;
DROP INDEX uq_oauth_pending_invite_login;
-- 字典：每个真人登录名最多一个待领取邀请
CREATE UNIQUE INDEX uq_identity_pending_invite_login ON identity_web_invites(login_name) WHERE consumed_sec IS NULL AND revoked_sec IS NULL;
-- 字典：机器登记邀请：授权者绑定接入主体及权限上限，单次领取。
CREATE TABLE mcp_invitations (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：digest — 随机秘密的单向摘要；不保存明文。
    digest TEXT NOT NULL UNIQUE CHECK(length(digest)=64),
    -- 字典：actor_id — 管理员指定的现有执行者。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：grantor_id — 签发邀请的人类管理员。
    grantor_id TEXT NOT NULL REFERENCES identity_accounts(principal_id),
    -- 字典：read_only — 为1时禁止此客户端执行写入工具。
    read_only INTEGER NOT NULL CHECK(read_only IN(0,1)),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL CHECK(expires_sec>created_sec AND expires_sec<=created_sec+1800),
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
-- 字典：分页查询最近邀请
CREATE INDEX ix_mcp_invitation_time ON mcp_invitations(created_sec DESC,id);
-- 字典：已登记客户端：所属邀请及独立停用状态。
CREATE TABLE mcp_clients (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：invitation_id — 完成登记时消费的唯一邀请。
    invitation_id TEXT NOT NULL UNIQUE REFERENCES mcp_invitations(id),
    -- 字典：name — 客户端展示名称。
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 96),
    -- 字典：version — 客户端自行声明的版本，不参与鉴权。
    version TEXT NOT NULL CHECK(length(version)<=64),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER,
    -- 字典：receipt_digest — 仅限领取首个密钥的短时回执摘要。
    receipt_digest TEXT UNIQUE CHECK(receipt_digest IS NULL OR length(receipt_digest)=64),
    -- 字典：receipt_expires_sec — 领取回执失效的UTC秒数。
    receipt_expires_sec INTEGER,
 CHECK((receipt_digest IS NULL)=(receipt_expires_sec IS NULL))
) STRICT;
-- 字典：客户端访问密钥：仅存高熵随机密钥摘要，不可导出。
CREATE TABLE mcp_access_keys (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：client_id — 密钥所属的已登记客户端。
    client_id TEXT NOT NULL REFERENCES mcp_clients(id),
    -- 字典：digest — 随机秘密的单向摘要；不保存明文。
    digest TEXT NOT NULL UNIQUE CHECK(length(digest)=64),
    -- 字典：label — 用户指定的密钥名称。
    label TEXT NOT NULL CHECK(length(label) BETWEEN 1 AND 96),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER CHECK(expires_sec IS NULL OR expires_sec>created_sec),
    -- 字典：last_used_sec — 最后一次使用的UTC秒数，精度为一分钟。
    last_used_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
-- 字典：按客户端列出访问密钥
CREATE INDEX ix_mcp_keys_client ON mcp_access_keys(client_id,created_sec DESC,id);
-- 字典：按项目扫描折叠后标题，覆盖需求与版本标识；子串搜索不读取正文，不改变授权或匹配语义
CREATE INDEX ix_requirement_title_search_cover ON requirement_versions(project_id,lower(title),requirement_id,version);

-- External disposition is an immutable fact bound to one requirement version;
-- it never fabricates a successful platform run, review, test or delivery.
-- 字典：需求外部结案事实：由真实授权 OWNER 记录特定不可变内容版本已在外部完成或被替代，保留证据来源及原运行取消关联，绝不伪造平台 DONE。
CREATE TABLE requirement_external_closures (
    -- 字典：id — 独立结案事实 UUID，由服务端生成。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID，参与复合外键和查询授权范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 需求稳定 UUID，参与复合外键。
    requirement_id TEXT NOT NULL,
    -- 字典：requirement_version — 精确冻结需求内容版本；同一版本最多一条不可更新、不可删除的结案记录。
    requirement_version INTEGER NOT NULL CHECK (requirement_version >= 1),
    -- 字典：disposition — 外部处置类型，不对应平台运行 DONE。
    disposition TEXT NOT NULL CHECK (disposition IN ('EXTERNAL_COMPLETED','SUPERSEDED')),
    -- 字典：reason — 由真实 OWNER 记录的理由；1–4096 UTF8 字节。
    reason TEXT NOT NULL CHECK (length(CAST(reason AS BLOB)) BETWEEN 1 AND 4096),
    -- 字典：evidence_refs_json — 由领域层核验结构的外部证据引用数组，1–20 项且总编码不超过64KiB；引用不等于平台核验结果。
    evidence_refs_json TEXT NOT NULL CHECK (json_valid(evidence_refs_json) AND json_type(evidence_refs_json)='array' AND json_array_length(evidence_refs_json) BETWEEN 1 AND 20 AND length(CAST(evidence_refs_json AS BLOB))<=65536),
    -- 字典：occurred_at_ms — 外部事实实际发生UTC毫秒时间，未知可空；不晚于记录时间。
    occurred_at_ms INTEGER CHECK (occurred_at_ms IS NULL OR (occurred_at_ms>=0 AND occurred_at_ms<=recorded_at_ms)),
    -- 字典：recorded_at_ms — 可信服务端记录UTC毫秒时间，非客户端自报。
    recorded_at_ms INTEGER NOT NULL CHECK (recorded_at_ms>=0),
    -- 字典：recorded_by — 实际完成结案授权的人类 OWNER 主体 UUID。
    recorded_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：cancelled_run_id — 如存在经本次结案安全取消的运行，仅关联同项目、同需求真实 Run；未取消则为空。
    cancelled_run_id TEXT,
    UNIQUE (project_id,requirement_id,requirement_version),
    FOREIGN KEY (project_id,requirement_id,requirement_version) REFERENCES requirement_versions(project_id,requirement_id,version),
    FOREIGN KEY (project_id,requirement_id,cancelled_run_id) REFERENCES requirement_runs(project_id,requirement_id,id)
) STRICT;
CREATE TRIGGER requirement_external_closure_no_update BEFORE UPDATE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
CREATE TRIGGER requirement_external_closure_no_delete BEFORE DELETE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
