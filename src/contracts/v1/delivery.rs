use super::*;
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
