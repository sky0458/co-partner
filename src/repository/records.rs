//! Internal database records.
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
pub struct ExternalClosureRow {
    pub id: String,
    pub project_id: String,
    pub requirement_id: String,
    pub requirement_version: i64,
    pub disposition: String,
    pub reason: String,
    pub evidence_refs_json: String,
    pub occurred_at_ms: Option<i64>,
    pub recorded_at_ms: i64,
    pub recorded_by: String,
    pub cancelled_run_id: Option<String>,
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

/// Facts under the same write lock as revocation and session invalidation.
#[derive(Debug, Clone, Copy)]
pub struct PrincipalDisableFacts {
    pub administrator_active: bool,
    pub target_active: bool,
    pub projects_without_other_owner: bool,
    pub last_administrator: bool,
}
