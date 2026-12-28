use super::*;
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Command {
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
pub(super) struct Sub {
    pub(super) query: Observation,
    pub(super) request: String,
    pub(super) previous: Option<ObservationPage>,
    pub(super) seq: u64,
    pub(super) previous_bytes: usize,
}
/// Count Serde's exact UTF-8 wire length without retaining a second encoded page.
#[derive(Default)]
pub(super) struct WireLength(usize);
impl Write for WireLength {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub(super) fn wire_length<T: Serialize>(v: &T) -> serde_json::Result<usize> {
    let mut counter = WireLength::default();
    serde_json::to_writer(&mut counter, v)?;
    Ok(counter.0)
}

/// Snapshot and delta payloads borrow the pages; materializing an intermediate
/// serde_json::Value would deep-copy wide rows and metadata before encoding them.
#[derive(Serialize)]
pub(super) struct SnapshotPacket<'a> {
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
pub(super) struct DeltaPacket<'a> {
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

pub(super) fn packet(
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
pub(super) async fn send(s: &mut WebSocket, v: Value) -> bool {
    send_text(s, v.to_string()).await
}
pub(super) async fn send_text(s: &mut WebSocket, t: String) -> bool {
    t.len() <= OBSERVE_FRAME_BYTES
        && matches!(
            tokio::time::timeout(Duration::from_secs(2), s.send(Message::Text(t.into()))).await,
            Ok(Ok(()))
        )
}
/// Split the serialized logical packet at Unicode boundaries. The original JSON text
/// contains no raw controls, so escaping a <=256KiB part into its JSON envelope is
/// at most 2x, comfortably below the existing 768KiB frame cap.
pub(super) fn packet_pieces(t: &str) -> Vec<&str> {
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
pub(super) fn encode_part(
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
pub(super) async fn send_packet(
    s: &mut WebSocket,
    id: &str,
    request: &str,
    seq: u64,
    t: String,
) -> bool {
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
pub(super) fn tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
pub(super) struct ObserverConnection {
    last_introspection: Instant,
    service: Services,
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
pub(super) enum Refresh {
    Keep,
    Drop,
    Close,
}
/// Atomically replace this connection's charge; failed increases leave all counters intact.
pub(super) fn resize_cache(global: &AtomicUsize, current: usize, next: usize) -> bool {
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
        if self.service.identity.identity_enabled()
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
        let result = self
            .service
            .observer
            .observe(&self.auth.actor, &sub.query)
            .await;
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
        let stamp = match self
            .service
            .observer
            .observation_stamp(&self.auth.actor)
            .await
        {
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
pub(super) async fn connection(
    mut s: WebSocket,
    service: Services,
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
            version=signal.observer.wait_observation(seen)=>{seen=version;conn.refresh(&mut s).await},
        };
        if !keep {
            return;
        }
    }
    let _ = send(&mut s, json!({"type":"expired"})).await;
}
