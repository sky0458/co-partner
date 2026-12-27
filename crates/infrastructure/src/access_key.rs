//! Machine registration and static access keys. High-entropy secrets have distinct purposes;
//! each database change (including consumption) is serialized in the same SQLite transaction.
use super::*;
use serde_json::{json, Value};

impl LocalIdentityStore {
    pub(super) async fn invite_client(
        &self,
        t: &mut Tx<'_>,
        operator: &str,
        actor: &str,
        read_only: bool,
        now: i64,
    ) -> IdentityResult<Value> {
        let known:bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM principals WHERE id=? AND kind='EXECUTOR' AND enabled=1 AND issuer=?)").bind(actor).bind(&self.profile.issuer).fetch_one(&mut **t).await.map_err(unavailable)?;
        if !known {
            return Err(E::AccessDenied);
        }
        let id = Uuid::new_v4().to_string();
        let secret = format!("cpi_{}", random()?);
        sqlx::query("INSERT INTO mcp_invitations(id,digest,actor_id,grantor_id,read_only,created_sec,expires_sec) VALUES(?,?,?,?,?,?,?)")
          .bind(&id).bind(digest(&secret)).bind(actor).bind(operator).bind(read_only).bind(now).bind(now+900).execute(&mut **t).await.map_err(unavailable)?;
        Self::event(t, Some(operator), Some(&id), "MCP_INVITE_CREATED", now).await?;
        Ok(
            json!({"id":id,"invitation_url":format!("{}/connect#invite={}",self.profile.origin,secret),"expires_sec":now+900}),
        )
    }
    /// Only a POST can redeem an invitation; never promote caller-specified principal/roles.
    pub async fn register_access_client(&self, r: ClientRegistration) -> IdentityResult<Value> {
        if !opaque(&r.invitation, "cpi_")
            || !valid_text(r.name.trim(), 96)
            || r.version.len() > 64
            || r.version.chars().any(char::is_control)
        {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let (iid,actor):(String,String)=sqlx::query_as("UPDATE mcp_invitations SET consumed_sec=? WHERE digest=? AND consumed_sec IS NULL AND revoked_sec IS NULL AND expires_sec>? AND EXISTS(SELECT 1 FROM principals p WHERE p.id=mcp_invitations.actor_id AND p.kind='EXECUTOR' AND p.enabled=1) AND EXISTS(SELECT 1 FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE p.id=mcp_invitations.grantor_id AND p.enabled=1 AND p.kind='HUMAN' AND a.enabled=1 AND a.is_admin=1 AND a.restore_locked=0) RETURNING id,actor_id").bind(now).bind(digest(&r.invitation)).bind(now).fetch_optional(&mut *t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        let cid = Uuid::new_v4().to_string();
        let receipt = if r.defer_key {
            Some(format!("cpr_{}", random()?))
        } else {
            None
        };
        sqlx::query("INSERT INTO mcp_clients(id,invitation_id,name,version,created_sec,receipt_digest,receipt_expires_sec) VALUES(?,?,?,?,?,?,?)").bind(&cid).bind(&iid).bind(r.name.trim()).bind(&r.version).bind(now).bind(receipt.as_deref().map(digest)).bind(receipt.as_ref().map(|_|now+300)).execute(&mut *t).await.map_err(unavailable)?;
        let mut result = json!({"client_id":cid,"mcp_url":self.profile.resource});
        if let Some(raw) = receipt {
            result["receipt"] = json!(raw);
            result["receipt_expires_sec"] = json!(now + 300)
        } else {
            result["key"] =
                Self::create_key(&mut t, &actor, &cid, "Initial key", None, None, now).await?
        }
        Self::event(
            &mut t,
            Some(&actor),
            Some(&cid),
            "MCP_CLIENT_REGISTERED",
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)?;
        Ok(result)
    }
    pub async fn first_access_key(&self, r: FirstKeyRequest) -> IdentityResult<Value> {
        if !principal_id(&r.client_id) || !opaque(&r.receipt, "cpr_") {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let changed=sqlx::query("UPDATE mcp_clients SET receipt_digest=NULL,receipt_expires_sec=NULL WHERE id=? AND revoked_sec IS NULL AND receipt_digest=? AND receipt_expires_sec>?").bind(&r.client_id).bind(digest(&r.receipt)).bind(now).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
        if changed != 1 {
            return Err(E::AccessDenied);
        }
        // The secret receipt authenticates only this registered client. Record its
        // invitation-bound executor, never a principal supplied by the caller.
        let actor: String = sqlx::query_scalar("SELECT i.actor_id FROM mcp_clients c JOIN mcp_invitations i ON i.id=c.invitation_id WHERE c.id=?")
            .bind(&r.client_id).fetch_one(&mut *t).await.map_err(unavailable)?;
        let out =
            Self::create_key(&mut t, &actor, &r.client_id, "Initial key", None, None, now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(out)
    }
    pub(super) async fn create_key(
        t: &mut Tx<'_>,
        operator: &str,
        cid: &str,
        label: &str,
        expires: Option<i64>,
        previous_id: Option<&str>,
        now: i64,
    ) -> IdentityResult<Value> {
        if !principal_id(cid)
            || !valid_text(label.trim(), 96)
            || expires.is_some_and(|v| v <= now || v > 253402300799)
        {
            return Err(E::InvalidRequest);
        }
        let id = Uuid::new_v4().to_string();
        let secret = format!("cpk_{}", random()?);
        let count=sqlx::query("INSERT INTO mcp_access_keys(id,client_id,digest,label,created_sec,expires_sec) SELECT ?,c.id,?,?,?,? FROM mcp_clients c JOIN mcp_invitations i ON i.id=c.invitation_id JOIN principals p ON p.id=i.actor_id WHERE c.id=? AND c.revoked_sec IS NULL AND p.kind='EXECUTOR' AND p.enabled=1").bind(&id).bind(digest(&secret)).bind(label.trim()).bind(now).bind(expires).bind(cid).execute(&mut **t).await.map_err(unavailable)?.rows_affected();
        if count != 1 {
            return Err(E::AccessDenied);
        }
        Self::key_event(
            t,
            operator,
            cid,
            &id,
            previous_id,
            if previous_id.is_some() {
                "MCP_KEY_ROTATED"
            } else {
                "MCP_KEY_CREATED"
            },
            now,
        )
        .await?;
        Ok(json!({"id":id,"client_id":cid,"access_key":secret,"expires_sec":expires}))
    }
    /// Public identifiers only; audit remains meaningful even after a key is deleted.
    /// This participates in the same transaction as the actual credential change.
    pub(super) async fn key_event(
        t: &mut Tx<'_>,
        operator: &str,
        cid: &str,
        id: &str,
        previous_id: Option<&str>,
        event: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query("INSERT INTO identity_admin_events(id,principal_id,client_id,event_name,created_at_ms,key_id,previous_key_id) VALUES(?,?,?,?,?,?,?)")
            .bind(Uuid::new_v4().to_string()).bind(operator).bind(cid).bind(event).bind(now*1000).bind(id).bind(previous_id).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    pub(super) async fn revoke_key(
        t: &mut Tx<'_>,
        cid: &str,
        id: &str,
        now: i64,
    ) -> IdentityResult<()> {
        let n=sqlx::query("UPDATE mcp_access_keys SET revoked_sec=? WHERE client_id=? AND id=? AND revoked_sec IS NULL").bind(now).bind(cid).bind(id).execute(&mut **t).await.map_err(unavailable)?.rows_affected();
        if n != 1 {
            return Err(E::InvalidRequest);
        }
        Ok(())
    }
    /// Shortens an active key's expiration to `now + grace_seconds` (capped at its existing
    /// expiration) without setting `revoked_sec`, enabling zero-migration rotation grace periods.
    pub(super) async fn expire_key_after(
        t: &mut Tx<'_>,
        cid: &str,
        id: &str,
        grace_seconds: i64,
        now: i64,
    ) -> IdentityResult<()> {
        if !(1..=604_800).contains(&grace_seconds) {
            return Err(E::InvalidRequest);
        }
        let deadline = now.saturating_add(grace_seconds);
        let n = sqlx::query(
            "UPDATE mcp_access_keys SET expires_sec = CASE WHEN expires_sec IS NULL THEN ?1 ELSE min(expires_sec, ?1) END WHERE client_id=?2 AND id=?3 AND revoked_sec IS NULL AND (expires_sec IS NULL OR expires_sec > ?4)",
        )
        .bind(deadline)
        .bind(cid)
        .bind(id)
        .bind(now)
        .execute(&mut **t)
        .await
        .map_err(unavailable)?
        .rows_affected();
        if n != 1 {
            return Err(E::InvalidRequest);
        }
        Ok(())
    }
    /// Indexed digest lookup. Revocation, expiration, scope and principal enablement are live.
    pub async fn verify_key(&self, raw: &str) -> IdentityResult<KeyIdentity> {
        if !opaque(raw, "cpk_") {
            return Err(E::AccessDenied);
        }
        let now = time()?;
        let hash = digest(raw);
        let row:Option<(String,Option<i64>,bool,Option<i64>)>=sqlx::query_as("SELECT p.id,k.expires_sec,i.read_only,k.last_used_sec FROM mcp_access_keys k JOIN mcp_clients c ON c.id=k.client_id JOIN mcp_invitations i ON i.id=c.invitation_id JOIN principals p ON p.id=i.actor_id WHERE k.digest=? AND k.revoked_sec IS NULL AND (k.expires_sec IS NULL OR k.expires_sec>?) AND c.revoked_sec IS NULL AND p.enabled=1 AND p.kind='EXECUTOR' AND p.issuer=?").bind(&hash).bind(now).bind(&self.profile.issuer).fetch_optional(&self.repository.pool).await.map_err(unavailable)?;
        let (principal_id, expires, read_only, last) = row.ok_or(E::AccessDenied)?;
        // Persist a coarse last-use time at most once per minute; don't hold a SQLite writer on each call.
        if last.is_none_or(|v| v <= now - 60) {
            sqlx::query("UPDATE mcp_access_keys SET last_used_sec=? WHERE digest=? AND revoked_sec IS NULL AND (last_used_sec IS NULL OR last_used_sec<=?)").bind(now).bind(&hash).bind(now-60).execute(&self.repository.pool).await.map_err(unavailable)?;
        }
        Ok(KeyIdentity {
            principal_id,
            expires_at: expires.unwrap_or(253402300799),
            read_only,
        })
    }
}
