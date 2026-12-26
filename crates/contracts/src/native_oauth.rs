//! Transport neutral OAuth contracts; secrets are intentionally never Debug/Serialize.
use serde::Serialize;
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum OAuthError {
    InvalidRequest,
    InvalidClient,
    // Internal-only diagnostics. All of these map to the same wire error.
    ClientIdShape,
    ClientNotRegistered,
    ClientDisabled,
    ClientCredentialShape,
    ClientCredentialMismatch,
    ClientCredentialMethod,
    ClientGrantFields,
    ClientGrantType,
    InvalidGrant,
    InvalidScope,
    InvalidTarget,
    UnsupportedGrantType,
    AccessDenied,
    TemporarilyUnavailable,
}
impl OAuthError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidClient
            | Self::ClientIdShape
            | Self::ClientNotRegistered
            | Self::ClientDisabled
            | Self::ClientCredentialShape
            | Self::ClientCredentialMismatch
            | Self::ClientCredentialMethod
            | Self::ClientGrantFields
            | Self::ClientGrantType => "invalid_client",
            Self::InvalidGrant => "invalid_grant",
            Self::InvalidScope => "invalid_scope",
            Self::InvalidTarget => "invalid_target",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::AccessDenied => "access_denied",
            Self::TemporarilyUnavailable => "temporarily_unavailable",
        }
    }
}
pub type OAuthResult<T> = Result<T, OAuthError>;
pub struct AuthorizationRequest {
    pub client_id: String,
    pub redirect_uri: String,
    pub resource: String,
    pub scope: String,
    pub state: String,
    pub challenge: String,
    pub challenge_method: String,
    pub response_type: String,
}
pub struct AuthorizationPage {
    pub cookie: String,
    pub csrf: String,
    pub client_id: String,
    pub scope: String,
}
pub struct AuthorizationDecision {
    pub cookie: String,
    pub csrf: String,
    pub login: String,
    pub password: String,
    pub approve: bool,
}
pub struct AuthorizationRedirect {
    pub location: String,
}
pub struct ClientAuthentication {
    pub client_id: String,
    pub secret: Option<String>,
}
pub struct TokenRequest {
    pub client: ClientAuthentication,
    pub grant_type: String,
    pub resource: Option<String>,
    pub code: Option<String>,
    pub redirect_uri: Option<String>,
    pub verifier: Option<String>,
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
}
#[derive(Serialize)]
pub struct TokenReply {
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    pub scope: String,
}
pub struct OAuthIdentity {
    pub principal_id: String,
    pub global_admin: bool,
    pub expires_at: i64,
}
pub struct LocalNativeAccount {
    pub login: String,
    pub display: String,
    pub password: String,
    pub bind_owner: Option<OwnerBinding>,
    pub admin: bool,
}
pub struct LocalNativeClient {
    pub client_id: String,
    pub redirect_uri: Option<String>,
    pub grantor_id: Option<String>,
    pub actor_id: String,
    pub client_type: String,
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
