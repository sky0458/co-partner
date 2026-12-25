//! RFC 8414/6749/7636/8707/7009 endpoints for the first-party native authorization server.
//! No storage or trust mapping in transport; only registered redirect, forms and explicit browser consent.
use super::{external_lane, HttpState};
use axum::{
    extract::{DefaultBodyLimit, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Form, Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use co_partner_contracts::native_oauth::*;
use serde::Deserialize;
use serde_json::json;
fn secure(mut r: Response) -> Response {
    for (k, v) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::PRAGMA, "no-cache"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    ] {
        r.headers_mut().insert(k, HeaderValue::from_static(v));
    }
    r
}
fn bad(e: OAuthError) -> Response {
    let status = match e {
        OAuthError::InvalidClient => StatusCode::UNAUTHORIZED,
        OAuthError::AccessDenied => StatusCode::FORBIDDEN,
        OAuthError::TemporarilyUnavailable => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::BAD_REQUEST,
    };
    let mut r = (status, Json(json!({"error":e.code()}))).into_response();
    if e == OAuthError::InvalidClient {
        r.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"co-partner\""),
        );
    }
    secure(r)
}
fn lane(h: &HeaderMap, s: &HttpState) -> bool {
    external_lane(h, s) == Ok(true)
}
fn display(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
async fn discovery(State(s): State<HttpState>, h: HeaderMap) -> Response {
    if !lane(&h, &s) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let p = s.service.federated_profile().expect("native lane");
    secure(Json(json!({"issuer":p.issuer,"authorization_endpoint":format!("{}/oauth/authorize",p.issuer),"token_endpoint":format!("{}/oauth/token",p.issuer),"revocation_endpoint":format!("{}/oauth/revoke",p.issuer),"response_types_supported":["code"],"grant_types_supported":["authorization_code","refresh_token","client_credentials"],"response_modes_supported":["query"],"code_challenge_methods_supported":["S256"],"token_endpoint_auth_methods_supported":["none","client_secret_basic","client_secret_post"],"revocation_endpoint_auth_methods_supported":["none","client_secret_basic","client_secret_post"],"scopes_supported":["co-partner:mcp","co-partner:admin"],"authorization_response_iss_parameter_supported":true})).into_response())
}
#[derive(Deserialize)]
struct Start {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    scope: String,
    resource: String,
    state: String,
    code_challenge: String,
    code_challenge_method: String,
}
async fn start(State(s): State<HttpState>, h: HeaderMap, Query(q): Query<Start>) -> Response {
    if !lane(&h, &s) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(_permit) = s.in_flight.clone().try_acquire_owned() else {
        return bad(OAuthError::TemporarilyUnavailable);
    };
    let result = s
        .service
        .oauth_begin(AuthorizationRequest {
            client_id: q.client_id,
            redirect_uri: q.redirect_uri,
            response_type: q.response_type,
            scope: q.scope,
            resource: q.resource,
            state: q.state,
            challenge: q.code_challenge,
            challenge_method: q.code_challenge_method,
        })
        .await;
    match result {
        Ok(p) => {
            let html=format!("<!doctype html><html lang=\"zh-CN\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Co-Partner 授权</title><main><h1>Co-Partner 登录与独立授权</h1><p>客户端：<strong>{}</strong></p><p>请求权限：{}</p><p>仅在你认得该客户端且确实希望授予权限时，登录并明确同意。签发后仍执行项目角色和独立审核规则。</p><form method=\"post\" action=\"/oauth/authorize\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><p><label>登录名 <input name=\"login\" autocomplete=\"username\" maxlength=\"64\"></label></p><p><label>密码 <input name=\"password\" type=\"password\" autocomplete=\"current-password\" maxlength=\"256\"></label></p><button name=\"decision\" value=\"approve\" type=\"submit\">本人同意并授权</button><button name=\"decision\" value=\"deny\" type=\"submit\">拒绝</button></form></main></html>",display(&p.client_id),display(&p.scope),display(&p.csrf));
            let mut r = secure(axum::response::Html(html).into_response());
            // Chromium intentionally serializes navigation POST Origin as null under
            // no-referrer. Send only the origin (never the authorization query) for this
            // same-site form, while retaining strict Origin and one-time CSRF verification.
            r.headers_mut().insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static("strict-origin"),
            );
            let cookie = format!(
                "__Host-cp_oauth_tx={}; Path=/; Max-Age=300; Secure; HttpOnly; SameSite=Lax",
                p.cookie
            );
            if let Ok(v) = HeaderValue::from_str(&cookie) {
                r.headers_mut().insert(header::SET_COOKIE, v);
            }
            r
        }
        Err(e) => bad(e),
    }
}
#[derive(Deserialize)]
struct Consent {
    csrf: String,
    login: String,
    password: String,
    decision: String,
}
fn auth_cookie(h: &HeaderMap) -> Option<String> {
    let mut val = None;
    for hdr in h.get_all(header::COOKIE).iter() {
        for p in hdr.to_str().ok()?.split(';') {
            if let Some(v) = p.trim().strip_prefix("__Host-cp_oauth_tx=") {
                if val.is_some() {
                    return None;
                }
                val = Some(v.to_owned());
            }
        }
    }
    val
}
async fn decide(State(s): State<HttpState>, h: HeaderMap, Form(f): Form<Consent>) -> Response {
    if !lane(&h, &s) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let p = s.service.federated_profile().expect("native lane");
    if h.get_all(header::ORIGIN).iter().count() != 1
        || h.get(header::ORIGIN).and_then(|x| x.to_str().ok()) != Some(&p.origin)
    {
        return bad(OAuthError::AccessDenied);
    }
    let Some(cookie) = auth_cookie(&h) else {
        return bad(OAuthError::InvalidRequest);
    };
    if !matches!(f.decision.as_str(), "approve" | "deny") {
        return bad(OAuthError::InvalidRequest);
    }
    let result = s
        .service
        .oauth_decide(AuthorizationDecision {
            cookie,
            csrf: f.csrf,
            login: f.login,
            password: f.password,
            approve: f.decision == "approve",
        })
        .await;
    let mut res = match result {
        Ok(r) => match HeaderValue::from_str(&r.location) {
            Ok(v) => {
                let mut x = StatusCode::SEE_OTHER.into_response();
                x.headers_mut().insert(header::LOCATION, v);
                secure(x)
            }
            Err(_) => bad(OAuthError::InvalidRequest),
        },
        Err(e) => bad(e),
    };
    res.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "__Host-cp_oauth_tx=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Lax",
        ),
    );
    res
}
#[derive(Deserialize)]
struct Exchange {
    grant_type: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    resource: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    scope: Option<String>,
}
fn decode_basic_field(value: &str) -> Option<String> {
    let form = format!("v={value}");
    let mut p = url::form_urlencoded::parse(form.as_bytes()).into_owned();
    let result = p.next()?.1;
    if p.next().is_some() {
        None
    } else {
        Some(result)
    }
}
fn authenticate(
    h: &HeaderMap,
    id: Option<String>,
    secret: Option<String>,
) -> OAuthResult<ClientAuthentication> {
    if h.get_all(header::AUTHORIZATION).iter().count() > 1 {
        return Err(OAuthError::InvalidClient);
    }
    if let Some(v) = h.get(header::AUTHORIZATION) {
        if secret.is_some() || id.is_some() {
            return Err(OAuthError::InvalidClient);
        }
        let (scheme, data) = v
            .to_str()
            .ok()
            .and_then(|s| s.split_once(' '))
            .ok_or(OAuthError::InvalidClient)?;
        if !scheme.eq_ignore_ascii_case("basic") || data.len() > 512 {
            return Err(OAuthError::InvalidClient);
        }
        let raw = String::from_utf8(
            STANDARD
                .decode(data)
                .map_err(|_| OAuthError::InvalidClient)?,
        )
        .map_err(|_| OAuthError::InvalidClient)?;
        let (a, b) = raw.split_once(':').ok_or(OAuthError::InvalidClient)?;
        return Ok(ClientAuthentication {
            client_id: decode_basic_field(a).ok_or(OAuthError::InvalidClient)?,
            secret: Some(decode_basic_field(b).ok_or(OAuthError::InvalidClient)?),
        });
    }
    Ok(ClientAuthentication {
        client_id: id.ok_or(OAuthError::InvalidClient)?,
        secret,
    })
}
async fn exchange(State(s): State<HttpState>, h: HeaderMap, Form(f): Form<Exchange>) -> Response {
    if !lane(&h, &s) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(_permit) = s.in_flight.clone().try_acquire_owned() else {
        return bad(OAuthError::TemporarilyUnavailable);
    };
    let auth = match authenticate(&h, f.client_id, f.client_secret) {
        Ok(a) => a,
        Err(e) => return bad(e),
    };
    match s
        .service
        .oauth_token(TokenRequest {
            client: auth,
            grant_type: f.grant_type,
            resource: f.resource,
            code: f.code,
            redirect_uri: f.redirect_uri,
            verifier: f.code_verifier,
            refresh_token: f.refresh_token,
            scope: f.scope,
        })
        .await
    {
        Ok(r) => secure(Json(r).into_response()),
        Err(e) => bad(e),
    }
}
#[derive(Deserialize)]
struct Revoke {
    token: String,
    client_id: Option<String>,
    client_secret: Option<String>,
}
async fn revoke(State(s): State<HttpState>, h: HeaderMap, Form(f): Form<Revoke>) -> Response {
    if !lane(&h, &s) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(_permit) = s.in_flight.clone().try_acquire_owned() else {
        return bad(OAuthError::TemporarilyUnavailable);
    };
    let auth = match authenticate(&h, f.client_id, f.client_secret) {
        Ok(a) => a,
        Err(e) => return bad(e),
    };
    match s.service.oauth_revoke(auth, &f.token).await {
        Ok(()) => secure(StatusCode::OK.into_response()),
        Err(e) => bad(e),
    }
}
pub(super) fn routes(state: HttpState) -> Router {
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(discovery))
        .route("/oauth/authorize", get(start).post(decide))
        .route("/oauth/token", post(exchange))
        .route("/oauth/revoke", post(revoke))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(state)
}
