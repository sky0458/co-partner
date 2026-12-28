use super::*;
/// Server-created authentication context. Deliberately not deserializable from tool input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthContext {
    pub principal_id: String,
    pub global_admin: bool,
    pub request_id: String,
    /// Server-verified Web session identifier; never accepted from MCP input.
    pub web_session_id: Option<String>,
}

/// 站点受信来源与资源地址；不包含凭据。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteProfile {
    pub issuer: String,
    pub resource: String,
    pub origin: String,
}
/// Reserved internal scheduler identity, provisioned only by the trusted persistence bootstrap.
pub const LEASE_REAPER_PRINCIPAL: &str = "00000000-0000-4000-8000-0000000000ff";

/// Stable API error identifiers. Technical diagnostics remain server-side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidArgument,
    LimitExceeded,
    AuthenticationRequired,
    Forbidden,
    NotFound,
    AlreadyExists,
    RevisionConflict,
    IdempotencyConflict,
    InvalidTransition,
    ActiveExecution,
    ProjectDisabled,
    RunPaused,
    DependencyUnmet,
    PlanInvalid,
    PlanCycle,
    PlanFrozen,
    LeaseExpired,
    StaleFence,
    ExecutionRevoked,
    HeartbeatSequenceConflict,
    CandidateMismatch,
    EvidenceRequired,
    EvidenceUnverified,
    ReviewConflict,
    ReviewIndependenceRequired,
    FindingUnresolved,
    DecisionRequired,
    ReconciliationRequired,
    DeliveryGateFailed,
    RetryLimitReached,
    CursorInvalid,
    CursorExpired,
    DbBusy,
    ServiceUnavailable,
    InternalError,
}

/// A safe, technology-neutral business error; no raw SQL, path, token or stack trace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ControlError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub details: BTreeMap<String, String>,
}
pub type ControlResult<T> = Result<T, ControlError>;
