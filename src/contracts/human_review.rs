//! Typed commands and responses for the interactive reviewer.
use super::v1::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanClaim {
    pub project_id: String,
    pub work_item_id: String,
    pub idempotency_key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewEvidencePage {
    pub project_id: String,
    pub execution_id: String,
    pub cursor: String,
}

#[derive(Serialize)]
pub struct ReviewPacket {
    pub execution: Execution,
    pub criteria: Vec<AcceptanceCriterion>,
    pub evidence: Vec<Evidence>,
    pub next_cursor: Option<String>,
    pub findings: Vec<Value>,
}
pub enum ReviewClaimError {
    NotClaimed(String),
    Revoked,
    Business(ControlError),
}
impl From<ControlError> for ReviewClaimError {
    fn from(value: ControlError) -> Self {
        Self::Business(value)
    }
}
