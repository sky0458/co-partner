//! Independent Web JWT session contract. Token material never derives Debug or Serialize.
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize)]
pub struct WebSessionInfo {
    pub session_id: String,
    pub principal_id: String,
    pub display_name: String,
    pub login: String,
    pub admin: bool,
    pub expires_at: i64,
    pub csrf: String,
}
pub struct WebLoginResult {
    pub token: String,
    pub info: WebSessionInfo,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebLogin {
    pub login: String,
    pub password: String,
    pub csrf: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRevoke {
    pub session_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRotate {
    pub current_password: String,
}
