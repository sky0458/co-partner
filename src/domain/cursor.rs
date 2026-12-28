use super::*;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CursorPayload {
    pub(super) binding: String,
    pub(super) position: PagePosition,
    pub(super) expires_ms: i64,
}
pub(super) struct CursorPage {
    pub(super) secret: Vec<u8>,
    pub(super) binding: String,
    pub(super) position: PagePosition,
    pub(super) limit: i64,
    pub(super) expires_ms: i64,
}
impl CursorPage {
    pub(super) async fn new<T: Serialize>(
        tx: &mut impl AuditRepository,
        actor: &AuthContext,
        tool: &str,
        filter: &T,
        limit: Option<u32>,
        cursor: Option<&str>,
    ) -> ControlResult<Self> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        use hmac::{Hmac, Mac};
        let limit = i64::from(limit.unwrap_or(50));
        if !(1..=100).contains(&limit) {
            return Err(invalid("limit"));
        }
        let secret = tx.cursor_key().await?;
        if secret.len() != 32 {
            return Err(internal());
        }
        let binding=digest(canonical(&json!({"actor":actor.principal_id,"tool":tool,"filter":filter,"limit":limit,"sort":"time-id-asc-v1"}))?.as_bytes());
        let now = Utc::now().timestamp_millis();
        let (position, expires_ms) = if let Some(raw) = cursor {
            if raw.len() > 4096 {
                return Err(error(ErrorCode::CursorInvalid, "Invalid cursor."));
            }
            let (encoded, tag) = raw
                .split_once('.')
                .ok_or_else(|| error(ErrorCode::CursorInvalid, "Invalid cursor."))?;
            let tag = URL_SAFE_NO_PAD
                .decode(tag)
                .map_err(|_| error(ErrorCode::CursorInvalid, "Invalid cursor."))?;
            let mut mac = Hmac::<Sha256>::new_from_slice(&secret).map_err(|_| internal())?;
            mac.update(encoded.as_bytes());
            mac.verify_slice(&tag)
                .map_err(|_| error(ErrorCode::CursorInvalid, "Invalid cursor signature."))?;
            let bytes = URL_SAFE_NO_PAD
                .decode(encoded)
                .map_err(|_| error(ErrorCode::CursorInvalid, "Invalid cursor."))?;
            let payload: CursorPayload = serde_json::from_slice(&bytes)
                .map_err(|_| error(ErrorCode::CursorInvalid, "Invalid cursor."))?;
            if payload.binding != binding {
                return Err(error(
                    ErrorCode::CursorInvalid,
                    "Cursor does not match actor, scope, filters or page size.",
                ));
            }
            if payload.expires_ms <= now {
                return Err(error(ErrorCode::CursorExpired, "Cursor expired."));
            }
            (payload.position, payload.expires_ms)
        } else {
            (
                PagePosition {
                    time: i64::MIN,
                    id: String::new(),
                },
                now + 600_000,
            )
        };
        Ok(Self {
            secret,
            binding,
            position,
            limit,
            expires_ms,
        })
    }
    pub(super) fn finish<T, R>(
        self,
        mut rows: Vec<R>,
        position: impl Fn(&R) -> PagePosition,
        dto: impl Fn(&R) -> ControlResult<T>,
    ) -> ControlResult<ListPage<T>> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        use hmac::{Hmac, Mac};
        let more = rows.len() > self.limit as usize;
        if more {
            rows.truncate(self.limit as usize);
        }
        let next_cursor = if more {
            let payload = CursorPayload {
                binding: self.binding,
                position: position(rows.last().ok_or_else(internal)?),
                expires_ms: self.expires_ms,
            };
            let encoded = URL_SAFE_NO_PAD.encode(canonical(&payload)?.as_bytes());
            let mut mac = Hmac::<Sha256>::new_from_slice(&self.secret).map_err(|_| internal())?;
            mac.update(encoded.as_bytes());
            Some(format!(
                "{}.{}",
                encoded,
                URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
            ))
        } else {
            None
        };
        Ok(ListPage {
            items: rows.iter().map(dto).collect::<ControlResult<_>>()?,
            next_cursor,
        })
    }
}
