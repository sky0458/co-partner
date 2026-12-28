use super::*;
pub(super) fn audit_reason(reason: &str) -> Value {
    let normalized = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = normalized.to_ascii_lowercase();
    let (category, summary) = match lower.as_str() {
        "reduce concurrency" => ("CAPACITY", "reduce concurrency"),
        "increase concurrency" => ("CAPACITY", "increase concurrency"),
        "maintenance" => ("MAINTENANCE", "maintenance"),
        "maintenance complete" => ("MAINTENANCE", "maintenance complete"),
        "security incident" => ("SECURITY", "security incident"),
        "维护" | "例行维护" => ("MAINTENANCE", "维护"),
        "维护完成" => ("MAINTENANCE", "维护完成"),
        "降低并发" => ("CAPACITY", "降低并发"),
        "增加并发" => ("CAPACITY", "增加并发"),
        "安全事件" => ("SECURITY", "安全事件"),
        _ => ("OWNER_PROVIDED", "redacted"),
    };
    json!({"category":category,"summary":summary,"reason_sha256":digest(normalized.as_bytes())})
}
pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
pub(super) fn canonical<T: Serialize>(value: &T) -> ControlResult<String> {
    // serde_json Value uses sorted maps (preserve_order is not enabled); arrays retain order.
    serde_json::to_string(&serde_json::to_value(value).map_err(|_| internal())?)
        .map_err(|_| internal())
}
pub(super) fn request_digest<T: Serialize>(input: &T) -> ControlResult<String> {
    let mut value = serde_json::to_value(input).map_err(|_| internal())?;
    value
        .as_object_mut()
        .ok_or_else(internal)?
        .remove("idempotency_key");
    Ok(digest(canonical(&value)?.as_bytes()))
}
pub(super) fn dt(ms: i64) -> ControlResult<String> {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
        .ok_or_else(internal)
}
/// Domain-owned command metadata. The receipt and audit event commit with all mutations.
pub(super) struct WriteContext<'a> {
    pub(super) actor: &'a AuthContext,
    pub(super) project: Option<&'a str>,
    pub(super) tool: &'static str,
    pub(super) key: &'a str,
    pub(super) hash: String,
    pub(super) now: i64,
}
impl<'a> WriteContext<'a> {
    pub(super) fn new<T: Serialize>(
        actor: &'a AuthContext,
        project: Option<&'a str>,
        tool: &'static str,
        key: &'a str,
        input: &T,
    ) -> ControlResult<Self> {
        Ok(Self {
            actor,
            project,
            tool,
            key,
            hash: request_digest(input)?,
            now: Utc::now().timestamp_millis(),
        })
    }
    pub(super) fn scope(&self) -> &str {
        self.project.unwrap_or("GLOBAL")
    }
    pub(super) async fn replay<T: DeserializeOwned>(
        &self,
        tx: &mut impl AuditRepository,
    ) -> ControlResult<Option<ApiSuccess<T>>> {
        let Some(row) = tx
            .receipt(&self.actor.principal_id, self.scope(), self.tool, self.key)
            .await?
        else {
            return Ok(None);
        };
        if row.request_sha256 != self.hash {
            return Err(error(
                ErrorCode::IdempotencyConflict,
                "The idempotency key is already bound to different parameters.",
            ));
        }
        let response: ApiSuccess<T> =
            serde_json::from_str(&row.result_json).map_err(|_| internal())?;
        if !response.ok || response.api_version != "1" {
            return Err(internal());
        }
        Ok(Some(response))
    }
    pub(super) fn event(
        &self,
        project: &str,
        kind: &str,
        id: &str,
        event: &str,
        payload: Value,
    ) -> EventRow {
        EventRow {
            project_id: Some(project.into()),
            aggregate_type: kind.into(),
            aggregate_id: id.into(),
            event_type: event.into(),
            actor_id: self.actor.principal_id.clone(),
            request_id: self.actor.request_id.clone(),
            payload,
            occurred_at_ms: self.now,
        }
    }
    pub(super) async fn finish<T: Serialize>(
        &self,
        tx: &mut impl AuditRepository,
        result: T,
        event: EventRow,
    ) -> ControlResult<ApiSuccess<T>> {
        let response = ApiSuccess {
            api_version: "1".into(),
            request_id: self.actor.request_id.clone(),
            server_time: dt(self.now)?,
            ok: true,
            result,
        };
        tx.insert_event(&event).await?;
        let row = ReceiptRow {
            principal_id: self.actor.principal_id.clone(),
            scope_key: self.scope().into(),
            project_id: self.project.map(str::to_owned),
            tool_name: self.tool.into(),
            idempotency_key: self.key.into(),
            request_sha256: self.hash.clone(),
            result_json: canonical(&response)?,
            created_at_ms: self.now,
        };
        tx.insert_receipt(&row).await?;
        Ok(response)
    }
}
