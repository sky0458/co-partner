//! Public enrollment boundary. HTTPS proxy/authority checks apply even for anonymous invites.
//! GET never carries or consumes an invite; this endpoint deliberately only accepts JSON POST.
use super::*;
use crate::contracts::identity::{ClientRegistration, FirstKeyRequest, IdentityError};
use axum::{
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde_json::Value;
fn result(r: Result<Value, IdentityError>) -> Response {
    let out = match r {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(IdentityError::AccessDenied) => (
            StatusCode::UNAUTHORIZED,
            "Invitation or enrollment receipt is invalid or no longer valid.",
        )
            .into_response(),
        Err(IdentityError::InvalidRequest) => StatusCode::BAD_REQUEST.into_response(),
        Err(IdentityError::TemporarilyUnavailable) => {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    };
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        out,
    )
        .into_response()
}
fn guard(h: &HeaderMap, s: &HttpState) -> Result<tokio::sync::OwnedSemaphorePermit, StatusCode> {
    if external_lane(h, s) != Ok(true) || h.contains_key(header::AUTHORIZATION) {
        return Err(StatusCode::FORBIDDEN);
    }
    s.in_flight
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)
}
async fn register(
    State(s): State<HttpState>,
    h: HeaderMap,
    Json(r): Json<ClientRegistration>,
) -> Response {
    let _permit = match guard(&h, &s) {
        Ok(p) => p,
        Err(st) => return st.into_response(),
    };
    result(s.service.identity.register_access_client(r).await)
}
async fn first(
    State(s): State<HttpState>,
    h: HeaderMap,
    Json(r): Json<FirstKeyRequest>,
) -> Response {
    let _permit = match guard(&h, &s) {
        Ok(p) => p,
        Err(st) => return st.into_response(),
    };
    result(s.service.identity.first_access_key(r).await)
}
pub(super) fn routes(s: HttpState) -> Router {
    Router::new()
        .route("/api/clients/register", post(register))
        .route("/api/clients/first-key", post(first))
        .layer(DefaultBodyLimit::max(2048))
        .with_state(s)
}
