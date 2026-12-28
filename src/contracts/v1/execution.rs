use super::*;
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
