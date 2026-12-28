//! Protocol adapters share transport state, never persistence.
mod cli;
pub use cli::{parse_local_invocation, run_local};
mod mcp;
mod schedule;

use crate::contracts::v1::AuthContext;
use crate::service::Services;
use chrono::Utc;
use mcp::{McpHandler, MAX_MESSAGE};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;
/// Only accept direct access keys through the configured TLS reverse proxy.
pub(crate) struct HttpConfig {
    bind: std::net::SocketAddr,
    host: String,
    origin: String,
}
impl HttpConfig {
    pub(crate) fn from_env() -> Result<Self, String> {
        if std::env::var("CO_PARTNER_HTTP_ENABLED").as_deref() != Ok("1") {
            return Err("Explicit HTTP profile required.".into());
        }
        let bind: std::net::SocketAddr = std::env::var("CO_PARTNER_HTTP_BIND")
            .unwrap_or_else(|_| "127.0.0.1:8080".into())
            .parse()
            .map_err(|_| "Invalid HTTP bind.")?;
        if !bind.ip().is_loopback() {
            return Err("Use the local TLS reverse proxy.".into());
        }
        let origin = std::env::var("CO_PARTNER_ORIGIN").map_err(|_| "Missing HTTPS origin.")?;
        let u = url::Url::parse(&origin).map_err(|_| "Invalid HTTPS origin.")?;
        if u.scheme() != "https"
            || u.origin().ascii_serialization() != origin
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err("Invalid HTTPS origin.".into());
        }
        Ok(Self {
            bind,
            host: u.host_str().ok_or("Missing host.")?.into(),
            origin,
        })
    }
}
#[derive(Clone)]
struct HttpAuthorization {
    actor: AuthContext,
    expires_at: i64,
    // Only for re-introspection of live WSS connections. Never serialized, persisted or logged.
    credential: Option<Arc<str>>,
    read_only: bool,
}
#[derive(Clone)]
struct HttpState {
    config: Arc<HttpConfig>,
    service: Services,
    in_flight: Arc<tokio::sync::Semaphore>,
    principals: Arc<
        std::sync::Mutex<
            std::collections::BTreeMap<String, std::sync::Weak<tokio::sync::Semaphore>>,
        >,
    >,
}

async fn authorization_current(service: &Services, auth: &HttpAuthorization) -> bool {
    if auth.expires_at <= Utc::now().timestamp() {
        return false;
    }
    if let Some(sid) = auth.actor.web_session_id.as_deref() {
        return match &auth.credential {
            Some(token) => service.identity.web_validate(token).await.is_ok_and(|v| {
                v.principal_id == auth.actor.principal_id
                    && v.admin == auth.actor.global_admin
                    && v.session_id == sid
                    && v.expires_at == auth.expires_at
            }),
            None => false,
        };
    }
    if let Some(token) = &auth.credential {
        service.identity.key_auth(token).await.is_ok_and(|a| {
            a.principal_id == auth.actor.principal_id
                && a.read_only == auth.read_only
                && a.expires_at == auth.expires_at
        })
    } else {
        false
    }
}
fn external_lane(h: &axum::http::HeaderMap, state: &HttpState) -> Result<bool, ()> {
    use axum::http::header::{HOST, ORIGIN};
    if h.get_all(HOST).iter().count() != 1 {
        return Err(());
    }
    let a = h
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<axum::http::uri::Authority>().ok())
        .ok_or(())?;
    if a.as_str().contains('@') {
        return Err(());
    }
    let rendered = url::Url::parse(&format!("https://{}", a.as_str()))
        .map_err(|_| ())?
        .origin()
        .ascii_serialization();
    let expected = &state.config.origin;
    if rendered != *expected {
        return Err(());
    }
    if h.get_all(ORIGIN).iter().count() > 1
        || h.get(ORIGIN)
            .is_some_and(|v| v.to_str().ok() != Some(expected.as_str()))
    {
        return Err(());
    }
    Ok(true)
}

async fn authenticate_http(
    axum::extract::State(state): axum::extract::State<HttpState>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::{
        http::{header::AUTHORIZATION, StatusCode},
        response::IntoResponse,
    };
    let Ok(_permit) = state.in_flight.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    if external_lane(request.headers(), &state) != Ok(true) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let failure = |reason: &'static str| {
        let id = Uuid::new_v4().to_string();
        eprintln!(
            r#"{{"event":"mcp_auth_denied","request_id":"{}","reason":"{}"}}"#,
            id, reason
        );
        (
            StatusCode::UNAUTHORIZED,
            [
                ("x-request-id", id.as_str()),
                ("www-authenticate", "Bearer realm=\"Co-Partner\""),
            ],
        )
            .into_response()
    };
    if request.headers().get_all(AUTHORIZATION).iter().count() != 1 {
        return failure("invalid_authorization_header");
    }
    let Some(value) = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return failure("invalid_authorization_header");
    };
    let Some((scheme, token)) = value.split_once(' ') else {
        return failure("invalid_authorization_header");
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return failure("invalid_authorization_header");
    }
    let identity = match state.service.identity.key_auth(token).await {
        Ok(v) => v,
        Err(crate::contracts::identity::IdentityError::TemporarilyUnavailable) => {
            return StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Err(_) => return failure("key_unavailable"),
    };
    let actor = AuthContext {
        principal_id: identity.principal_id,
        global_admin: false,
        request_id: Uuid::new_v4().to_string(),
        web_session_id: None,
    };
    let expires_at = identity.expires_at;
    let credential = Some(Arc::<str>::from(token));
    let actor_slots = {
        let Ok(mut slots) = state.principals.lock() else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        slots.retain(|_, v| v.strong_count() > 0);
        if let Some(existing) = slots
            .get(&actor.principal_id)
            .and_then(std::sync::Weak::upgrade)
        {
            existing
        } else {
            let slots_for_actor = Arc::new(tokio::sync::Semaphore::new(8));
            slots.insert(actor.principal_id.clone(), Arc::downgrade(&slots_for_actor));
            slots_for_actor
        }
    };
    let Ok(_subject_permit) = actor_slots.try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    // Request metadata carries only the server-created authorization context,
    // never the raw bearer credential.
    request.headers_mut().remove(AUTHORIZATION);
    let remaining_ms = expires_at
        .saturating_mul(1000)
        .saturating_sub(Utc::now().timestamp_millis());
    if remaining_ms <= 0 {
        return failure("key_expired");
    }
    request.extensions_mut().insert(HttpAuthorization {
        actor,
        expires_at,
        credential,
        read_only: identity.read_only,
    });
    match tokio::time::timeout(
        Duration::from_millis(remaining_ms.min(60_000) as u64),
        next.run(request),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

mod registration_http;
mod workbench;
pub(crate) async fn serve_http(service: Services, config: HttpConfig) -> Result<(), String> {
    use axum::{middleware, Router};
    use rmcp::transport::streamable_http_server::{
        session::never::NeverSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };
    let config = Arc::new(config);
    let state = HttpState {
        config: config.clone(),
        service: service.clone(),
        in_flight: Arc::new(tokio::sync::Semaphore::new(32)),
        principals: Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
    };
    let handler = McpHandler {
        service: service.clone(),
        #[cfg(feature = "qualification-fixtures")]
        identity: None,
    };
    if !service.identity.identity_enabled() {
        return Err("Identity store is not initialized.".into());
    }
    let hosts = vec![config.host.clone()];
    let origins = vec![config.origin.clone()];
    let mut settings = StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .with_allowed_origins(origins)
        .enforce_origin_validation();
    settings.legacy_session_mode = false;
    settings.json_response = true;
    settings.max_request_body_bytes = MAX_MESSAGE;
    let sdk = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        settings,
    );
    let app = Router::new()
        .route_service("/mcp", sdk)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            authenticate_http,
        ))
        .merge(registration_http::routes(state.clone()));
    let app = if let Some(path) = std::env::var_os("CO_PARTNER_WORKBENCH_ASSETS") {
        app.merge(workbench::routes(state, path.into())?)
    } else {
        app
    };
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .map_err(|_| "HTTP loopback bind failed.")?;
    let address = listener
        .local_addr()
        .map_err(|_| "HTTP listener address unavailable.")?;
    eprintln!("Authenticated HTTP MCP listening at {address}; trusted TLS reverse proxy required.");
    let reaper = schedule::spawn(service);
    use axum::serve::ListenerExt;
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    let result = axum::serve(listener, app)
        .await
        .map_err(|_| "HTTP server terminated unexpectedly.".to_owned());
    reaper.abort();
    result
}
