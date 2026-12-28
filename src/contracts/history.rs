//! External historical facts, never runnable workflow authority.
use crate::contracts::v1::Policy;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistoryLink {
    #[default]
    Metadata,
    Existing {
        project_id: String,
    },
    CreateTrusted {
        target_ref: String,
        policy: Box<Policy>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExternalStatus {
    Completed,
    CandidateDelivered,
    DeviceUnverified,
    Partial,
    Unknown,
}
impl ExternalStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "COMPLETED",
            Self::CandidateDelivered => "CANDIDATE_DELIVERED",
            Self::DeviceUnverified => "DEVICE_UNVERIFIED",
            Self::Partial => "PARTIAL",
            Self::Unknown => "UNKNOWN",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoricalTaskInput {
    pub key: String,
    pub title: String,
    pub external_status: ExternalStatus,
    pub completed_at: Option<String>,
    pub evidence_at: String,
    pub source: String,
    pub source_url: Option<String>,
    pub commit_sha: Option<String>,
    pub ci_url: Option<String>,
    pub notes: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoricalProjectInput {
    pub key: String,
    pub name: String,
    pub repository_url: Option<String>,
    pub owner_principal_id: String,
    #[serde(default)]
    pub link: HistoryLink,
    pub tasks: Vec<HistoricalTaskInput>,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryBatch {
    pub batch_id: String,
    pub projects: Vec<HistoricalProjectInput>,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryCommit {
    pub preview_id: String,
    pub batch: HistoryBatch,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryArchive {
    pub operation_id: String,
    pub task_id: String,
    pub expected_revision: String,
    pub archived: bool,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct HistoricalProjectRow {
    pub id: String,
    pub key: String,
    pub name: String,
    pub repository_url: Option<String>,
    pub owner_principal_id: String,
    pub linked_project_id: Option<String>,
    pub linked_batch_id: Option<String>,
    pub created_by: String,
    pub batch_id: String,
    pub imported_at_ms: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct HistoricalTaskRow {
    pub id: String,
    pub history_project_id: String,
    pub key: String,
    pub external_status: String,
    pub payload_json: String,
    pub batch_id: String,
    pub imported_by: String,
    pub imported_at_ms: i64,
    pub revision: i64,
    pub archived_at_ms: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPreviewRow {
    pub id: String,
    pub actor_id: String,
    pub batch_id: String,
    pub request_digest: String,
    pub plan_digest: String,
    pub expires_at_ms: i64,
    pub consumed_at_ms: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryBatchRow {
    pub id: String,
    pub actor_id: String,
    pub request_digest: String,
    pub result_json: String,
    pub created_at_ms: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryArchiveRow {
    pub operation_id: String,
    pub task_id: String,
    pub actor_id: String,
    pub request_digest: String,
    pub reason: String,
    pub archived: bool,
    pub revision: i64,
    pub created_at_ms: i64,
}
