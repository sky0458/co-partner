use super::*;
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
