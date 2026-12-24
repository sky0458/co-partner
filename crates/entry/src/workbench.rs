//! Authenticated browser observation, intentionally separate from MCP write operations.
use super::{authenticate_http, HttpAuthorization, HttpState};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Router,
};
use chrono::Utc;
use co_partner_contracts::observer::{Observation, ObservationPage};
use co_partner_service::ControlService;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;
#[derive(Clone)]
struct Desk {
    http: HttpState,
    tickets: Arc<Mutex<HashMap<String, (Instant, HttpAuthorization)>>>,
    sockets: Arc<tokio::sync::Semaphore>,
    per_user: Arc<Mutex<HashMap<String, std::sync::Weak<tokio::sync::Semaphore>>>>,
    assets: Arc<PathBuf>,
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
    };
    Ok(Router::new()
        .route("/ui/session", post(ticket))
        .route_layer(axum::middleware::from_fn_with_state(
            http,
            authenticate_http,
        ))
        .route("/observe", get(upgrade))
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .fallback(get(asset))
        .with_state(d))
}
fn from_site(d: &Desk, h: &HeaderMap) -> bool {
    let Ok(expected) = url::Url::parse(&d.http.config.origin) else {
        return false;
    };
    h.get_all(header::ORIGIN).iter().count() == 1
        && h.get(header::ORIGIN).and_then(|x| x.to_str().ok())
            == Some(expected.origin().ascii_serialization().as_str())
}
async fn ticket(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
) -> Response {
    if !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(mut m) = d.tickets.lock() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let now = Instant::now();
    m.retain(|_, (until, _)| *until > now);
    if m.len() >= 256 {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let k = Uuid::new_v4().to_string();
    m.insert(k.clone(), (now + Duration::from_secs(20), auth));
    (
        StatusCode::NO_CONTENT,
        [
            (
                header::SET_COOKIE,
                format!(
                    "cp_observe={k}; Max-Age=20; Path=/observe; HttpOnly; Secure; SameSite=Strict"
                ),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
    )
        .into_response()
}
async fn upgrade(State(d): State<Desk>, h: HeaderMap, uri: Uri, ws: WebSocketUpgrade) -> Response {
    if uri.query().is_some() || !from_site(&d, &h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(k) = h
        .get(header::COOKIE)
        .and_then(|x| x.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .find_map(|c| c.trim().strip_prefix("cp_observe="))
        })
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let auth = match d.tickets.lock() {
        Ok(mut m) => m.remove(k),
        Err(_) => None,
    };
    let Some((deadline, auth)) = auth.filter(|(_, a)| a.expires_at > Utc::now().timestamp()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if deadline <= Instant::now() {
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
    ws.max_message_size(8192)
        .max_frame_size(8192)
        .write_buffer_size(4096)
        .max_write_buffer_size(1024 * 1024)
        .on_upgrade(move |socket| async move {
            let _permits = (global, user);
            connection(socket, d.http.service, auth).await
        })
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Command {
    Subscribe {
        id: String,
        request: String,
        query: Observation,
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
}
fn packet(id: &str, sub: &mut Sub, page: ObservationPage) -> Option<Value> {
    if sub.previous.as_ref() == Some(&page) {
        return None;
    }
    sub.seq += 1;
    let seq = sub.seq;
    let value = if let Some(old) = sub.previous.as_ref() {
        fn index(rows: &[Value]) -> BTreeMap<&str, &Value> {
            rows.iter()
                .filter_map(|r| Some((r["id"].as_str()?, r)))
                .collect()
        }
        let old = index(&old.rows);
        let new = index(&page.rows);
        let remove: Vec<_> = old.keys().filter(|id| !new.contains_key(*id)).collect();
        let upsert: Vec<_> = page
            .rows
            .iter()
            .filter(|r| {
                r["id"]
                    .as_str()
                    .is_some_and(|id| old.get(id).copied() != Some(*r))
            })
            .collect();
        let order: Vec<_> = page.rows.iter().map(|r| &r["id"]).collect();
        json!({"type":"delta","id":id,"request":sub.request,"seq":seq,"base":seq-1,"version":seq,"upsert":upsert,"remove":remove,"order":order,"meta":page.meta})
    } else {
        json!({"type":"snapshot","id":id,"request":sub.request,"seq":seq,"version":seq,"rows":page.rows,"meta":page.meta})
    };
    sub.previous = Some(page);
    Some(value)
}
async fn send(s: &mut WebSocket, v: Value) -> bool {
    let t = v.to_string();
    t.len() <= 768 * 1024
        && matches!(
            tokio::time::timeout(Duration::from_secs(2), s.send(Message::Text(t.into()))).await,
            Ok(Ok(()))
        )
}
fn tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
/// Connection-local state. Subscriptions, identity and cached facts never cross peers.
struct ObserverConnection {
    service: ControlService,
    auth: HttpAuthorization,
    subscriptions: BTreeMap<String, Sub>,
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
impl ObserverConnection {
    fn authorized(&self) -> bool {
        Utc::now().timestamp() < self.auth.expires_at
    }
    async fn frame(&self, s: &mut WebSocket, id: &str, sub: &mut Sub) -> Refresh {
        let start = Instant::now();
        let result = self.service.observe(&self.auth.actor, &sub.query).await;
        if self.timing {
            eprintln!(
                "Observer query {:?} {}us",
                sub.query.topic,
                start.elapsed().as_micros()
            );
        }
        if !self.authorized() {
            let _ = send(s, json!({"type":"expired"})).await;
            return Refresh::Close;
        }
        match result {
            Ok(page) => {
                if let Some(f) = packet(id, sub, page) {
                    if !send(s, f).await {
                        return Refresh::Close;
                    }
                }
                Refresh::Keep
            }
            Err(err) => {
                if send(
                    s,
                    json!({"type":"error","id":id,"request":sub.request,"code":err.code}),
                )
                .await
                {
                    Refresh::Drop
                } else {
                    Refresh::Close
                }
            }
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
                    self.subscriptions.remove(&id);
                    true
                }
                Ok(Command::Subscribe { id, request, query })
                    if tag(&id)
                        && tag(&request)
                        && !self.subscriptions.contains_key(&id)
                        && self.subscriptions.len() < 8 =>
                {
                    let mut sub = Sub {
                        query,
                        request,
                        previous: None,
                        seq: 0,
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
async fn connection(mut s: WebSocket, service: ControlService, auth: HttpAuthorization) {
    let signal = service.clone();
    let mut seen = 0;
    let mut conn = ObserverConnection {
        service,
        auth,
        subscriptions: BTreeMap::new(),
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
async fn asset(State(d): State<Desk>, uri: Uri) -> Response {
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
    let name = match relative {
        "" | "tasks" | "projects" | "agents" | "overview" => "index.html",
        v if v.starts_with("_app/") => v,
        _ => return StatusCode::NOT_FOUND.into_response(),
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
