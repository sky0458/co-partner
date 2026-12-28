use super::*;
pub(super) async fn web_status(State(d): State<Desk>, h: HeaderMap) -> Response {
    if h.contains_key(header::AUTHORIZATION) || super::super::external_lane(&h, &d.http).is_err() {
        return auth_response(StatusCode::FORBIDDEN);
    }
    // Only the configured HTTPS authority may issue a Web session challenge.
    if !native_site(&d, &h) {
        return auth_response(StatusCode::NOT_FOUND);
    }
    if let Some(token) = unique_cookie(&h, WEB_COOKIE) {
        if let Ok(v) = d.http.service.identity.web_validate(&token).await {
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
pub(super) async fn web_login(
    State(d): State<Desk>,
    h: HeaderMap,
    Json(input): Json<WebLogin>,
) -> Response {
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
        .identity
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
pub(super) async fn authenticate_workbench(
    State(state): State<HttpState>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let lane = super::super::external_lane(request.headers(), &state);
    if lane != Ok(true)
        || !state.service.identity.identity_enabled()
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
    let Ok(v) = state.service.identity.web_validate(&raw).await else {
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
pub(super) async fn web_logout(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
) -> Response {
    let (Some(sid), Some(raw)) = (
        auth.actor.web_session_id.as_deref(),
        auth.credential.as_deref(),
    ) else {
        return auth_response(StatusCode::FORBIDDEN);
    };
    match d.http.service.identity.web_revoke(raw, sid).await {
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
pub(super) async fn web_revoke(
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
    match d
        .http
        .service
        .identity
        .web_revoke(raw, &input.session_id)
        .await
    {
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
pub(super) async fn web_rotate(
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
    match d
        .http
        .service
        .identity
        .web_rotate(raw, input.current_password)
        .await
    {
        Ok(()) => {
            let mut r = auth_response(StatusCode::NO_CONTENT);
            cookie(&mut r, WEB_COOKIE, "", 0);
            r
        }
        Err(e) => management_error(e),
    }
}
pub(super) fn setup_cookie(h: &HeaderMap) -> Option<String> {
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
pub(super) async fn setup_status(State(d): State<Desk>, h: HeaderMap) -> Response {
    if !native_site(&d, &h) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let status = match d.http.service.identity.web_setup_status().await {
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
pub(super) async fn setup_enroll(
    State(d): State<Desk>,
    h: HeaderMap,
    Json(input): Json<crate::contracts::web_admin::WebEnrollment>,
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
    let mut r = match d.http.service.identity.web_enroll(input).await {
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PasswordChange {
    current_password: String,
    new_password: String,
}
pub(super) async fn change_password(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<PasswordChange>,
) -> Response {
    use crate::contracts::identity::IdentityError;
    // Only native bearer-authenticated HUMAN accounts, actual same-site Origin, and current
    // password proof. No recovery request or recovery credential in HTTP.
    if !d.http.service.identity.identity_enabled()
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
        .identity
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
