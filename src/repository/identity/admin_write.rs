//! Privileged access to local identity rows. The administrator, time and
//! request digest are fixed for the lifetime of the SQLite write transaction.
use super::*;
use crate::contracts::web_admin::IdentityEnvelope;
use serde_json::{json, Value};

/// Only a fresh, authenticated command may write. Replays contain no secrets.
pub enum AdminCommand<'a> {
    Replay(Value),
    Conflict,
    New(AdminWrite<'a>),
}

/// An uncommitted command rolls back, including its related audit events.
pub struct AdminWrite<'a> {
    store: &'a LocalIdentityStore,
    tx: Tx<'a>,
    administrator: String,
    operation_id: String,
    request: String,
    now: i64,
}

impl LocalIdentityStore {
    /// Validate the live admin session under the same lock as the receipt lookup.
    pub async fn begin_admin(
        &self,
        token: &str,
        cmd: &IdentityEnvelope,
    ) -> IdentityResult<AdminCommand<'_>> {
        let now = time()?;
        let mut tx = self.write().await?;
        let administrator = self.web_admin(&mut tx, token, now).await?;
        if !principal_id(&cmd.operation_id) {
            return Err(E::InvalidRequest);
        }
        let request = digest(&serde_json::to_string(&cmd.command).map_err(unavailable)?);
        let receipt: Option<(String, String)> = sqlx::query_as(
            "SELECT request_digest,result_json FROM identity_web_receipts
             WHERE principal_id=? AND operation_id=?",
        )
        .bind(&administrator)
        .bind(&cmd.operation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?;
        if let Some((stored, value)) = receipt {
            if !fixed_eq(&request, &stored) {
                return Ok(AdminCommand::Conflict);
            }
            let result = serde_json::from_str(&value).map_err(unavailable)?;
            tx.commit().await.map_err(unavailable)?;
            return Ok(AdminCommand::Replay(result));
        }
        Ok(AdminCommand::New(AdminWrite {
            store: self,
            tx,
            administrator,
            operation_id: cmd.operation_id.clone(),
            request,
            now,
        }))
    }
}

impl AdminWrite<'_> {
    async fn event(&mut self, id: &str, name: &str) -> IdentityResult<()> {
        LocalIdentityStore::event(
            &mut self.tx,
            Some(&self.administrator),
            Some(id),
            name,
            self.now,
        )
        .await
    }

    /// Register an enabled executor in the current issuer.
    pub async fn insert_executor(&mut self, id: &str, display: &str) -> IdentityResult<()> {
        if !valid_text(display, 200) {
            return Err(E::InvalidRequest);
        }
        sqlx::query(
            "INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms)
             VALUES(?,?,?,'EXECUTOR',?,1,?)",
        )
        .bind(id)
        .bind(&self.store.profile.issuer)
        .bind(id)
        .bind(display)
        .bind(self.now * 1000)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        self.event(id, "WEB_EXECUTOR_CREATE").await
    }

    /// Rename only a current, enabled human or executor.
    pub async fn rename(&mut self, id: &str, display: &str) -> IdentityResult<()> {
        if !principal_id(id) || !valid_text(display, 200) {
            return Err(E::InvalidRequest);
        }
        let changed = sqlx::query(
            "UPDATE principals SET display_name=? WHERE id=? AND issuer=?
             AND kind IN ('HUMAN','EXECUTOR') AND enabled=1",
        )
        .bind(display)
        .bind(id)
        .bind(&self.store.profile.issuer)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?
        .rows_affected();
        if changed != 1 {
            return Err(E::InvalidRequest);
        }
        self.event(id, "WEB_IDENTITY_RENAME").await
    }

    /// Only the initial response contains the unredacted invitation.
    pub async fn invite(&mut self, actor: &str, read_only: bool) -> IdentityResult<Value> {
        self.store
            .invite_client(
                &mut self.tx,
                &self.administrator,
                actor,
                read_only,
                self.now,
            )
            .await
    }

    /// Revoke a still unused invitation.
    pub async fn revoke_invitation(&mut self, id: &str) -> IdentityResult<()> {
        let changed = sqlx::query(
            "UPDATE mcp_invitations SET revoked_sec=? WHERE id=? AND consumed_sec IS NULL AND revoked_sec IS NULL",
        ).bind(self.now).bind(id).execute(&mut *self.tx).await.map_err(unavailable)?.rows_affected();
        if changed != 1 {
            return Err(E::InvalidRequest);
        }
        self.event(id, "MCP_INVITE_REVOKED").await
    }

    /// Revoking a client also invalidates its pending registration receipt.
    pub async fn disable_client(&mut self, id: &str) -> IdentityResult<()> {
        let changed = sqlx::query(
            "UPDATE mcp_clients SET revoked_sec=?,receipt_digest=NULL,receipt_expires_sec=NULL
             WHERE id=? AND revoked_sec IS NULL",
        )
        .bind(self.now)
        .bind(id)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?
        .rows_affected();
        if changed != 1 {
            return Err(E::InvalidRequest);
        }
        self.event(id, "MCP_CLIENT_DISABLED").await
    }

    /// Atomic key insertion and audit. For rotation, link the previous public ID.
    pub async fn issue_key(
        &mut self,
        client: &str,
        label: &str,
        expires: Option<i64>,
        previous: Option<&str>,
    ) -> IdentityResult<Value> {
        LocalIdentityStore::create_key(
            &mut self.tx,
            &self.administrator,
            client,
            label,
            expires,
            previous,
            self.now,
        )
        .await
    }

    /// Mark the old key revoked. The caller records a rotation or revocation.
    pub async fn retire_key(&mut self, client: &str, id: &str) -> IdentityResult<()> {
        LocalIdentityStore::revoke_key(&mut self.tx, client, id, self.now).await
    }

    /// Preserve any earlier expiration already attached to the key.
    pub async fn shorten_key(&mut self, client: &str, id: &str, grace: i64) -> IdentityResult<()> {
        LocalIdentityStore::expire_key_after(&mut self.tx, client, id, grace, self.now).await
    }

    /// Record a standalone revocation with no replacement.
    pub async fn record_revocation(&mut self, client: &str, id: &str) -> IdentityResult<()> {
        LocalIdentityStore::key_event(
            &mut self.tx,
            &self.administrator,
            client,
            id,
            None,
            "MCP_KEY_REVOKED",
            self.now,
        )
        .await
    }

    /// Delete the scoped key and retain its public ID in audit.
    pub async fn delete_key(&mut self, client: &str, id: &str) -> IdentityResult<()> {
        let changed = sqlx::query("DELETE FROM mcp_access_keys WHERE id=? AND client_id=?")
            .bind(id)
            .bind(client)
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?
            .rows_affected();
        if changed != 1 {
            return Err(E::InvalidRequest);
        }
        LocalIdentityStore::key_event(
            &mut self.tx,
            &self.administrator,
            client,
            id,
            None,
            "MCP_KEY_DELETED",
            self.now,
        )
        .await
    }

    /// Save only the replay-safe fields, then commit the privileged operation.
    pub async fn finish(mut self, result: &Value) -> IdentityResult<()> {
        let mut safe = result.clone();
        if let Some(obj) = safe.as_object_mut() {
            let hidden =
                obj.remove("invitation_url").is_some() | obj.remove("access_key").is_some();
            if hidden {
                obj.insert("secretAlreadyShown".into(), json!(true));
            }
        }
        sqlx::query(
            "INSERT INTO identity_web_receipts(principal_id,operation_id,request_digest,result_json,created_sec)
             VALUES(?,?,?,?,?)",
        ).bind(&self.administrator).bind(&self.operation_id).bind(&self.request).bind(safe.to_string()).bind(self.now)
            .execute(&mut *self.tx).await.map_err(unavailable)?;
        self.tx.commit().await.map_err(unavailable)
    }
}
