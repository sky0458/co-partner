//! Read-only workbench wire contract. No identity or executable action is accepted from the UI.
use serde::{Deserialize, Serialize};
use serde_json::Value;
/// Existing physical WS frame cap; it is never enlarged for valid wide observations.
pub const OBSERVE_FRAME_BYTES: usize = 768 * 1024;
/// A logical page has bounded serialized size. Wide pages are transferred transactionally in parts.
pub const OBSERVE_PACKET_BYTES: usize = 4 * 1024 * 1024;
pub const OBSERVE_PART_BYTES: usize = 256 * 1024;
pub const OBSERVE_CACHE_BYTES: usize = 12 * 1024 * 1024;
/// Shared serialized cache plus per-row accounting allowance across all observation sockets.
pub const OBSERVE_GLOBAL_CACHE_BYTES: usize = 32 * 1024 * 1024;
/// Limit simultaneous DB projection, JSON assembly and output batches.
pub const OBSERVE_IN_FLIGHT: usize = 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    Projects,
    Executors,
    Tasks,
    Detail,
    Body,
    Inbox,
    HistoryProjects,
    HistoryTasks,
    HistoryDetail,
    WebSessions,
    ManageClients,
    ManageKeys,
    ManageClientInvitations,
    ManageProject,
    ManageMembers,
    ManageRequirement,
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
    #[serde(default)]
    pub priority_band: Option<String>,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub include_archived: bool,
    #[serde(default)]
    pub board: bool,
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
