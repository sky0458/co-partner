use super::*;
/// Stable criterion ID within an immutable requirement version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptanceCriterion {
    /// 验收项稳定 ID，最多 256 UTF-8 字节。
    #[schemars(length(min = 1, max = 256))]
    pub id: String,
    /// 验收项文本，最多 4096 UTF-8 字节。
    #[schemars(length(max = 4096))]
    pub text: String,
}
/// A reference, not an instruction to fetch an arbitrary resource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementReference {
    pub label: String,
    pub uri: String,
    pub sha256: Option<String>,
}
/// 仅接受部署注册表已授权给此项目的仓库与完整 refs/heads 引用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryBase {
    pub repository_url: String,
    pub base_ref: String,
}
/// Create a draft requirement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementCreate {
    /// 需求所用受信仓库和基准分支；历史数据为空时保留原项目基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_base: Option<RepositoryBase>,
    /// 所属项目的规范小写 UUID；身份和权限由服务端验证。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub project_id: String,
    /// 幂等键：16–128 个可打印非空白 ASCII 字符；同一意图重试保持相同。
    #[schemars(length(min = 16, max = 128), regex(pattern = r"^[!-~]+$"))]
    pub idempotency_key: String,
    pub external_ref: Option<String>,
    /// 标题非空，最多 4096 UTF-8 字节；服务端校验字节数。
    #[schemars(length(min = 1, max = 4096))]
    pub title: String,
    /// Markdown 原文，最多 262144 UTF-8 字节（不是字符数）。
    #[schemars(length(max = 262144))]
    pub body_markdown: String,
    /// 最多 100 条，ID 必须唯一；未修改内容应保留 ID。
    #[schemars(length(max = 100))]
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    /// 最多 100 个引用，引用不自动访问。
    #[schemars(length(max = 100))]
    pub references: Vec<RequirementReference>,
    /// 优先级 0–100；新增默认值由服务端应用。
    #[schemars(range(min = 0, max = 100))]
    pub priority: Option<u8>,
}
/// Update creates a new immutable content version, never changes a frozen run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementUpdate {
    /// 需求所用受信仓库和基准分支；历史数据为空时保留原项目基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_base: Option<RepositoryBase>,
    /// 所属项目的规范小写 UUID；身份和权限由服务端验证。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub project_id: String,
    /// 幂等键：16–128 个可打印非空白 ASCII 字符；同一意图重试保持相同。
    #[schemars(length(min = 16, max = 128), regex(pattern = r"^[!-~]+$"))]
    pub idempotency_key: String,
    /// 正整数版本字符串，服务端以 i64 CAS 比较。
    #[schemars(regex(pattern = r"^[1-9][0-9]{0,18}$"))]
    pub expected_revision: String,
    /// 稳定需求 UUID。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub requirement_id: String,
    /// 标题非空，最多 4096 UTF-8 字节；服务端校验字节数。
    #[schemars(length(min = 1, max = 4096))]
    pub title: String,
    /// Markdown 原文，最多 262144 UTF-8 字节（不是字符数）。
    #[schemars(length(max = 262144))]
    pub body_markdown: String,
    /// 最多 100 条，ID 必须唯一；未修改内容应保留 ID。
    #[schemars(length(max = 100))]
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    /// 最多 100 个引用，引用不自动访问。
    #[schemars(length(max = 100))]
    pub references: Vec<RequirementReference>,
    /// 优先级 0–100；新增默认值由服务端应用。
    #[schemars(range(min = 0, max = 100))]
    pub priority: Option<u8>,
    /// 修改原因，非空且最多 4096 UTF-8 字节。
    #[schemars(length(min = 1, max = 4096))]
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementGet {
    /// 所属项目的规范小写 UUID；身份和权限由服务端验证。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub project_id: String,
    /// 稳定需求 UUID。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub requirement_id: String,
    pub version: Option<String>,
    pub run_id: Option<String>,
}
/// Explicit human Owner disposition; never a synthetic platform delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExternalClosureDisposition {
    ExternalCompleted,
    Superseded,
}
/// Owner-confirmed conclusion on a specific immutable current requirement version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementCloseExternal {
    pub project_id: String,
    pub requirement_id: String,
    #[schemars(regex(pattern = r"^[1-9][0-9]{0,18}$"))]
    pub expected_revision: String,
    #[schemars(regex(pattern = r"^[1-9][0-9]{0,18}$"))]
    pub expected_version: String,
    /// READY requires this exact current Run revision; DRAFT must omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_run_revision: Option<String>,
    #[schemars(length(min = 16, max = 128), regex(pattern = r"^[!-~]+$"))]
    pub idempotency_key: String,
    pub disposition: ExternalClosureDisposition,
    #[schemars(length(min = 1, max = 4096))]
    pub reason: String,
    /// Source pointers explicitly provided by Owner; never fetched or treated as provider proofs.
    #[schemars(length(min = 1, max = 20))]
    pub evidence_refs: Vec<RequirementReference>,
    /// Known actual external occurrence, when available; never fabricate a date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 64))]
    pub occurred_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExternalClosure {
    pub id: String,
    pub project_id: String,
    pub requirement_id: String,
    pub requirement_version: String,
    pub disposition: ExternalClosureDisposition,
    pub reason: String,
    pub evidence_refs: Vec<RequirementReference>,
    pub occurred_at: Option<String>,
    pub recorded_at: String,
    pub recorded_by: String,
    pub cancelled_run_id: Option<String>,
}
/// Derived requirement state; not a mutable status column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RequirementStatus {
    Draft,
    Ready,
    Active,
    Paused,
    Cancelling,
    Cancelled,
    Done,
    ExternalCompleted,
    Superseded,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    pub project_id: String,
    pub external_ref: Option<String>,
    pub head_version: String,
    #[schemars(range(min = 0, max = 100))]
    pub priority: u8,
    pub revision: String,
    pub derived_status: RequirementStatus,
    pub latest_run_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementVersion {
    /// 需求所用受信仓库和基准分支；历史数据为空时保留原项目基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_base: Option<RepositoryBase>,
    pub project_id: String,
    pub requirement_id: String,
    pub version: String,
    pub title: String,
    pub body_markdown: String,
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    pub references: Vec<RequirementReference>,
    pub content_sha256: String,
    pub created_by: String,
    pub created_at: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementResult {
    pub requirement: Requirement,
    pub version: RequirementVersion,
    pub run: Option<Run>,
    /// Owner-attested external conclusion of the selected immutable version, not platform DONE.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_closure: Option<ExternalClosure>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RunState {
    Active,
    Paused,
    Cancelling,
    Cancelled,
    Done,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// 需求所用受信仓库和基准分支；历史数据为空时保留原项目基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_base: Option<RepositoryBase>,
    pub id: String,
    pub project_id: String,
    pub requirement_id: String,
    pub requirement_version: String,
    pub run_no: String,
    pub policy_version: String,
    pub policy_digest: String,
    pub base_sha: String,
    /// 基准 OID 仅通过格式校验、尚未由可信 Git manager 核验时为 UNVERIFIED。
    pub base_verification: BaseVerification,
    pub state: RunState,
    pub revision: String,
    pub delivery_item_id: String,
    pub created_at: String,
    pub ended_at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BaseVerification {
    Unverified,
    Verified,
}

/// 原子冻结完整需求版本和执行计划。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementActivate {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub requirement_id: String,
    pub version: String,
    /// 完整 Git 基准对象标识，目前在实际工作区打开前仍需可信 Git 核验。
    #[schemars(regex(pattern = r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$"))]
    pub base_sha: String,
    pub plan: Option<PlanInput>,
    pub rerun_from: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    #[schemars(length(min = 1, max = 100))]
    pub items: Vec<PlanItemInput>,
    pub delivery_key: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanItemInput {
    #[schemars(length(min = 1, max = 128))]
    pub key: String,
    #[schemars(length(min = 1, max = 4096))]
    pub title: String,
    /// 单项说明最多 65536 UTF-8 字节；总边最多 1000。
    #[schemars(length(min = 1, max = 65536))]
    pub instructions: String,
    pub criterion_ids: Vec<String>,
    #[schemars(length(max = 100))]
    pub depends_on: Vec<String>,
    pub required_capabilities: Vec<String>,
    /// 可选的冻结阶段矩阵；提供时必须完整，且与通用能力互斥。旧运行沿用通用能力。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_required_capabilities: Option<PhaseCapabilities>,
    pub allowed_paths: Vec<String>,
    pub resource_keys: Vec<String>,
}
/// 每个阶段独立冻结的能力清单。所有键必填；空清单不等于允许无权限的调用者参与。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub struct PhaseCapabilities {
    pub develop: Vec<String>,
    pub validate: Vec<String>,
    pub review: Vec<String>,
    pub deliver: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkRole {
    Change,
    Anchor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkPhase {
    Develop,
    Validate,
    Review,
    Deliver,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkState {
    Queued,
    Running,
    RetryWait,
    Paused,
    Blocked,
    NeedsInput,
    Approved,
    Cancelled,
    Done,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkItem {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub plan_key: String,
    pub title: String,
    pub instructions: String,
    pub criterion_ids: Vec<String>,
    pub dependency_ids: Vec<String>,
    pub allowed_paths: Vec<String>,
    pub required_capabilities: Vec<String>,
    /// 可选的冻结阶段矩阵；提供时必须完整，且与通用能力互斥。旧运行沿用通用能力。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_required_capabilities: Option<PhaseCapabilities>,
    pub resource_keys: Vec<String>,
    pub role: WorkRole,
    pub phase: WorkPhase,
    pub state: WorkState,
    pub blocked_reason: Option<String>,
    pub paused_from: Option<WorkState>,
    pub priority: u8,
    pub attempt_counts: BTreeMap<String, u64>,
    pub candidate_sha: Option<String>,
    pub candidate_epoch: String,
    pub revision: String,
    pub available_at: String,
    pub active_execution_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivationResult {
    pub requirement: Requirement,
    pub run: Run,
    pub work_items: Vec<WorkItem>,
}
