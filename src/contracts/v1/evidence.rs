use super::*;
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
