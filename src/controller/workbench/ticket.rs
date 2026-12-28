use super::*;
pub(super) fn attempt_header(h: &HeaderMap) -> Option<Uuid> {
    let name = "x-co-partner-attempt";
    if h.get_all(name).iter().count() != 1 {
        return None;
    }
    random_id(h.get(name)?.to_str().ok()?)
}
pub(super) fn prune_tickets(tickets: &mut HashMap<Uuid, Ticket>, now: Instant) {
    tickets.retain(|_, t| t.deadline > now && t.auth.expires_at > Utc::now().timestamp());
}
pub(super) fn has_ticket_capacity(
    tickets: &HashMap<Uuid, Ticket>,
    auth: &HttpAuthorization,
) -> bool {
    tickets.len() < TICKET_BUDGET
        && tickets
            .values()
            .filter(|t| t.auth.actor.principal_id == auth.actor.principal_id)
            .count()
            < SUBJECT_TICKET_BUDGET
}
pub(super) async fn ticket(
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
pub(super) async fn cancel_ticket(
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
pub(super) fn handshake_proof(h: &HeaderMap) -> Option<(Uuid, Uuid)> {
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
pub(super) async fn upgrade(
    State(d): State<Desk>,
    h: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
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
                    || super::super::external_lane(&h, &d.http).ok()
                        != Some(t.auth.credential.is_some())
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
        || d.http
            .service
            .observer
            .observation_stamp(&auth.actor)
            .await
            .is_err()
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
