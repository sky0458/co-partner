//! Authenticated browser observation, intentionally separate from MCP write operations.
use super::{HttpAuthorization, HttpState};
use crate::contracts::observer::{
    Observation, ObservationPage, OBSERVE_CACHE_BYTES, OBSERVE_FRAME_BYTES, OBSERVE_PACKET_BYTES,
    OBSERVE_PART_BYTES,
};
use crate::contracts::observer::{OBSERVE_GLOBAL_CACHE_BYTES, OBSERVE_IN_FLIGHT};
use crate::contracts::{v1::AuthContext, web_session::*};
use crate::service::Services;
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
    d.http.service.identity.identity_enabled() && super::external_lane(h, &d.http) == Ok(true)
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
fn management_error(e: crate::contracts::identity::IdentityError) -> Response {
    use crate::contracts::identity::IdentityError::*;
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
fn from_site(d: &Desk, h: &HeaderMap) -> bool {
    h.get_all(header::ORIGIN).iter().count() == 1 && super::external_lane(h, &d.http).is_ok()
}
fn random_id(s: &str) -> Option<Uuid> {
    let id = Uuid::parse_str(s).ok()?;
    (id.get_version_num() == 4 && id.to_string() == s).then_some(id)
}
/// Connection-local state. Subscriptions, identity and cached facts never cross peers.
async fn still_authorized(service: &Services, auth: &HttpAuthorization) -> bool {
    super::authorization_current(service, auth).await
}
mod session;
use session::*;
mod management;
use management::*;
mod assets;
use assets::*;
mod ticket;
use ticket::*;
mod socket;
use socket::*;
mod human_review;
use human_review::*;
#[cfg(test)]
mod tests;
