use super::*;
use crate::contracts::human_review::*;
pub(super) fn business_failure(err: crate::contracts::v1::ControlError) -> Response {
    // Domain messages are bounded descriptions; never reflect evidence, credentials or decision text.
    (
        match err.code {
            crate::contracts::v1::ErrorCode::Forbidden => StatusCode::FORBIDDEN,
            crate::contracts::v1::ErrorCode::NotFound => StatusCode::NOT_FOUND,
            crate::contracts::v1::ErrorCode::AuthenticationRequired => StatusCode::UNAUTHORIZED,
            crate::contracts::v1::ErrorCode::InvalidArgument
            | crate::contracts::v1::ErrorCode::LimitExceeded => StatusCode::BAD_REQUEST,
            _ if err.retryable => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::CONFLICT,
        },
        Json(json!({"code":err.code,"message":err.message})),
    )
        .into_response()
}
pub(super) async fn human_review_claim(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<HumanClaim>,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match d.http.service.review.claim(&auth.actor, cmd).await {
        Ok(v) => Json(v).into_response(),
        Err(ReviewClaimError::NotClaimed(reason)) => (
            StatusCode::CONFLICT,
            Json(json!({"code":"NOT_CLAIMED","message":reason})),
        )
            .into_response(),
        Err(ReviewClaimError::Revoked) => (
            StatusCode::CONFLICT,
            Json(json!({"code":"EXECUTION_REVOKED","message":"审核租约不再有效。"})),
        )
            .into_response(),
        Err(ReviewClaimError::Business(e)) => business_failure(e),
    }
}
pub(super) async fn human_review_evidence(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<ReviewEvidencePage>,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match d.http.service.review.evidence_page(&auth.actor, cmd).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => business_failure(e),
    }
}
pub(super) async fn human_review_renew(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<crate::contracts::v1::ExecutionHeartbeat>,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match d.http.service.review.renew(&auth.actor, cmd).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => business_failure(e),
    }
}
pub(super) async fn human_review_submit(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<crate::contracts::v1::ReviewSubmit>,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match d.http.service.review.submit(&auth.actor, cmd).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => business_failure(e),
    }
}
