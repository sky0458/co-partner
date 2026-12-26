//! Shared identity contracts. Never serialize or derive Debug for secret inputs.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum IdentityError {
    InvalidRequest,
    AccessDenied,
    TemporarilyUnavailable,
}
impl IdentityError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::AccessDenied => "access_denied",
            Self::TemporarilyUnavailable => "temporarily_unavailable",
        }
    }
}
pub type IdentityResult<T> = Result<T, IdentityError>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientRegistration {
    pub invitation: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub defer_key: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirstKeyRequest {
    pub client_id: String,
    pub receipt: String,
}
pub struct KeyIdentity {
    pub principal_id: String,
    pub expires_at: i64,
    pub read_only: bool,
}
pub struct LocalNativeAccount {
    pub login: String,
    pub display: String,
    pub password: String,
    pub bind_owner: Option<OwnerBinding>,
    pub admin: bool,
}
#[derive(Serialize, PartialEq, Eq)]
pub struct OwnerBinding {
    pub principal_id: String,
    pub display_name: String,
    pub issuer: String,
    pub subject: String,
    pub projects: Vec<String>,
}
/// Credential receipt: never Debug or Serialize; only genuine local TTY may display recovery.
pub struct NativeEnrollmentReceipt {
    pub principal_id: String,
    pub recovery_code: Option<String>,
    pub credential_checkpoint: String,
}
#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct NativeAccountPreview {
    pub login: String,
    pub principal_id: String,
    pub display_name: String,
    pub issuer: String,
    pub subject: String,
    pub projects: Vec<String>,
    pub is_admin: bool,
    pub enabled: bool,
    pub recovery_configured: bool,
    pub credential_revision: i64,
    pub restore_locked: bool,
}
pub struct LocalPasswordChange {
    pub expected: NativeAccountPreview,
    pub proof: String,
    pub new_password: String,
    pub recovering: bool,
    pub restore_checkpoint: Option<String>,
}

#[derive(Serialize)]
pub struct NativeCredentialCheckpoint {
    pub principal_id: String,
    pub credential_revision: i64,
    pub checkpoint: String,
}
