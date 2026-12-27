//! Authenticated browser observation, intentionally separate from MCP write operations.
use super::{HttpAuthorization, HttpState};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use chrono::Utc;
use co_partner_contracts::observer::{
    Observation, ObservationPage, OBSERVE_CACHE_BYTES, OBSERVE_FRAME_BYTES, OBSERVE_PACKET_BYTES,
    OBSERVE_PART_BYTES,
};
use co_partner_contracts::observer::{OBSERVE_GLOBAL_CACHE_BYTES, OBSERVE_IN_FLIGHT};
use co_partner_contracts::{v1::AuthContext, web_session::*};
use co_partner_service::ControlService;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering as AtomicOrdering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use uuid::Uuid;
#[derive(Clone)]
struct Desk {
    http: HttpState,
    tickets: Arc<Mutex<HashMap<Uuid, Ticket>>>,
    sockets: Arc<tokio::sync::Semaphore>,
    per_user: Arc<Mutex<HashMap<String, std::sync::Weak<tokio::sync::Semaphore>>>>,
    assets: Arc<PathBuf>,
    cache_budget: Arc<AtomicUsize>,
    query_gate: Arc<tokio::sync::Semaphore>,
}
const OBSERVE_PROTOCOL: &str = "co-partner.observe.v1";
const TICKET_BUDGET: usize = 256;
const SUBJECT_TICKET_BUDGET: usize = 16;
const TICKET_TTL: Duration = Duration::from_secs(20);
/// A single browser connection attempt. No ambient cookie identifies the actor.
struct Ticket {
    deadline: Instant,
    auth: HttpAuthorization,
    proof: Option<Uuid>,
}
pub(super) fn routes(http: HttpState, path: PathBuf) -> Result<Router, String> {
    if !path.is_absolute()
        || path.canonicalize().ok().as_ref() != Some(&path)
        || !path.join("index.html").is_file()
    {
        return Err("Workbench static directory or index unavailable.".into());
    }
    let d = Desk {
        http: http.clone(),
        tickets: Default::default(),
        sockets: Arc::new(tokio::sync::Semaphore::new(32)),
        per_user: Default::default(),
        assets: Arc::new(path),
        cache_budget: Arc::new(AtomicUsize::new(0)),
        query_gate: Arc::new(tokio::sync::Semaphore::new(OBSERVE_IN_FLIGHT)),
    };
    Ok(Router::new()
        .route("/ui/session", post(ticket).delete(cancel_ticket))
        .route(
            "/ui/web/logout",
            post(web_logout).layer(DefaultBodyLimit::max(128)),
        )
        .route(
            "/ui/web/revoke",
            post(web_revoke).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/ui/web/rotate",
            post(web_rotate).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/ui/manage/identity", post(identity_mutation))
        .route("/ui/manage/business", post(business_mutation))
        .route(
            "/ui/manage/history-preview",
            post(history_preview).layer(DefaultBodyLimit::max(512 * 1024)),
        )
        .route(
            "/ui/manage/history-commit",
            post(history_commit).layer(DefaultBodyLimit::max(512 * 1024)),
        )
        .route(
            "/ui/manage/history-archive",
            post(history_archive).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/ui/account/password", post(change_password))
        .route("/ui/review/claim", post(human_review_claim))
        .route("/ui/review/renew", post(human_review_renew))
        .route("/ui/review/submit", post(human_review_submit))
        .route("/ui/review/evidence", post(human_review_evidence))
        .route_layer(axum::middleware::from_fn_with_state(
            http,
            authenticate_workbench,
        ))
        .route("/ui/web/status", get(web_status))
        .route(
            "/ui/web/login",
            post(web_login).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/ui/setup",
            get(setup_status)
                .post(setup_enroll)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route("/observe", get(upgrade))
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .fallback(get(asset).fallback(|| async { StatusCode::NOT_FOUND }))
        .with_state(d))
}

fn native_site(d: &Desk, h: &HeaderMap) -> bool {
    d.http.service.identity_enabled() && super::external_lane(h, &d.http) == Ok(true)
}
fn management_response(r: Response) -> Response {
    let mut r = r;
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut()
        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    r.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    r.headers_mut()
        .insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    r
}
fn management_error(e: co_partner_contracts::identity::IdentityError) -> Response {
    use co_partner_contracts::identity::IdentityError::*;
    let status = match e {
        TemporarilyUnavailable => StatusCode::TOO_MANY_REQUESTS,
        AccessDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::BAD_REQUEST,
    };
    management_response((status, Json(json!({"error":e.code()}))).into_response())
}
const WEB_COOKIE: &str = "__Host-cp_web_session";
const LOGIN_CSRF_COOKIE: &str = "__Host-cp_login_csrf";
fn unique_cookie(h: &HeaderMap, name: &str) -> Option<String> {
    let mut result = None;
    for header in h.get_all(header::COOKIE).iter() {
        for item in header.to_str().ok()?.split(';') {
            let Some((k, v)) = item.trim().split_once('=') else {
                continue;
            };
            if k == name {
                if result.is_some() || v.is_empty() || v.len() > 4096 {
                    return None;
                }
                result = Some(v.to_owned());
            }
        }
    }
    result
}
fn csrf_header(h: &HeaderMap) -> Option<&str> {
    if h.get_all("x-cp-csrf").iter().count() != 1 {
        return None;
    }
    h.get("x-cp-csrf")?.to_str().ok()
}
fn cookie(r: &mut Response, name: &str, value: &str, ttl: i64) {
    if let Ok(v) = HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={ttl}; Secure; HttpOnly; SameSite=Strict"
    )) {
        r.headers_mut().append(header::SET_COOKIE, v);
    }
}
fn auth_response(status: StatusCode) -> Response {
    management_response(status.into_response())
}
async fn web_status(State(d): State<Desk>, h: HeaderMap) -> Response {
    if h.contains_key(header::AUTHORIZATION) || super::external_lane(&h, &d.http).is_err() {
        return auth_response(StatusCode::FORBIDDEN);
    }
    // Only the configured HTTPS authority may issue a Web session challenge.
    if !native_site(&d, &h) {
        return auth_response(StatusCode::NOT_FOUND);
    }
    if let Some(token) = unique_cookie(&h, WEB_COOKIE) {
        if let Ok(v) = d.http.service.web_validate(&token).await {
            return management_response(
                Json(json!({"authenticated":true,"session":v})).into_response(),
            );
        }
    }
    // Status is also read by every sibling tab after logout. Reusing the same
    // valid HttpOnly challenge prevents a status GET from invalidating another
    // tab's login form; reads do not extend its original ten-minute lifetime.
    if let Some(csrf) = unique_cookie(&h, LOGIN_CSRF_COOKIE).filter(|v| random_id(v).is_some()) {
        return management_response(
            Json(json!({"authenticated":false,"csrf":csrf})).into_response(),
        );
    }
    let csrf = Uuid::new_v4().to_string();
    let mut r =
        management_response(Json(json!({"authenticated":false,"csrf":csrf})).into_response());
    cookie(&mut r, LOGIN_CSRF_COOKIE, &csrf, 600);
    r
}
async fn web_login(State(d): State<Desk>, h: HeaderMap, Json(input): Json<WebLogin>) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || h.contains_key(header::AUTHORIZATION)
        || unique_cookie(&h, LOGIN_CSRF_COOKIE).as_deref() != Some(&input.csrf)
        || csrf_header(&h) != Some(&input.csrf)
        || random_id(&input.csrf).is_none()
    {
        return auth_response(StatusCode::FORBIDDEN);
    }
    let Ok(_permit) = d.http.in_flight.clone().try_acquire_owned() else {
        return auth_response(StatusCode::TOO_MANY_REQUESTS);
    };
    let prior = unique_cookie(&h, WEB_COOKIE);
    let mut r = match d
        .http
        .service
        .web_login(&input.login, input.password, prior.as_deref())
        .await
    {
        Ok(v) => {
            let mut r = management_response(Json(json!({"session":v.info})).into_response());
            cookie(&mut r, WEB_COOKIE, &v.token, 604800);
            r
        }
        Err(e) => management_error(e),
    };
    cookie(&mut r, LOGIN_CSRF_COOKIE, "", 0);
    r
}
async fn authenticate_workbench(
    State(state): State<HttpState>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let lane = super::external_lane(request.headers(), &state);
    if lane != Ok(true)
        || !state.service.identity_enabled()
        || request.headers().contains_key(header::AUTHORIZATION)
        || request.headers().get_all(header::ORIGIN).iter().count() != 1
    {
        return auth_response(StatusCode::FORBIDDEN);
    }
    let Ok(_permit) = state.in_flight.clone().try_acquire_owned() else {
        return auth_response(StatusCode::TOO_MANY_REQUESTS);
    };
    let Some(raw) = unique_cookie(request.headers(), WEB_COOKIE) else {
        return auth_response(StatusCode::UNAUTHORIZED);
    };
    let Ok(v) = state.service.web_validate(&raw).await else {
        return auth_response(StatusCode::UNAUTHORIZED);
    };
    if csrf_header(request.headers()) != Some(&v.csrf) {
        return auth_response(StatusCode::FORBIDDEN);
    }
    let slots = {
        let Ok(mut slots) = state.principals.lock() else {
            return auth_response(StatusCode::SERVICE_UNAVAILABLE);
        };
        slots.retain(|_, v| v.strong_count() > 0);
        if let Some(s) = slots
            .get(&v.principal_id)
            .and_then(std::sync::Weak::upgrade)
        {
            s
        } else {
            let s = Arc::new(tokio::sync::Semaphore::new(8));
            slots.insert(v.principal_id.clone(), Arc::downgrade(&s));
            s
        }
    };
    let Ok(_subject) = slots.try_acquire_owned() else {
        return auth_response(StatusCode::TOO_MANY_REQUESTS);
    };
    let remaining = v
        .expires_at
        .saturating_mul(1000)
        .saturating_sub(Utc::now().timestamp_millis());
    if remaining <= 0 {
        return auth_response(StatusCode::UNAUTHORIZED);
    }
    request.headers_mut().remove(header::COOKIE);
    request.headers_mut().remove("x-cp-csrf");
    request.extensions_mut().insert(HttpAuthorization {
        actor: AuthContext {
            principal_id: v.principal_id,
            global_admin: v.admin,
            request_id: Uuid::new_v4().to_string(),
            web_session_id: Some(v.session_id),
        },
        expires_at: v.expires_at,
        credential: Some(Arc::<str>::from(raw)),
        read_only: false,
    });
    match tokio::time::timeout(
        Duration::from_millis(remaining.min(60_000) as u64),
        next.run(request),
    )
    .await
    {
        Ok(r) => r,
        Err(_) => auth_response(StatusCode::REQUEST_TIMEOUT),
    }
}
async fn web_logout(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
) -> Response {
    let (Some(sid), Some(raw)) = (
        auth.actor.web_session_id.as_deref(),
        auth.credential.as_deref(),
    ) else {
        return auth_response(StatusCode::FORBIDDEN);
    };
    match d.http.service.web_revoke(raw, sid).await {
        Ok(true) => {
            let mut r = auth_response(StatusCode::NO_CONTENT);
            cookie(&mut r, WEB_COOKIE, "", 0);
            cookie(&mut r, LOGIN_CSRF_COOKIE, &Uuid::new_v4().to_string(), 600);
            r
        }
        Ok(false) => auth_response(StatusCode::FORBIDDEN),
        Err(e) => management_error(e),
    }
}
async fn web_revoke(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    Json(input): Json<WebRevoke>,
) -> Response {
    let (Some(_), Some(raw)) = (
        auth.actor.web_session_id.as_deref(),
        auth.credential.as_deref(),
    ) else {
        return auth_response(StatusCode::FORBIDDEN);
    };
    match d.http.service.web_revoke(raw, &input.session_id).await {
        Ok(self_revoked) => {
            let mut r =
                management_response(Json(json!({"self_revoked":self_revoked})).into_response());
            if self_revoked {
                cookie(&mut r, WEB_COOKIE, "", 0);
            }
            r
        }
        Err(e) => management_error(e),
    }
}
async fn web_rotate(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    Json(input): Json<WebRotate>,
) -> Response {
    let (Some(_), Some(raw)) = (
        auth.actor.web_session_id.as_deref(),
        auth.credential.as_deref(),
    ) else {
        return auth_response(StatusCode::FORBIDDEN);
    };
    match d.http.service.web_rotate(raw, input.current_password).await {
        Ok(()) => {
            let mut r = auth_response(StatusCode::NO_CONTENT);
            cookie(&mut r, WEB_COOKIE, "", 0);
            r
        }
        Err(e) => management_error(e),
    }
}
fn setup_cookie(h: &HeaderMap) -> Option<String> {
    let mut result = None;
    for hdr in h.get_all(header::COOKIE).iter() {
        for p in hdr.to_str().ok()?.split(';') {
            if let Some(v) = p.trim().strip_prefix("__Host-cp_setup_csrf=") {
                if result.is_some() {
                    return None;
                };
                result = Some(v.to_owned())
            }
        }
    }
    result
}
async fn setup_status(State(d): State<Desk>, h: HeaderMap) -> Response {
    if !native_site(&d, &h) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let status = match d.http.service.web_setup_status().await {
        Ok(v) => v,
        Err(e) => return management_error(e),
    };
    let csrf = Uuid::new_v4().to_string();
    let mut r = management_response(
        Json(json!({"initialized":status.initialized,"available":status.available,"csrf":csrf}))
            .into_response(),
    );
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "__Host-cp_setup_csrf={csrf}; Path=/; Max-Age=600; Secure; HttpOnly; SameSite=Strict"
        ))
        .expect("uuid cookie"),
    );
    r
}
async fn setup_enroll(
    State(d): State<Desk>,
    h: HeaderMap,
    Json(input): Json<co_partner_contracts::web_admin::WebEnrollment>,
) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || setup_cookie(&h).as_deref() != Some(&input.csrf)
        || random_id(&input.csrf).is_none()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if input.code.len() > 64
        || input.password.len() > 256
        || input.login.len() > 64
        || input.display.len() > 200
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(_permit) = d.http.in_flight.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let mut r = match d.http.service.web_enroll(input).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_error(e),
    };
    r.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "__Host-cp_setup_csrf=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict",
        ),
    );
    r
}
async fn identity_mutation(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<co_partner_contracts::web_admin::IdentityEnvelope>,
) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || !auth.actor.global_admin
        || auth.actor.web_session_id.is_none()
        || !still_authorized(&d.http.service, &auth).await
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = auth.credential.as_deref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    match d.http.service.identity_mutate(token, cmd).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_error(e),
    }
}
async fn history_access(d: &Desk, auth: &HttpAuthorization, h: &HeaderMap) -> bool {
    if !native_site(d, h)
        || !from_site(d, h)
        || !auth.actor.global_admin
        || auth.actor.web_session_id.is_none()
        || !still_authorized(&d.http.service, auth).await
    {
        return false;
    }
    let Some(token) = auth.credential.as_deref() else {
        return false;
    };
    d.http.service.workbench_identity(token).await.as_deref()
        == Ok(auth.actor.principal_id.as_str())
}
async fn history_preview(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<co_partner_contracts::history::HistoryBatch>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d.http.service.history_preview(&auth.actor, input).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
async fn history_commit(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<co_partner_contracts::history::HistoryCommit>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d.http.service.history_commit(&auth.actor, input).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
async fn history_archive(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<co_partner_contracts::history::HistoryArchive>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d.http.service.history_archive(&auth.actor, input).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
async fn business_mutation(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<co_partner_contracts::web_admin::BusinessMutation>,
) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || auth.actor.web_session_id.is_none()
        || auth.credential.is_none()
        || !still_authorized(&d.http.service, &auth).await
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = auth.credential.as_deref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if d.http.service.workbench_identity(token).await.as_deref()
        != Ok(auth.actor.principal_id.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Domain independently verifies principal kind, current project role, CAS and business invariants.
    match d.http.service.web_business(&auth.actor, cmd).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordChange {
    current_password: String,
    new_password: String,
}
async fn change_password(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<PasswordChange>,
) -> Response {
    use co_partner_contracts::identity::IdentityError;
    // Only native bearer-authenticated HUMAN accounts, actual same-site Origin, and current
    // password proof. No recovery request or recovery credential in HTTP.
    if !d.http.service.identity_enabled()
        || auth.actor.web_session_id.is_none()
        || auth.credential.is_none()
        || !from_site(&d, &h)
        || !still_authorized(&d.http.service, &auth).await
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let result = d
        .http
        .service
        .identity_change_authenticated(&auth.actor, cmd.current_password, cmd.new_password)
        .await;
    let status = match result {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(IdentityError::TemporarilyUnavailable) => StatusCode::TOO_MANY_REQUESTS,
        Err(IdentityError::InvalidRequest) => StatusCode::BAD_REQUEST,
        Err(_) => StatusCode::FORBIDDEN,
    };
    let mut r = auth_response(status);
    if status == StatusCode::NO_CONTENT {
        cookie(&mut r, WEB_COOKIE, "", 0);
    }
    r
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HumanClaim {
    project_id: String,
    work_item_id: String,
    idempotency_key: String,
}
fn business_failure(err: co_partner_contracts::v1::ControlError) -> Response {
    // Domain messages are bounded descriptions; never reflect evidence, credentials or decision text.
    (
        match err.code {
            co_partner_contracts::v1::ErrorCode::Forbidden => StatusCode::FORBIDDEN,
            co_partner_contracts::v1::ErrorCode::NotFound => StatusCode::NOT_FOUND,
            co_partner_contracts::v1::ErrorCode::AuthenticationRequired => StatusCode::UNAUTHORIZED,
            co_partner_contracts::v1::ErrorCode::InvalidArgument
            | co_partner_contracts::v1::ErrorCode::LimitExceeded => StatusCode::BAD_REQUEST,
            _ if err.retryable => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::CONFLICT,
        },
        Json(json!({"code":err.code,"message":err.message})),
    )
        .into_response()
}
async fn human_review_claim(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<HumanClaim>,
) -> Response {
    use co_partner_contracts::v1::*;
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let svc = &d.http.service;
    if let Err(e) = svc.check_human_reviewer(&auth.actor, &cmd.project_id).await {
        return business_failure(e);
    }
    let claim = WorkItemClaim {
        project_id: cmd.project_id.clone(),
        idempotency_key: cmd.idempotency_key,
        work_item_id: Some(cmd.work_item_id.clone()),
        phase: Some(WorkPhase::Review),
        capabilities: None,
        lease_seconds: None,
    };
    let assignment = match svc.work_item_claim(&auth.actor, claim).await {
        Ok(ApiSuccess {
            result: ClaimResult::Claimed { assignment, .. },
            ..
        }) => assignment,
        Ok(ApiSuccess {
            result: ClaimResult::NotClaimed { reason, .. },
            ..
        }) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({"code":"NOT_CLAIMED","message":reason})),
            )
                .into_response()
        }
        Err(e) => return business_failure(e),
    };
    // A claim receipt is immutable. After a heartbeat/reload return the current deadline,
    // not the initial receipt; an old fence never revives an ended execution.
    let execution = match svc
        .execution_get(
            &auth.actor,
            ExecutionGet {
                project_id: cmd.project_id.clone(),
                execution_id: assignment.execution.id.clone(),
            },
        )
        .await
    {
        Ok(v)
            if v.execution.actor_id == auth.actor.principal_id
                && v.execution.fence == assignment.execution.fence
                && active_review(&v.execution) =>
        {
            v.execution
        }
        Ok(_) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({"code":"EXECUTION_REVOKED","message":"审核租约不再有效。"})),
            )
                .into_response()
        }
        Err(e) => return business_failure(e),
    };
    let query = EvidenceList {
        project_id: cmd.project_id,
        limit: Some(100),
        cursor: None,
        work_item_id: Some(cmd.work_item_id),
        execution_id: None,
        candidate_sha: assignment.execution.candidate_sha.clone(),
        kind: None,
        verification: Some(EvidenceVerification::Verified),
    };
    let ev = match svc.evidence_list(&auth.actor, query).await {
        Ok(v) => v,
        Err(e) => return business_failure(e),
    };
    Json(json!({"execution":execution,"criteria":assignment.requirement_version.acceptance_criteria.iter().filter(|c|assignment.work_item.criterion_ids.contains(&c.id)).collect::<Vec<_>>(),"evidence":ev.items,"next_cursor":ev.next_cursor,"findings":assignment.unresolved_findings})).into_response()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewEvidencePage {
    project_id: String,
    execution_id: String,
    cursor: String,
}
async fn human_review_evidence(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<ReviewEvidencePage>,
) -> Response {
    use co_partner_contracts::v1::*;
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let service = &d.http.service;
    if let Err(e) = service
        .check_human_reviewer(&auth.actor, &cmd.project_id)
        .await
    {
        return business_failure(e);
    }
    let ex = match service
        .execution_get(
            &auth.actor,
            ExecutionGet {
                project_id: cmd.project_id.clone(),
                execution_id: cmd.execution_id,
            },
        )
        .await
    {
        Ok(x) => x.execution,
        Err(e) => return business_failure(e),
    };
    if ex.actor_id != auth.actor.principal_id || !active_review(&ex) || ex.candidate_sha.is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    match service
        .evidence_list(
            &auth.actor,
            EvidenceList {
                project_id: cmd.project_id,
                limit: Some(100),
                cursor: Some(cmd.cursor),
                work_item_id: Some(ex.work_item_id),
                execution_id: None,
                candidate_sha: ex.candidate_sha,
                kind: None,
                verification: Some(EvidenceVerification::Verified),
            },
        )
        .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => business_failure(e),
    }
}
fn active_review(ex: &co_partner_contracts::v1::Execution) -> bool {
    use co_partner_contracts::v1::{ExecutionState, WorkPhase};
    ex.phase == WorkPhase::Review
        && matches!(ex.state, ExecutionState::Leased | ExecutionState::Running)
        && chrono::DateTime::parse_from_rfc3339(&ex.lease_expires_at)
            .is_ok_and(|d| d.timestamp_millis() > Utc::now().timestamp_millis())
}
async fn human_review_renew(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<co_partner_contracts::v1::ExecutionHeartbeat>,
) -> Response {
    use co_partner_contracts::v1::{ExecutionGet, WorkPhase};
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let svc = &d.http.service;
    if let Err(e) = svc.check_human_reviewer(&auth.actor, &cmd.project_id).await {
        return business_failure(e);
    }
    match svc
        .execution_get(
            &auth.actor,
            ExecutionGet {
                project_id: cmd.project_id.clone(),
                execution_id: cmd.execution_id.clone(),
            },
        )
        .await
    {
        Ok(v)
            if v.execution.phase == WorkPhase::Review
                && v.execution.actor_id == auth.actor.principal_id => {}
        Ok(_) => return StatusCode::FORBIDDEN.into_response(),
        Err(e) => return business_failure(e),
    }
    match svc.execution_heartbeat(&auth.actor, cmd).await {
        Ok(v) => Json(v.result).into_response(),
        Err(e) => business_failure(e),
    }
}
async fn human_review_submit(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<co_partner_contracts::v1::ReviewSubmit>,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !still_authorized(&d.http.service, &auth).await {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Err(e) = d
        .http
        .service
        .check_human_reviewer(&auth.actor, &cmd.project_id)
        .await
    {
        return business_failure(e);
    }
    match d.http.service.review_submit(&auth.actor, cmd).await {
        Ok(v) => Json(v.result).into_response(),
        Err(e) => business_failure(e),
    }
}

fn from_site(d: &Desk, h: &HeaderMap) -> bool {
    h.get_all(header::ORIGIN).iter().count() == 1 && super::external_lane(h, &d.http).is_ok()
}
fn random_id(s: &str) -> Option<Uuid> {
    let id = Uuid::parse_str(s).ok()?;
    (id.get_version_num() == 4 && id.to_string() == s).then_some(id)
}
fn attempt_header(h: &HeaderMap) -> Option<Uuid> {
    let name = "x-co-partner-attempt";
    if h.get_all(name).iter().count() != 1 {
        return None;
    }
    random_id(h.get(name)?.to_str().ok()?)
}
fn prune_tickets(tickets: &mut HashMap<Uuid, Ticket>, now: Instant) {
    tickets.retain(|_, t| t.deadline > now && t.auth.expires_at > Utc::now().timestamp());
}
fn has_ticket_capacity(tickets: &HashMap<Uuid, Ticket>, auth: &HttpAuthorization) -> bool {
    tickets.len() < TICKET_BUDGET
        && tickets
            .values()
            .filter(|t| t.auth.actor.principal_id == auth.actor.principal_id)
            .count()
            < SUBJECT_TICKET_BUDGET
}
async fn ticket(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(attempt) = attempt_header(&h) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(mut m) = d.tickets.lock() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let now = Instant::now();
    prune_tickets(&mut m, now);
    if m.contains_key(&attempt) {
        return StatusCode::CONFLICT.into_response();
    }
    if !has_ticket_capacity(&m, &auth) {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let proof = Uuid::new_v4();
    m.insert(
        attempt,
        Ticket {
            deadline: now + TICKET_TTL,
            auth,
            proof: Some(proof),
        },
    );
    (
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"attempt":attempt.to_string(),"proof":proof.to_string()})),
    )
        .into_response()
}
/// A logout may race with the original POST; a short-lived tombstone prevents later issuance.
async fn cancel_ticket(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(attempt) = attempt_header(&h) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(mut m) = d.tickets.lock() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let now = Instant::now();
    prune_tickets(&mut m, now);
    let capacity = has_ticket_capacity(&m, &auth);
    match m.get_mut(&attempt) {
        Some(t) if t.auth.actor.principal_id == auth.actor.principal_id => t.proof = None,
        Some(_) => return StatusCode::FORBIDDEN.into_response(),
        None if !capacity => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        None => {
            m.insert(
                attempt,
                Ticket {
                    deadline: now + TICKET_TTL,
                    auth,
                    proof: None,
                },
            );
        }
    }
    StatusCode::NO_CONTENT.into_response()
}
fn handshake_proof(h: &HeaderMap) -> Option<(Uuid, Uuid)> {
    if h.get_all(header::SEC_WEBSOCKET_PROTOCOL).iter().count() != 1 {
        return None;
    }
    let mut p = h
        .get(header::SEC_WEBSOCKET_PROTOCOL)?
        .to_str()
        .ok()?
        .split(',')
        .map(str::trim);
    if p.next()? != OBSERVE_PROTOCOL {
        return None;
    }
    let attempt = random_id(p.next()?.strip_prefix("cp-attempt.")?)?;
    let proof = random_id(p.next()?.strip_prefix("cp-proof.")?)?;
    p.next().is_none().then_some((attempt, proof))
}
async fn upgrade(State(d): State<Desk>, h: HeaderMap, uri: Uri, ws: WebSocketUpgrade) -> Response {
    if uri.query().is_some() || !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some((attempt, proof)) = handshake_proof(&h) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    // Under the lock, check exact attempt, proof and authorization lifetime and consume it once.
    // Keep a tombstone until expiry; never issue another proof for an already used attempt.
    let auth = match d.tickets.lock() {
        Ok(mut m) => {
            prune_tickets(&mut m, Instant::now());
            m.get_mut(&attempt).and_then(|t| {
                if t.proof != Some(proof)
                    || (t.auth.actor.web_session_id.is_some()
                        && unique_cookie(&h, WEB_COOKIE).as_deref() != t.auth.credential.as_deref())
                    || super::external_lane(&h, &d.http).ok() != Some(t.auth.credential.is_some())
                {
                    return None;
                }
                t.proof = None;
                Some(t.auth.clone())
            })
        }
        Err(_) => None,
    };
    let Some(auth) = auth else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    // Recheck the principal before accepting even an otherwise valid, recently minted proof.
    if !still_authorized(&d.http.service, &auth).await
        || d.http.service.observation_stamp(&auth.actor).await.is_err()
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(global) = d.sockets.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let Ok(principal) = d.per_user.lock().map(|mut slots| {
        slots.retain(|_, v| v.strong_count() > 0);
        let s = slots.entry(auth.actor.principal_id.clone()).or_default();
        let gate = s
            .upgrade()
            .unwrap_or_else(|| Arc::new(tokio::sync::Semaphore::new(4)));
        *s = Arc::downgrade(&gate);
        gate
    }) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(user) = principal.try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    // Select only the fixed protocol; never echo the proof in the handshake response.
    ws.protocols([OBSERVE_PROTOCOL])
        .max_message_size(8192)
        .max_frame_size(8192)
        .write_buffer_size(4096)
        .max_write_buffer_size(1024 * 1024)
        .on_upgrade(move |socket| async move {
            let _permits = (global, user);
            connection(socket, d.http.service, auth, d.cache_budget, d.query_gate).await
        })
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Command {
    Subscribe {
        id: String,
        request: String,
        query: Box<Observation>,
    },
    Unsubscribe {
        id: String,
    },
    Ping,
}
struct Sub {
    query: Observation,
    request: String,
    previous: Option<ObservationPage>,
    seq: u64,
    previous_bytes: usize,
}
/// Count Serde's exact UTF-8 wire length without retaining a second encoded page.
#[derive(Default)]
struct WireLength(usize);
impl Write for WireLength {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn wire_length<T: Serialize>(v: &T) -> serde_json::Result<usize> {
    let mut counter = WireLength::default();
    serde_json::to_writer(&mut counter, v)?;
    Ok(counter.0)
}

/// Snapshot and delta payloads borrow the pages; materializing an intermediate
/// serde_json::Value would deep-copy wide rows and metadata before encoding them.
#[derive(Serialize)]
struct SnapshotPacket<'a> {
    id: &'a str,
    meta: &'a Value,
    request: &'a str,
    rows: &'a [Value],
    seq: u64,
    #[serde(rename = "type")]
    kind: &'static str,
    version: u64,
}
#[derive(Serialize)]
struct DeltaPacket<'a> {
    base: u64,
    id: &'a str,
    meta: &'a Value,
    order: Vec<&'a Value>,
    remove: Vec<&'a str>,
    request: &'a str,
    seq: u64,
    #[serde(rename = "type")]
    kind: &'static str,
    upsert: Vec<&'a Value>,
    version: u64,
}

fn packet(
    id: &str,
    sub: &mut Sub,
    page: ObservationPage,
    wire_page_bytes: usize,
) -> serde_json::Result<Option<String>> {
    if sub.previous.as_ref() == Some(&page) {
        return Ok(None);
    }
    sub.seq += 1;
    let seq = sub.seq;
    let wire = if let Some(old) = sub.previous.as_ref() {
        fn index(rows: &[Value]) -> BTreeMap<&str, &Value> {
            rows.iter()
                .filter_map(|r| Some((r["id"].as_str()?, r)))
                .collect()
        }
        let old = index(&old.rows);
        let new = index(&page.rows);
        let remove = old
            .keys()
            .filter(|id| !new.contains_key(*id))
            .copied()
            .collect();
        let upsert = page
            .rows
            .iter()
            .filter(|r| {
                r["id"]
                    .as_str()
                    .is_some_and(|id| old.get(id).copied() != Some(*r))
            })
            .collect();
        let order = page.rows.iter().map(|r| &r["id"]).collect();
        serde_json::to_string(&DeltaPacket {
            base: seq - 1,
            id,
            meta: &page.meta,
            order,
            remove,
            request: &sub.request,
            seq,
            kind: "delta",
            upsert,
            version: seq,
        })?
    } else {
        // A snapshot adds only bounded tags and sequence fields to the counted
        // page. Reserve once to avoid growing/copying a large serialization buffer.
        let mut bytes = Vec::with_capacity(
            wire_page_bytes
                .saturating_add(512)
                .min(OBSERVE_PACKET_BYTES),
        );
        serde_json::to_writer(
            &mut bytes,
            &SnapshotPacket {
                id,
                meta: &page.meta,
                request: &sub.request,
                rows: &page.rows,
                seq,
                kind: "snapshot",
                version: seq,
            },
        )?;
        String::from_utf8(bytes).expect("serde_json emits valid UTF-8")
    };
    sub.previous = Some(page);
    Ok(Some(wire))
}
async fn send(s: &mut WebSocket, v: Value) -> bool {
    send_text(s, v.to_string()).await
}
async fn send_text(s: &mut WebSocket, t: String) -> bool {
    t.len() <= OBSERVE_FRAME_BYTES
        && matches!(
            tokio::time::timeout(Duration::from_secs(2), s.send(Message::Text(t.into()))).await,
            Ok(Ok(()))
        )
}
/// Split the serialized logical packet at Unicode boundaries. The original JSON text
/// contains no raw controls, so escaping a <=256KiB part into its JSON envelope is
/// at most 2x, comfortably below the existing 768KiB frame cap.
fn packet_pieces(t: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < t.len() {
        let mut end = (start + OBSERVE_PART_BYTES).min(t.len());
        while !t.is_char_boundary(end) {
            end -= 1;
        }
        pieces.push(&t[start..end]);
        start = end;
    }
    pieces
}
fn encode_part(
    id: &str,
    request: &str,
    seq: u64,
    index: usize,
    count: usize,
    bytes: usize,
    part: &str,
) -> String {
    #[derive(Serialize)]
    struct Part<'a> {
        bytes: usize,
        count: usize,
        data: &'a str,
        id: &'a str,
        index: usize,
        request: &'a str,
        seq: u64,
        #[serde(rename = "type")]
        kind: &'static str,
    }
    serde_json::to_string(&Part {
        bytes,
        count,
        data: part,
        id,
        index,
        request,
        seq,
        kind: "part",
    })
    .expect("part consists only of serializable strings and integers")
}
async fn send_packet(s: &mut WebSocket, id: &str, request: &str, seq: u64, t: String) -> bool {
    if t.len() <= OBSERVE_FRAME_BYTES {
        return send_text(s, t).await;
    }
    // Entire batch shares one deadline. Never enqueue unbounded parts for a slow peer.
    let parts = packet_pieces(&t);
    let count = parts.len();
    matches!(
        tokio::time::timeout(Duration::from_secs(2), async {
            for (index, piece) in parts.into_iter().enumerate() {
                let part = encode_part(id, request, seq, index, count, t.len(), piece);
                if part.len() > OBSERVE_FRAME_BYTES
                    || s.send(Message::Text(part.into())).await.is_err()
                {
                    return false;
                }
            }
            true
        })
        .await,
        Ok(true)
    )
}
fn tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
/// Connection-local state. Subscriptions, identity and cached facts never cross peers.
async fn still_authorized(service: &ControlService, auth: &HttpAuthorization) -> bool {
    super::authorization_current(service, auth).await
}

struct ObserverConnection {
    last_introspection: Instant,
    service: ControlService,
    auth: HttpAuthorization,
    subscriptions: BTreeMap<String, Sub>,
    cache_bytes: usize,
    cache_budget: Arc<AtomicUsize>,
    query_gate: Arc<tokio::sync::Semaphore>,
    stamp: Option<(i64, i64)>,
    last_input: Instant,
    rate_window: Instant,
    messages: u16,
    timing: bool,
}
enum Refresh {
    Keep,
    Drop,
    Close,
}
/// Atomically replace this connection's charge; failed increases leave all counters intact.
fn resize_cache(global: &AtomicUsize, current: usize, next: usize) -> bool {
    global
        .try_update(AtomicOrdering::AcqRel, AtomicOrdering::Acquire, |used| {
            used.checked_sub(current)?
                .checked_add(next)
                .filter(|n| *n <= OBSERVE_GLOBAL_CACHE_BYTES)
        })
        .is_ok()
}
impl Drop for ObserverConnection {
    fn drop(&mut self) {
        self.cache_budget
            .fetch_sub(self.cache_bytes, AtomicOrdering::AcqRel);
    }
}
impl ObserverConnection {
    fn set_cache(&mut self, next: usize) -> bool {
        if !resize_cache(&self.cache_budget, self.cache_bytes, next) {
            return false;
        }
        self.cache_bytes = next;
        true
    }
    fn authorized(&self) -> bool {
        Utc::now().timestamp() < self.auth.expires_at
    }
    async fn drop_subscription(
        &mut self,
        s: &mut WebSocket,
        id: &str,
        sub: &Sub,
        code: Value,
    ) -> Refresh {
        let _ = self.set_cache(self.cache_bytes.saturating_sub(sub.previous_bytes));
        if send(
            s,
            json!({"type":"error","id":id,"request":sub.request,"code":code}),
        )
        .await
        {
            Refresh::Drop
        } else {
            Refresh::Close
        }
    }
    async fn frame(&mut self, s: &mut WebSocket, id: &str, sub: &mut Sub) -> Refresh {
        if self.service.identity_enabled()
            && self.auth.credential.is_some()
            && !still_authorized(&self.service, &self.auth).await
        {
            return Refresh::Close;
        }
        // Wait briefly for a globally bounded projection slot, holding it through
        // serialization and send. A busy observer receives an explicit scoped error.
        let Ok(Ok(_permit)) = tokio::time::timeout(
            Duration::from_secs(2),
            self.query_gate.clone().acquire_owned(),
        )
        .await
        else {
            return self
                .drop_subscription(s, id, sub, json!("OBSERVATION_BUSY"))
                .await;
        };
        let start = Instant::now();
        let result = self.service.observe(&self.auth.actor, &sub.query).await;
        if self.timing {
            eprintln!(
                "Observer query {:?} {}us",
                sub.query.topic,
                start.elapsed().as_micros()
            );
        }
        if !self.authorized()
            || (self.auth.actor.web_session_id.is_some()
                && !still_authorized(&self.service, &self.auth).await)
        {
            let _ = send(s, json!({"type":"expired"})).await;
            return Refresh::Close;
        }
        match result {
            Ok(page) => {
                if sub.previous.as_ref() == Some(&page) {
                    return Refresh::Keep;
                }
                let Ok(wire_page_bytes) = wire_length(&page) else {
                    return self
                        .drop_subscription(s, id, sub, json!("INTERNAL_ERROR"))
                        .await;
                };
                // Serialized bytes plus conservative per-row Value/map allocation allowance.
                let page_bytes = wire_page_bytes + page.rows.len() * 1024;
                let remaining = self.cache_bytes.saturating_sub(sub.previous_bytes);
                if wire_page_bytes > OBSERVE_PACKET_BYTES
                    || remaining + page_bytes > OBSERVE_CACHE_BYTES
                {
                    return self
                        .drop_subscription(s, id, sub, json!("LIMIT_EXCEEDED"))
                        .await;
                }
                // Build the same snapshot/delta semantics regardless of physical framing.
                let Ok(wire) = packet(id, sub, page, wire_page_bytes) else {
                    return self
                        .drop_subscription(s, id, sub, json!("INTERNAL_ERROR"))
                        .await;
                };
                if let Some(wire) = wire {
                    if wire.len() > OBSERVE_PACKET_BYTES {
                        return self
                            .drop_subscription(s, id, sub, json!("LIMIT_EXCEEDED"))
                            .await;
                    }
                    if !self.set_cache(remaining + page_bytes) {
                        return self
                            .drop_subscription(s, id, sub, json!("LIMIT_EXCEEDED"))
                            .await;
                    }
                    sub.previous_bytes = page_bytes;
                    if !send_packet(s, id, &sub.request, sub.seq, wire).await {
                        return Refresh::Close;
                    }
                }
                Refresh::Keep
            }
            Err(err) => self.drop_subscription(s, id, sub, json!(err.code)).await,
        }
    }
    async fn inbound(&mut self, s: &mut WebSocket, msg: Message) -> bool {
        if self.rate_window.elapsed() >= Duration::from_secs(1) {
            self.rate_window = Instant::now();
            self.messages = 0;
        }
        self.messages += 1;
        if self.messages > 64 {
            return false;
        }
        self.last_input = Instant::now();
        match msg {
            Message::Text(payload) => match serde_json::from_str(&payload) {
                Ok(Command::Ping) => send(s, json!({"type":"pong"})).await,
                Ok(Command::Unsubscribe { id }) => {
                    if let Some(sub) = self.subscriptions.remove(&id) {
                        let _ = self.set_cache(self.cache_bytes.saturating_sub(sub.previous_bytes));
                    }
                    true
                }
                Ok(Command::Subscribe { id, request, query })
                    if tag(&id)
                        && tag(&request)
                        && !self.subscriptions.contains_key(&id)
                        && self.subscriptions.len() < 8 =>
                {
                    let mut sub = Sub {
                        query: *query,
                        request,
                        previous: None,
                        seq: 0,
                        previous_bytes: 0,
                    };
                    match self.frame(s, &id, &mut sub).await {
                        Refresh::Keep => {
                            self.subscriptions.insert(id, sub);
                            true
                        }
                        Refresh::Drop => true,
                        Refresh::Close => false,
                    }
                }
                _ => send(s, json!({"type":"error","code":"INVALID_REQUEST"})).await,
            },
            Message::Ping(p) => matches!(
                tokio::time::timeout(Duration::from_secs(2), s.send(Message::Pong(p))).await,
                Ok(Ok(()))
            ),
            Message::Pong(_) => true,
            _ => false,
        }
    }
    async fn refresh(&mut self, s: &mut WebSocket) -> bool {
        if self.auth.credential.is_some()
            && self.last_introspection.elapsed() >= Duration::from_secs(3)
        {
            if !still_authorized(&self.service, &self.auth).await {
                return false;
            }
            self.last_introspection = Instant::now();
        }
        if self.last_input.elapsed() > Duration::from_secs(50) {
            return false;
        }
        if self.subscriptions.is_empty() {
            return true;
        }
        let stamp = match self.service.observation_stamp(&self.auth.actor).await {
            Ok(v) => v,
            Err(e) => {
                let _ = send(s, json!({"type":"error","code":e.code})).await;
                return false;
            }
        };
        if self.stamp == Some(stamp) {
            return true;
        }
        self.stamp = Some(stamp);
        // Move small map out across awaits. No application lock or unbounded delivery queue.
        for (id, mut sub) in std::mem::take(&mut self.subscriptions) {
            match self.frame(s, &id, &mut sub).await {
                Refresh::Keep => {
                    self.subscriptions.insert(id, sub);
                }
                Refresh::Drop => {}
                Refresh::Close => return false,
            }
        }
        true
    }
}
async fn connection(
    mut s: WebSocket,
    service: ControlService,
    auth: HttpAuthorization,
    cache_budget: Arc<AtomicUsize>,
    query_gate: Arc<tokio::sync::Semaphore>,
) {
    let signal = service.clone();
    let mut seen = 0;
    let mut conn = ObserverConnection {
        last_introspection: Instant::now(),
        service,
        auth,
        subscriptions: BTreeMap::new(),
        cache_bytes: 0,
        cache_budget,
        query_gate,
        stamp: None,
        last_input: Instant::now(),
        rate_window: Instant::now(),
        messages: 0,
        timing: std::env::var_os("CO_PARTNER_WORKBENCH_TIMING").is_some(),
    };
    let mut timer = tokio::time::interval(Duration::from_millis(75));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    while conn.authorized() {
        let keep = tokio::select! {
         msg=s.recv()=>{match msg{Some(Ok(m))=>conn.inbound(&mut s,m).await,_=>false}},
         _=timer.tick()=>conn.refresh(&mut s).await,
            version=signal.wait_observation(seen)=>{seen=version;conn.refresh(&mut s).await},
        };
        if !keep {
            return;
        }
    }
    let _ = send(&mut s, json!({"type":"expired"})).await;
}
fn is_route_uuid(segment: &str) -> bool {
    Uuid::parse_str(segment).is_ok_and(|u| u.hyphenated().to_string() == segment)
}
fn spa_asset_name(relative: &str) -> Option<&str> {
    if relative.starts_with("_app/") {
        return Some(relative);
    }
    let clean = relative.trim_end_matches('/');
    match clean {
        "" | "inbox" | "requirements" | "projects" | "connections" | "settings" => {
            Some("index.html")
        }
        "connect" => Some("connect.html"),
        _ => {
            let parts: Vec<&str> = clean.split('/').collect();
            match parts.as_slice() {
                ["requirements", req] if is_route_uuid(req) => Some("index.html"),
                ["requirements", project, req] if is_route_uuid(project) && is_route_uuid(req) => {
                    Some("index.html")
                }
                ["projects", project] if is_route_uuid(project) => Some("index.html"),
                ["projects", project, tab]
                    if is_route_uuid(project)
                        && matches!(*tab, "overview" | "members" | "policy" | "history") =>
                {
                    Some("index.html")
                }
                ["connections", agent] if is_route_uuid(agent) => Some("index.html"),
                _ => None,
            }
        }
    }
}
async fn asset(State(d): State<Desk>, uri: Uri, h: HeaderMap) -> Response {
    if super::external_lane(&h, &d.http) != Ok(true) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let raw = uri.path();
    let relative = raw.trim_start_matches('/');
    if !raw.is_ascii()
        || raw.contains('%')
        || raw.contains('\\')
        || raw.contains("//")
        || relative.split('/').any(|p| p == ".." || p.starts_with('.'))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(name) = spa_asset_name(relative) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let src = d.assets.join(name);
    let Ok(real) = tokio::fs::canonicalize(&src).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if real != src || !real.starts_with(d.assets.as_ref()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(m) = tokio::fs::metadata(&real).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !m.is_file() || m.len() > 4 * 1024 * 1024 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let Ok(body) = tokio::fs::read(real).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache = if name.starts_with("_app/immutable/") {
        "public,max-age=31536000,immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use co_partner_contracts::v1::AuthContext;

    fn auth(id: &str, expire: i64) -> HttpAuthorization {
        HttpAuthorization {
            credential: None,
            read_only: false,
            actor: AuthContext {
                principal_id: id.to_owned(),
                global_admin: false,
                request_id: String::new(),
                web_session_id: None,
            },
            expires_at: expire,
        }
    }
    #[test]
    fn global_budget_is_shared_and_recoverable() {
        let total = AtomicUsize::new(0);
        let unit = OBSERVE_GLOBAL_CACHE_BYTES / 4;
        for _ in 0..4 {
            assert!(resize_cache(&total, 0, unit));
        }
        assert!(!resize_cache(&total, 0, 1));
        assert!(!resize_cache(&total, unit, unit + 1));
        assert_eq!(
            total.load(AtomicOrdering::Acquire),
            OBSERVE_GLOBAL_CACHE_BYTES
        );
        assert!(resize_cache(&total, unit, 0));
        assert!(resize_cache(&total, 0, unit));
    }
    #[test]
    fn direct_serialization_preserves_snapshot_delta_and_charge() {
        let mut sub = Sub {
            query: serde_json::from_value(json!({"topic":"tasks"})).unwrap(),
            request: "r".repeat(64),
            previous: None,
            seq: 0,
            previous_bytes: 0,
        };
        let id = "i".repeat(64);
        let page = ObservationPage {
            rows: vec![
                json!({"id":"a","value":"quote \"\\\n😀"}),
                json!({"id":"b","value":"old".repeat(80000)}),
                json!({"id":"c","value":"keep"}),
            ],
            meta: json!({"label":"反斜线\\","total":3}),
        };
        let count = wire_length(&page).unwrap();
        assert_eq!(count, serde_json::to_vec(&page).unwrap().len());
        let expected = json!({"type":"snapshot","id":id,"request":sub.request,"seq":1,"version":1,"rows":page.rows,"meta":page.meta}).to_string();
        assert_eq!(
            packet(&id, &mut sub, page.clone(), count).unwrap(),
            Some(expected)
        );
        assert_eq!(packet(&id, &mut sub, page, count).unwrap(), None);
        assert_eq!(sub.seq, 1);
        let changed = ObservationPage {
            rows: vec![
                json!({"id":"c","value":"keep"}),
                json!({"id":"b","value":"new😀".repeat(80000)}),
                json!({"id":"d","value":"added"}),
            ],
            meta: json!({"label":"updated","total":3}),
        };
        let count = wire_length(&changed).unwrap();
        assert_eq!(count, serde_json::to_vec(&changed).unwrap().len());
        let expected = json!({"type":"delta","id":id,"request":sub.request,"seq":2,"base":1,"version":2,
            "upsert":[changed.rows[1],changed.rows[2]],"remove":["a"],"order":["c","b","d"],"meta":changed.meta}).to_string();
        assert_eq!(
            packet(&id, &mut sub, changed.clone(), count).unwrap(),
            Some(expected)
        );
        assert_eq!(sub.seq, 2);
        assert_eq!(sub.previous, Some(changed));
    }
    #[test]
    fn every_part_fits_and_reassembles_exactly() {
        let text = json!({"rows":[{"id":"x","text":"\\\"\u{0001}😀".repeat(100000)}]}).to_string();
        assert!(text.len() > OBSERVE_FRAME_BYTES && text.len() < OBSERVE_PACKET_BYTES);
        let parts = packet_pieces(&text);
        let mut reconstructed = String::new();
        for (i, piece) in parts.iter().enumerate() {
            let part = encode_part("id", "request", 4, i, parts.len(), text.len(), piece);
            assert!(part.len() <= OBSERVE_FRAME_BYTES);
            assert_eq!(
                part,
                json!({"type":"part","id":"id","request":"request","seq":4,
                "index":i,"count":parts.len(),"bytes":text.len(),"data":piece})
                .to_string()
            );
            let v: Value = serde_json::from_str(&part).unwrap();
            assert_eq!(v["index"], i);
            assert_eq!(v["count"], parts.len());
            assert_eq!(v["bytes"], text.len());
            reconstructed.push_str(v["data"].as_str().unwrap());
        }
        assert_eq!(reconstructed, text);
    }
    #[test]
    fn ticket_deadlines_and_subject_budget() {
        let now = Instant::now();
        let future = Utc::now().timestamp() + 300;
        let mut tickets = HashMap::new();
        for _ in 0..SUBJECT_TICKET_BUDGET {
            tickets.insert(
                Uuid::new_v4(),
                Ticket {
                    deadline: now + TICKET_TTL,
                    auth: auth("A", future),
                    proof: None,
                },
            );
        }
        assert!(!has_ticket_capacity(&tickets, &auth("A", future)));
        assert!(has_ticket_capacity(&tickets, &auth("B", future)));
        tickets.insert(
            Uuid::new_v4(),
            Ticket {
                deadline: now,
                auth: auth("A", future),
                proof: Some(Uuid::new_v4()),
            },
        );
        tickets.insert(
            Uuid::new_v4(),
            Ticket {
                deadline: now + TICKET_TTL,
                auth: auth("A", future - 301),
                proof: Some(Uuid::new_v4()),
            },
        );
        prune_tickets(&mut tickets, now);
        assert_eq!(tickets.len(), SUBJECT_TICKET_BUDGET);
        prune_tickets(&mut tickets, now + TICKET_TTL);
        assert!(tickets.is_empty());
    }
    #[test]
    fn handshake_requires_one_exact_protocol_tuple() {
        let attempt = Uuid::new_v4();
        let proof = Uuid::new_v4();
        let mut h = HeaderMap::new();
        let valid = format!("{OBSERVE_PROTOCOL}, cp-attempt.{attempt}, cp-proof.{proof}");
        h.insert(header::SEC_WEBSOCKET_PROTOCOL, valid.parse().unwrap());
        assert_eq!(handshake_proof(&h), Some((attempt, proof)));
        h.append(header::SEC_WEBSOCKET_PROTOCOL, valid.parse().unwrap());
        assert_eq!(handshake_proof(&h), None);
        h.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            format!("{valid},unexpected").parse().unwrap(),
        );
        assert_eq!(handshake_proof(&h), None);
    }
    #[test]
    fn spa_route_allowlist_accepts_new_routes_and_rejects_legacy_paths() {
        let pid = Uuid::new_v4().to_string();
        let rid = Uuid::new_v4().to_string();
        for p in [
            "",
            "inbox",
            "requirements",
            "projects",
            "connections",
            "settings",
        ] {
            assert_eq!(spa_asset_name(p), Some("index.html"), "{p}");
        }
        assert_eq!(
            spa_asset_name(&format!("requirements/{rid}")),
            Some("index.html")
        );
        assert_eq!(
            spa_asset_name(&format!("requirements/{pid}/{rid}")),
            Some("index.html")
        );
        assert_eq!(
            spa_asset_name(&format!("projects/{pid}")),
            Some("index.html")
        );
        assert_eq!(
            spa_asset_name(&format!("projects/{pid}/policy")),
            Some("index.html")
        );
        assert_eq!(
            spa_asset_name(&format!("connections/{pid}")),
            Some("index.html")
        );
        assert_eq!(spa_asset_name("connect"), Some("connect.html"));
        assert_eq!(
            spa_asset_name("_app/immutable/a.js"),
            Some("_app/immutable/a.js")
        );
        // Deprecated routes and unknown paths must 404.
        for bad in [
            "tasks",
            "agents",
            "overview",
            "projects/not-a-uuid",
            &format!("projects/{pid}/unknown"),
        ] {
            assert_eq!(spa_asset_name(bad), None, "{bad}");
        }
    }
}
