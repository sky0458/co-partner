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
}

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
    pub idempotency_key: String,
    pub slug: String,
    pub name: String,
    pub repository_url: String,
    pub target_ref: String,
    pub owner_principal_id: String,
    pub policy: Policy,
}
/// Project snapshot in MCP v1 (integers represented as canonical strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub id: String,
    pub slug: String,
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
    pub id: String,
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
/// Create a draft requirement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementCreate {
    pub project_id: String,
    pub idempotency_key: String,
    pub external_ref: Option<String>,
    pub title: String,
    pub body_markdown: String,
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    pub references: Vec<RequirementReference>,
    pub priority: Option<u8>,
}
/// Update creates a new immutable content version, never changes a frozen run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementUpdate {
    pub project_id: String,
    pub idempotency_key: String,
    pub expected_revision: String,
    pub requirement_id: String,
    pub title: String,
    pub body_markdown: String,
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    pub references: Vec<RequirementReference>,
    pub priority: Option<u8>,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementGet {
    pub project_id: String,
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
    pub id: String,
    pub project_id: String,
    pub requirement_id: String,
    pub requirement_version: String,
    pub run_no: String,
    pub policy_version: String,
    pub policy_digest: String,
    pub base_sha: String,
    pub state: RunState,
    pub revision: String,
    pub delivery_item_id: String,
    pub created_at: String,
    pub ended_at: Option<String>,
}

/// Internal storage-neutral records. Not MCP request DTOs.
pub mod records {
    use super::*;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Principal {
        pub id: String,
        pub kind: String,
        pub enabled: bool,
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
        pub policy_digest: String,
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
        pub project_id: String,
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
