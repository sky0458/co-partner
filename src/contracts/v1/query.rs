use super::*;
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
