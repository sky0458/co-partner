//! Data contracts only; business rules, storage and authentication stay in their own layers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Server-created authentication context. Deliberately not deserializable from tool input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthContext {
    pub principal_id: String,
    pub global_admin: bool,
    pub request_id: String,
    /// Server-verified Web session identifier; never accepted from MCP input.
    pub web_session_id: Option<String>,
}

/// 资源方公开的受信 OAuth 接入参数；不包含凭据。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FederatedProfile {
    pub issuer: String,
    pub resource: String,
    pub origin: String,
    pub workbench_client_id: String,
}
/// 已由授权服务器在线核实、还须经本地身份与角色授权的结果。
pub struct FederatedSubject {
    pub independently_enrolled_admin: bool,
    pub issuer: String,
    pub subject: String,
    pub kind: String,
    pub expires_at: i64,
}
/// Reserved internal scheduler identity, provisioned only by the trusted persistence bootstrap.
pub const LEASE_REAPER_PRINCIPAL: &str = "00000000-0000-4000-8000-0000000000ff";

/// Stable API error identifiers. Technical diagnostics remain server-side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidArgument,
    LimitExceeded,
    AuthenticationRequired,
    Forbidden,
    NotFound,
    AlreadyExists,
    RevisionConflict,
    IdempotencyConflict,
    InvalidTransition,
    ActiveExecution,
    ProjectDisabled,
    RunPaused,
    DependencyUnmet,
    PlanInvalid,
    PlanCycle,
    PlanFrozen,
    LeaseExpired,
    StaleFence,
    ExecutionRevoked,
    HeartbeatSequenceConflict,
    CandidateMismatch,
    EvidenceRequired,
    EvidenceUnverified,
    ReviewConflict,
    ReviewIndependenceRequired,
    FindingUnresolved,
    DecisionRequired,
    ReconciliationRequired,
    DeliveryGateFailed,
    RetryLimitReached,
    CursorInvalid,
    CursorExpired,
    DbBusy,
    ServiceUnavailable,
    InternalError,
}

/// A safe, technology-neutral business error; no raw SQL, path, token or stack trace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ControlError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub details: BTreeMap<String, String>,
}
pub type ControlResult<T> = Result<T, ControlError>;

/// Closed, typed project policy; all numerical limits and gate semantics validated by Domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub allowed_engines: Vec<String>,
    pub allowed_capabilities: Vec<String>,
    pub allowed_paths: Vec<String>,
    pub max_parallel_executions: u32,
    pub max_attempts_per_phase: u32,
    pub max_failed_attempts_per_item: u32,
    pub lease: LeasePolicy,
    pub retry: RetryPolicy,
    pub validation: ValidationPolicy,
    pub review: ReviewPolicy,
    pub delivery: DeliveryPolicy,
    pub resource_policy: ResourcePolicy,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeasePolicy {
    pub default_seconds: u32,
    pub min_seconds: u32,
    pub max_seconds: u32,
    pub hard_deadline_seconds: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetryPolicy {
    pub base_seconds: u32,
    pub max_seconds: u32,
    pub max_reconciliation_seconds: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidationPolicy {
    pub required: Vec<RequiredCheck>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequiredCheck {
    pub check_key: String,
    pub kind: EvidenceKind,
    pub allowed_sources: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceKind {
    Commit,
    Test,
    Ci,
    Log,
    Build,
    Artifact,
    Reconciliation,
    Delivery,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewPolicy {
    pub min_distinct_approvals: u32,
    pub blocking_severities: Vec<Severity>,
    pub independent: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Severity {
    Blocker,
    High,
    Medium,
    Low,
    Info,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryPolicy {
    pub allowed_modes: Vec<DeliveryMode>,
    pub require_owner_authorization: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeliveryMode {
    ManualAccept,
    VerifiedMerge,
    VerifiedRelease,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourcePolicy {
    pub require_isolated_worktree: bool,
    pub exclusive_keys: Vec<String>,
}

/// Administrator's project-registration request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRegister {
    /// 幂等键：16–128 个可打印非空白 ASCII 字符；同一意图重试保持相同。
    #[schemars(length(min = 16, max = 128), regex(pattern = r"^[!-~]+$"))]
    pub idempotency_key: String,
    /// 短标识：小写 ASCII、数字、连字符，最多 128。
    #[schemars(length(min = 1, max = 128), regex(pattern = r"^[a-z0-9-]+$"))]
    pub slug: String,
    /// 项目名称：非空且最多 1024 UTF-8 字节。
    #[schemars(length(min = 1, max = 1024))]
    pub name: String,
    pub repository_url: String,
    pub target_ref: String,
    /// 已预配且启用的人类主体 UUID。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub owner_principal_id: String,
    pub policy: Policy,
}
/// 所有者追加不可变策略版本，运行中的轮次保留原快照。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectPolicyUpdate {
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
    pub policy: Policy,
    /// 修改原因，非空且最多 4096 UTF-8 字节。
    #[schemars(length(min = 1, max = 4096))]
    pub reason: String,
}
/// 所有者启用或禁用项目；不是强制终止既有执行的接口。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSetEnabled {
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
    pub enabled: bool,
    /// 修改原因，非空且最多 4096 UTF-8 字节。
    #[schemars(length(min = 1, max = 4096))]
    pub reason: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProjectRole {
    Owner,
    Editor,
    Dispatcher,
    Developer,
    Validator,
    Reviewer,
    Verifier,
    Reader,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectMemberSet {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub principal_id: String,
    /// 启用时替换该成员的角色集合；禁用时撤销全部成员资格。
    pub roles: Vec<ProjectRole>,
    pub enabled: bool,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Membership {
    pub principal_id: String,
    pub roles: Vec<ProjectRole>,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MembershipResult {
    pub project: Project,
    pub membership: Membership,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutorRegister {
    pub principal_id: String,
    pub idempotency_key: String,
    pub engine: String,
    pub model_label: Option<String>,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub expected_revision: Option<String>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrincipalProfile {
    pub principal_id: String,
    pub kind: String,
    pub display_name: String,
    pub engine: Option<String>,
    pub model_label: Option<String>,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub revision: String,
}
/// Project snapshot in MCP v1 (integers represented as canonical strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub id: String,
    /// 短标识：小写 ASCII、数字、连字符，最多 128。
    #[schemars(length(min = 1, max = 128), regex(pattern = r"^[a-z0-9-]+$"))]
    pub slug: String,
    /// 项目名称：非空且最多 1024 UTF-8 字节。
    #[schemars(length(min = 1, max = 1024))]
    pub name: String,
    pub repository_url: String,
    pub target_ref: String,
    pub enabled: bool,
    pub policy_version: String,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyVersion {
    pub version: String,
    pub digest: String,
    pub policy: Policy,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectResult {
    pub project: Project,
    pub policy: PolicyVersion,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectGet {
    /// 所属项目的规范小写 UUID；身份和权限由服务端验证。
    #[schemars(regex(
        pattern = r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"
    ))]
    pub project_id: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusSummary {
    pub requirements_by_status: BTreeMap<String, u64>,
    pub items_by_phase_state: BTreeMap<String, u64>,
    pub live_executions: u64,
    pub open_decisions: u64,
    pub open_deliveries: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDetails {
    pub project: Project,
    pub policy: PolicyVersion,
    pub status_summary: StatusSummary,
}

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
/// 申请一个符合当前身份、冻结与现行策略的工作项租约。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkItemClaim {
    pub project_id: String,
    pub idempotency_key: String,
    pub work_item_id: Option<String>,
    pub phase: Option<WorkPhase>,
    pub capabilities: Option<Vec<String>>,
    #[schemars(range(min = 60, max = 900))]
    pub lease_seconds: Option<u32>,
}
/// 严格递增心跳序号；fence 及身份绑定当前租约。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionHeartbeat {
    pub project_id: String,
    pub idempotency_key: String,
    pub execution_id: String,
    pub fence: String,
    pub heartbeat_seq: String,
    pub progress_summary: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionState {
    Leased,
    Running,
    Succeeded,
    Failed,
    Blocked,
    NeedsInput,
    Aborted,
    Expired,
    Revoked,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    pub id: String,
    pub project_id: String,
    pub work_item_id: String,
    pub phase: WorkPhase,
    pub attempt_no: String,
    pub fence: String,
    pub actor_id: String,
    pub engine: Option<String>,
    pub model_label: Option<String>,
    pub state: ExecutionState,
    pub leased_at: String,
    pub lease_expires_at: String,
    pub heartbeat_seq: String,
    pub last_heartbeat_at: Option<String>,
    pub candidate_epoch: Option<String>,
    pub candidate_sha: Option<String>,
    pub external_ref: Option<String>,
    pub outcome_code: Option<String>,
    pub summary: Option<String>,
    pub ended_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DependencyOutput {
    pub work_item_id: String,
    pub sha: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSpec {
    /// 服务端从执行标识派生，领取成功且已创建目录后返回。客户端不得提交此值。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub repository_url: String,
    pub target_ref: String,
    pub base_sha: String,
    /// 实际工作区起点：开发基准或当前候选。
    pub checkout_sha: String,
    /// 候选创建时独立核验的开发引用；仅有候选时返回。
    pub candidate_source_ref: Option<String>,
    pub work_ref: String,
    pub allowed_paths: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub project: Project,
    pub policy: PolicyVersion,
    pub requirement_version: RequirementVersion,
    pub run: Run,
    pub work_item: WorkItem,
    pub dependency_outputs: Vec<DependencyOutput>,
    pub unresolved_findings: Vec<Value>,
    pub resolved_decisions: Vec<Value>,
    pub execution: Execution,
    pub workspace_spec: WorkspaceSpec,
    /// 实际占用资源，包含冻结与当前策略的强制资源合集。
    pub effective_resource_keys: Vec<String>,
    pub lease_expires_at: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum ClaimResult {
    Claimed {
        #[schemars(schema_with = "true_schema")]
        claimed: bool,
        assignment: Box<Assignment>,
    },
    NotClaimed {
        #[schemars(schema_with = "false_schema")]
        claimed: bool,
        reason: String,
        retry_after_ms: u64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReportOutcome {
    Succeeded,
    Failed,
    Blocked,
    NeedsInput,
    Aborted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FailureCode {
    Transient,
    CodeDefect,
    Fatal,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    pub question: String,
    pub options: Vec<DecisionOption>,
    pub allow_free_text: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionReport {
    pub project_id: String,
    pub idempotency_key: String,
    pub execution_id: String,
    pub fence: String,
    pub outcome: ReportOutcome,
    pub summary: String,
    pub external_ref: Option<String>,
    pub candidate_sha: Option<String>,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
    pub failure_code: Option<FailureCode>,
    pub decision_request: Option<DecisionRequest>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionReportResult {
    pub execution: Execution,
    pub work_item: WorkItem,
    pub decision: Option<Value>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceConclusion {
    Pass,
    Fail,
    Unknown,
    Info,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceVerification {
    Reported,
    Verified,
    Rejected,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceAdd {
    pub project_id: String,
    pub idempotency_key: String,
    pub execution_id: String,
    pub fence: String,
    pub kind: EvidenceKind,
    pub source: String,
    pub check_key: Option<String>,
    pub external_ref: Option<String>,
    pub uri: Option<String>,
    pub sha256: Option<String>,
    pub conclusion: EvidenceConclusion,
    pub metadata: Option<Value>,
    pub candidate_sha: Option<String>,
}
/// 无需执行租约的独立证据入库；只能由VERIFIER核对可信记录，或OWNER明确人工声明。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceAttest {
    pub project_id: String,
    pub idempotency_key: String,
    pub run_id: String,
    pub work_item_id: String,
    pub execution_id: Option<String>,
    pub candidate_epoch: String,
    pub candidate_sha: Option<String>,
    pub kind: EvidenceKind,
    pub source: String,
    pub check_key: Option<String>,
    pub external_ref: Option<String>,
    pub uri: Option<String>,
    pub sha256: Option<String>,
    pub conclusion: EvidenceConclusion,
    pub source_check_ref: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceVerify {
    pub project_id: String,
    pub idempotency_key: String,
    pub evidence_id: String,
    pub verification: EvidenceVerification,
    pub source_check_ref: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub id: String,
    pub project_id: String,
    pub item_id: String,
    pub execution_id: Option<String>,
    pub candidate_epoch: String,
    pub candidate_sha: Option<String>,
    pub kind: EvidenceKind,
    pub source: String,
    pub check_key: Option<String>,
    pub external_ref: Option<String>,
    pub uri: Option<String>,
    pub sha256: Option<String>,
    pub conclusion: EvidenceConclusion,
    pub metadata: Value,
    pub verification: EvidenceVerification,
    pub provider_subject: Option<String>,
    pub provider_revision: Option<String>,
    pub verified_by: Option<String>,
    pub verified_at: Option<String>,
    pub created_at: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewVerdict {
    Approve,
    RequestChanges,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingInput {
    pub severity: Severity,
    pub fingerprint: String,
    pub location: Option<String>,
    pub description: String,
    pub reproduction: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CriterionResult {
    pub criterion_id: String,
    pub conclusion: EvidenceConclusion,
    pub evidence_ids: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSubmit {
    pub project_id: String,
    pub idempotency_key: String,
    pub execution_id: String,
    pub fence: String,
    pub target_sha: String,
    pub verdict: ReviewVerdict,
    pub summary: String,
    pub findings: Vec<FindingInput>,
    pub resolved_finding_ids: Vec<String>,
    pub criterion_results: Vec<CriterionResult>,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub id: String,
    pub project_id: String,
    pub execution_id: String,
    pub work_item_id: String,
    pub candidate_epoch: String,
    pub target_sha: String,
    pub reviewer_id: String,
    pub verdict: ReviewVerdict,
    pub summary: String,
    pub criterion_results: Vec<CriterionResult>,
    pub finding_ids: Vec<String>,
    pub resolved_finding_ids: Vec<String>,
    pub created_at: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FindingStatus {
    Open,
    Resolved,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub id: String,
    pub project_id: String,
    pub review_id: String,
    pub severity: Severity,
    pub fingerprint: String,
    pub location: Option<String>,
    pub description: String,
    pub reproduction: Option<String>,
    pub status: FindingStatus,
    pub resolution_review_id: Option<String>,
    pub resolution_sha: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewResult {
    pub review: Review,
    pub findings: Vec<Finding>,
    pub work_item: WorkItem,
}
/// 交付授权意图：仅当前精确候选、预期目标及主动OWNER授权；不自动执行外部操作。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryPrepare {
    pub project_id: String,
    pub idempotency_key: String,
    pub run_id: String,
    pub expected_revision: String,
    pub candidate_sha: String,
    pub expected_target_sha: String,
    pub mode: DeliveryMode,
    pub reason: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeliveryState {
    Authorized,
    InFlight,
    Unknown,
    Accepted,
    Failed,
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeliveryOutcome {
    Accepted,
    Failed,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryConfirm {
    pub project_id: String,
    pub idempotency_key: String,
    pub delivery_id: String,
    pub expected_revision: String,
    pub outcome: DeliveryOutcome,
    pub observed_sha: Option<String>,
    pub external_ref: Option<String>,
    pub evidence_ids: Vec<String>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub work_item_id: String,
    pub candidate_epoch: String,
    pub candidate_sha: String,
    pub target_ref: String,
    pub expected_target_sha: String,
    pub mode: DeliveryMode,
    pub state: DeliveryState,
    pub authorized_by: String,
    pub confirmed_by: Option<String>,
    pub external_ref: Option<String>,
    pub observed_sha: Option<String>,
    pub reason: Value,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub ended_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryResult {
    pub delivery: Delivery,
    pub run: Run,
}
/// 签名游标分页结果：无下一页时 next_cursor 为 null。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPage<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectList {
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub enabled: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryGet {
    pub project_id: String,
    pub run_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub work_item_id: Option<String>,
    pub execution_id: Option<String>,
    pub candidate_sha: Option<String>,
    pub kind: Option<EvidenceKind>,
    pub verification: Option<EvidenceVerification>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub work_item_id: Option<String>,
    pub run_id: Option<String>,
    pub state: Option<ExecutionState>,
    pub phase: Option<WorkPhase>,
}
/// Run 管理请求；expected_revision 为运行 CAS 版本，而非需求版本。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunControl {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub run_id: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCancelResult {
    pub run: Run,
    pub outstanding_reconciliation_ids: Vec<String>,
}
/// WorkItem 管理请求；不接受客户端指定目标状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkControl {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub work_item_id: String,
    pub reason: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReconcileOutcome {
    Stopped,
    NoEffect,
    EffectObserved,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionReconcile {
    pub project_id: String,
    pub idempotency_key: String,
    pub execution_id: String,
    pub outcome: ReconcileOutcome,
    pub evidence_ids: Vec<String>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReconcileResult {
    pub reconciliation_state: String,
    pub execution: Execution,
    pub work_item: WorkItem,
    pub run: Run,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DecisionStatus {
    Open,
    Resolved,
    Cancelled,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub item_id: String,
    pub execution_id: String,
    pub question: String,
    pub options: Vec<DecisionOption>,
    pub allow_free_text: bool,
    pub status: DecisionStatus,
    pub response: Option<Value>,
    pub requested_by: String,
    pub resolved_by: Option<String>,
    pub revision: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionResolve {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub decision_id: String,
    pub option_id: Option<String>,
    pub free_text: Option<String>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionResult {
    pub decision: Decision,
    pub work_item: Option<WorkItem>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub run_id: Option<String>,
    pub work_item_id: Option<String>,
    pub status: Option<DecisionStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutorList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub phase: Option<WorkPhase>,
    pub enabled: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub status: Option<RequirementStatus>,
    pub external_ref: Option<String>,
    #[schemars(range(min = 0, max = 100))]
    pub priority: Option<u8>,
    pub updated_since: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HistoryKind {
    Versions,
    Runs,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementHistory {
    pub project_id: String,
    pub requirement_id: String,
    pub kind: HistoryKind,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum HistoryPage {
    Versions {
        items: Vec<RequirementVersion>,
        next_cursor: Option<String>,
    },
    Runs {
        items: Vec<Run>,
        next_cursor: Option<String>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkItemList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub run_id: Option<String>,
    pub requirement_id: Option<String>,
    pub phase: Option<WorkPhase>,
    pub state: Option<WorkState>,
    pub eligible_only: Option<bool>,
    pub capabilities: Option<Vec<String>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkItemGet {
    pub project_id: String,
    pub work_item_id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkItemDetails {
    pub work_item: WorkItem,
    pub latest_execution: Option<Execution>,
    pub dependency_outputs: Vec<DependencyOutput>,
    pub findings: Vec<Finding>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionGet {
    pub project_id: String,
    pub execution_id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionDetails {
    pub execution: Execution,
    pub reconciliation_state: String,
    pub evidence_summary: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub work_item_id: Option<String>,
    pub target_sha: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub work_item_id: Option<String>,
    pub status: Option<FindingStatus>,
    pub severity: Option<Severity>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditList {
    pub project_id: String,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub aggregate_type: Option<String>,
    pub aggregate_id: Option<String>,
    pub after_seq: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditEvent {
    pub seq: String,
    pub project_id: String,
    pub aggregate_type: String,
    pub aggregate_id: String,
    pub event_type: String,
    pub actor_id: String,
    pub request_id: String,
    pub occurred_at: String,
    pub payload: Value,
}
/// Internal storage-neutral records. Not MCP request DTOs.
pub mod records {
    use super::*;
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PagePosition {
        pub time: i64,
        pub id: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DecisionRow {
        pub id: String,
        pub project_id: String,
        pub run_id: String,
        pub work_item_id: String,
        pub execution_id: String,
        pub question: String,
        pub options_json: String,
        pub allow_free_text: bool,
        pub state: String,
        pub response_json: Option<String>,
        pub requested_by: String,
        pub resolved_by: Option<String>,
        pub revision: i64,
        pub created_at_ms: i64,
        pub resolved_at_ms: Option<i64>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ExecutorListRow {
        pub principal_id: String,
        pub display_name: String,
        pub engine: String,
        pub model_label: Option<String>,
        pub capabilities_json: String,
        pub enabled: bool,
        pub revision: i64,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct AuditRow {
        pub seq: i64,
        pub project_id: String,
        pub aggregate_type: String,
        pub aggregate_id: String,
        pub event_type: String,
        pub actor_id: String,
        pub request_id: String,
        pub occurred_at_ms: i64,
        pub payload_json: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DeliveryRow {
        pub id: String,
        pub project_id: String,
        pub run_id: String,
        pub work_item_id: String,
        pub candidate_epoch: i64,
        pub candidate_sha: String,
        pub target_ref: String,
        pub expected_target_sha: String,
        pub mode: String,
        pub state: String,
        pub authorized_by: String,
        pub confirmed_by: Option<String>,
        pub external_ref: Option<String>,
        pub observed_sha: Option<String>,
        pub reason: String,
        pub revision: i64,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
        pub ended_at_ms: Option<i64>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Principal {
        pub id: String,
        pub kind: String,
        pub display_name: String,
        pub enabled: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ExecutorProfileRow {
        pub principal_id: String,
        pub engine: String,
        pub model_label: Option<String>,
        pub capabilities_json: String,
        pub enabled: bool,
        pub revision: i64,
        pub updated_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LiveExecutionRow {
        pub id: String,
        pub project_id: String,
        pub work_item_id: String,
        pub phase: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ProjectRow {
        pub id: String,
        pub slug: String,
        pub name: String,
        pub repository_url: String,
        pub target_ref: String,
        pub enabled: bool,
        pub policy_version: i64,
        pub revision: i64,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct PolicyRow {
        pub project_id: String,
        pub version: i64,
        pub policy_json: String,
        pub digest: String,
        pub created_by: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RequirementRow {
        pub id: String,
        pub project_id: String,
        pub external_ref: Option<String>,
        pub head_version: i64,
        pub revision: i64,
        pub created_by: String,
        pub created_at_ms: i64,
        pub updated_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct VersionRow {
        pub repository_base_json: Option<String>,
        pub project_id: String,
        pub requirement_id: String,
        pub version: i64,
        pub title: String,
        pub body_markdown: String,
        pub acceptance_json: String,
        pub references_json: String,
        pub priority: i64,
        pub content_sha256: String,
        pub created_by: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RunRow {
        pub repository_base_json: Option<String>,
        pub id: String,
        pub project_id: String,
        pub requirement_id: String,
        pub requirement_version: i64,
        pub policy_version: i64,
        pub run_no: i64,
        pub base_sha: String,
        pub delivery_item_id: String,
        pub state: String,
        pub revision: i64,
        pub created_at_ms: i64,
        pub ended_at_ms: Option<i64>,
        pub has_execution: bool,
        pub base_verified: bool,
        pub policy_digest: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct WorkRow {
        pub id: String,
        pub project_id: String,
        pub run_id: String,
        pub plan_key: String,
        pub role: String,
        pub title: String,
        pub instructions: String,
        pub criterion_ids_json: String,
        pub allowed_paths_json: String,
        pub required_capabilities_json: String,
        pub phase_required_capabilities_json: Option<String>,
        pub resource_keys_json: String,
        pub priority: i64,
        pub phase: String,
        pub state: String,
        pub block_reason: Option<String>,
        pub paused_from: Option<String>,
        pub candidate_epoch: i64,
        pub candidate_sha: Option<String>,
        pub fence_seq: i64,
        pub revision: i64,
        pub available_at_ms: i64,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ClaimPosition {
        pub priority: i64,
        pub available_at_ms: i64,
        pub created_at_ms: i64,
        pub id: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ExecutionRow {
        pub id: String,
        pub project_id: String,
        pub work_item_id: String,
        pub phase: String,
        pub attempt_no: i64,
        pub fence: i64,
        pub principal_id: String,
        pub engine: Option<String>,
        pub model_label: Option<String>,
        pub state: String,
        pub lease_duration_ms: i64,
        pub leased_at_ms: i64,
        pub lease_expires_at_ms: i64,
        pub hard_deadline_ms: i64,
        pub heartbeat_seq: i64,
        pub last_heartbeat_at_ms: Option<i64>,
        pub candidate_epoch: i64,
        pub candidate_sha: Option<String>,
        pub work_ref: String,
        pub external_ref: Option<String>,
        pub outcome_code: Option<String>,
        pub summary: Option<String>,
        pub ended_at_ms: Option<i64>,
        pub reconciliation_state: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CandidateSource {
        pub created_at_ms: i64,
        pub sha: String,
        pub epoch: i64,
        pub development_execution_id: String,
        pub created_by: String,
        pub work_ref: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CandidateRow {
        pub project_id: String,
        pub work_item_id: String,
        pub epoch: i64,
        pub sha: String,
        pub development_execution_id: String,
        pub created_by: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ProviderHeadRow {
        pub project_id: String,
        pub work_item_id: String,
        pub candidate_epoch: i64,
        pub candidate_sha: String,
        pub kind: String,
        pub source: String,
        pub check_key: String,
        pub provider_subject: String,
        pub provider_revision: i64,
        pub conclusion: String,
        pub sha256: Option<String>,
        pub verified_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct EvidenceRow {
        pub id: String,
        pub project_id: String,
        pub work_item_id: String,
        pub execution_id: Option<String>,
        pub candidate_epoch: i64,
        pub candidate_sha: Option<String>,
        pub kind: String,
        pub source: String,
        pub check_key: Option<String>,
        pub external_ref: Option<String>,
        pub uri: Option<String>,
        pub sha256: Option<String>,
        pub conclusion: String,
        pub metadata_json: String,
        pub verification: String,
        pub source_check_ref: Option<String>,
        pub provider_subject: Option<String>,
        pub provider_revision: Option<i64>,
        pub verified_by: Option<String>,
        pub verified_at_ms: Option<i64>,
        pub created_by: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ReviewRow {
        pub id: String,
        pub project_id: String,
        pub work_item_id: String,
        pub execution_id: String,
        pub candidate_epoch: i64,
        pub target_sha: String,
        pub reviewer_id: String,
        pub verdict: String,
        pub summary: String,
        pub criterion_results_json: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct FindingRow {
        pub id: String,
        pub project_id: String,
        pub work_item_id: String,
        pub origin_review_id: String,
        pub origin_epoch: i64,
        pub severity: String,
        pub fingerprint: String,
        pub location: Option<String>,
        pub description: String,
        pub reproduction: Option<String>,
        pub status: String,
        pub resolution_review_id: Option<String>,
        pub resolution_sha: Option<String>,
        pub created_at_ms: i64,
        pub resolved_at_ms: Option<i64>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ReceiptRow {
        pub principal_id: String,
        pub scope_key: String,
        pub project_id: Option<String>,
        pub tool_name: String,
        pub idempotency_key: String,
        pub request_sha256: String,
        pub result_json: String,
        pub created_at_ms: i64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct EventRow {
        pub project_id: Option<String>,
        pub aggregate_type: String,
        pub aggregate_id: String,
        pub event_type: String,
        pub actor_id: String,
        pub request_id: String,
        pub payload: Value,
        pub occurred_at_ms: i64,
    }
}

/// Full successful business response; mutations persist it verbatim for replay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiSuccess<T> {
    pub api_version: String,
    pub request_id: String,
    pub server_time: String,
    #[schemars(schema_with = "true_schema")]
    pub ok: bool,
    pub result: T,
}
/// Safe business error response, not a transport protocol error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiFailure {
    pub api_version: String,
    pub request_id: String,
    pub server_time: String,
    #[schemars(schema_with = "false_schema")]
    pub ok: bool,
    pub error: ControlError,
}
/// Disjoint output schema for a tool's success or business error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ApiEnvelope<T> {
    Success(ApiSuccess<T>),
    Failure(ApiFailure),
}
fn true_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"boolean","const":true})
}
fn false_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"boolean","const":false})
}

/// Local, trusted deployment provisioning only. Not deserializable from MCP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHuman {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
}

/// Trusted local provisioning for an executor (not a tool or self-registration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalExecutor {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
}
