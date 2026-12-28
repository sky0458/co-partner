use super::*;
/// Full successful business response; mutations persist it verbatim for replay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiSuccess<T> {
    pub api_version: String,
    pub request_id: String,
    pub server_time: String,
    #[schemars(schema_with = "true_schema")]
    pub ok: bool,
    pub result: T,
}
/// Safe business error response, not a transport protocol error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiFailure {
    pub api_version: String,
    pub request_id: String,
    pub server_time: String,
    #[schemars(schema_with = "false_schema")]
    pub ok: bool,
    pub error: ControlError,
}
/// Disjoint output schema for a tool's success or business error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ApiEnvelope<T> {
    Success(ApiSuccess<T>),
    Failure(ApiFailure),
}
pub(super) fn true_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"boolean","const":true})
}
pub(super) fn false_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"boolean","const":false})
}

/// Local, trusted deployment provisioning only. Not deserializable from MCP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHuman {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
}

/// Trusted local provisioning for an executor (not a tool or self-registration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalExecutor {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
}
