use super::*;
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
    #[serde(default)]
    pub review: ReviewPolicy,
    pub delivery: DeliveryPolicy,
    pub resource_policy: ResourcePolicy,
    /// Present for the AI-native workflow: DEVELOP → REVIEW → VALIDATE (Test) → DELIVER.
    /// Existing immutable policy snapshots without this field retain their original order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<WorkflowPolicy>,
}
/// Same-agent execution is the default; opt in when a distinct tester is required.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowPolicy {
    #[serde(default)]
    pub independent_test: bool,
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
impl Default for ReviewPolicy {
    fn default() -> Self {
        Self {
            min_distinct_approvals: 1,
            blocking_severities: vec![Severity::Blocker, Severity::High],
            independent: false,
        }
    }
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
    /// Optional explicit conversion of one quiescent, legacy run under the same owner CAS.
    /// Ordinary policy updates never change frozen run snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrate_run: Option<WorkflowRunMigration>,
    /// 修改原因，非空且最多 4096 UTF-8 字节。
    #[schemars(length(min = 1, max = 4096))]
    pub reason: String,
}
/// A separately named, owner-confirmed migration. Preserve the run and all existing evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowRunMigration {
    pub run_id: String,
    pub expected_run_revision: String,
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
