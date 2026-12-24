//! Read-only workbench wire contract. No identity or executable action is accepted from the UI.
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    Projects,
    Agents,
    Tasks,
    Detail,
    Body,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Observation {
    pub topic: Topic,
    pub project: Option<String>,
    pub requirement: Option<String>,
    /// Body pages are tied to an immutable current requirement revision.
    pub version: Option<String>,
    pub status: Option<String>,
    pub priority: Option<u8>,
    pub agent: Option<String>,
    pub keyword: Option<String>,
    #[serde(default)]
    pub page: u32,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub sort: Ordering,
}
fn default_limit() -> u32 {
    32
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Ordering {
    #[default]
    Recent,
    Priority,
    Title,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct ObservationPage {
    pub rows: Vec<Value>,
    pub meta: Value,
}
