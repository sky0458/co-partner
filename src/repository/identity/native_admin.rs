//! Native authorization administration. All privileged identity changes validate the
//! actual live admin access token under the same SQLite write transaction.
use super::*;
use crate::contracts::observer::{Observation, ObservationPage, Topic};
use crate::contracts::web_admin::*;
use serde_json::{json, Value};

const SETUP_LIFE: i64 = 600;
const KEY_EXPIRY_WARNING_SECS: i64 = 7 * 86400;

impl LocalIdentityStore {
    async fn pristine(t: &mut Tx<'_>) -> IdentityResult<bool> {
        let n:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM principals WHERE kind<>'SYSTEM')+(SELECT count(*) FROM projects)+(SELECT count(*) FROM identity_accounts)+(SELECT count(*) FROM mcp_clients)").fetch_one(&mut **t).await.map_err(unavailable)?;
        Ok(n == 0)
    }
    pub async fn issue_web_setup(&self) -> IdentityResult<String> {
        let now = time()?;
        let mut t = self.write().await?;
        if !Self::pristine(&mut t).await? {
            return Err(E::AccessDenied);
        }
        let used: Option<i64> =
            sqlx::query_scalar("SELECT consumed_sec FROM identity_web_setup WHERE singleton=1")
                .fetch_one(&mut *t)
                .await
                .map_err(unavailable)?;
        if used.is_some() {
            return Err(E::AccessDenied);
        }
        let existing: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM identity_configuration WHERE singleton=1")
                .fetch_optional(&mut *t)
                .await
                .map_err(unavailable)?;
        match existing {
            None => {
                sqlx::query("INSERT INTO identity_configuration(singleton,issuer) VALUES(1,?)")
                    .bind(&self.profile.issuer)
                    .execute(&mut *t)
                    .await
                    .map_err(unavailable)?;
            }
            Some(i) if i == self.profile.issuer => {}
            _ => return Err(E::AccessDenied),
        }
        let secret = format!("cpset_{}", random()?);
        sqlx::query("UPDATE identity_web_setup SET ticket_digest=?,expires_sec=?,window_sec=0,attempt_count=0 WHERE singleton=1 AND consumed_sec IS NULL").bind(digest(&secret)).bind(now+SETUP_LIFE).execute(&mut *t).await.map_err(unavailable)?;
        Self::event(&mut t, None, None, "ISSUE_WEB_SETUP", now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(secret)
    }
    pub async fn web_setup_status(&self) -> IdentityResult<SetupStatus> {
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let (digest, expiry, consumed): (Option<String>, i64, Option<i64>) = sqlx::query_as(
            "SELECT ticket_digest,expires_sec,consumed_sec FROM identity_web_setup WHERE singleton=1",
        )
        .fetch_one(&mut *t)
        .await
        .map_err(unavailable)?;
        let pristine = Self::pristine(&mut t).await?;
        let initialized = !pristine || consumed.is_some();
        t.commit().await.map_err(unavailable)?;
        Ok(SetupStatus {
            initialized,
            available: !initialized && digest.is_some() && expiry > now,
        })
    }
    async fn rate_enrollment(t: &mut Tx<'_>, now: i64) -> IdentityResult<bool> {
        let attempts:i64=sqlx::query_scalar("UPDATE identity_web_setup SET attempt_count=CASE WHEN window_sec<=?-60 THEN 1 ELSE min(attempt_count+1,1000) END,window_sec=CASE WHEN window_sec<=?-60 THEN ? ELSE window_sec END WHERE singleton=1 RETURNING attempt_count").bind(now).bind(now).bind(now).fetch_one(&mut **t).await.map_err(unavailable)?;
        Ok(attempts <= 20)
    }
    #[allow(clippy::too_many_arguments)]
    async fn finish_enrollment(
        &self,
        t: &mut Tx<'_>,
        login: &str,
        display: &str,
        phc: &str,
        admin: bool,
        now: i64,
        event: &str,
    ) -> IdentityResult<WebEnrollmentReceipt> {
        let id = Uuid::new_v4().to_string();
        let recovery = random()?;
        let checkpoint = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES(?,?,?,'HUMAN',?,1,?)").bind(&id).bind(&self.profile.issuer).bind(&id).bind(display).bind(now*1000).execute(&mut **t).await.map_err(|_|E::InvalidRequest)?;
        sqlx::query("INSERT INTO identity_accounts(principal_id,login_name,password_phc,is_admin,created_at_ms,recovery_digest,credential_checkpoint) VALUES(?,?,?,?,?,?,?)").bind(&id).bind(login).bind(phc).bind(admin).bind(now*1000).bind(digest(&recovery)).bind(&checkpoint).execute(&mut **t).await.map_err(|_|E::InvalidRequest)?;
        Self::credential_event(t, &id, event, &checkpoint, now).await?;
        Ok(WebEnrollmentReceipt {
            principal_id: id,
            login: login.into(),
            display_name: display.into(),
            recovery_code: recovery,
            credential_checkpoint: checkpoint,
        })
    }
    async fn valid_setup(t: &mut Tx<'_>, hash: &str, now: i64) -> IdentityResult<bool> {
        let row: (Option<String>, i64, Option<i64>) = sqlx::query_as(
            "SELECT ticket_digest,expires_sec,consumed_sec FROM identity_web_setup WHERE singleton=1",
        )
        .fetch_one(&mut **t)
        .await
        .map_err(unavailable)?;
        Ok(row.2.is_none()
            && row.1 > now
            && row.0.is_some_and(|s| fixed_eq(&s, hash))
            && Self::pristine(t).await?)
    }
    pub async fn web_enroll(&self, input: WebEnrollment) -> IdentityResult<WebEnrollmentReceipt> {
        let code = Zeroizing::new(input.code);
        let password = Zeroizing::new(input.password);
        if !(14..=256).contains(&password.len())
            || !login_name(&input.login)
            || !valid_text(&input.display, 200)
            || !opaque(&code, "cpset_")
        {
            return Err(E::InvalidRequest);
        }
        let hash = digest(&code);
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        if !Self::rate_enrollment(&mut t, now).await? {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        let allowed = Self::valid_setup(&mut t, &hash, now).await?;
        t.commit().await.map_err(unavailable)?;
        if !allowed {
            return Err(E::AccessDenied);
        }
        let phc = self
            .password_workers
            .run(move || hash_password(&password))
            .await
            .map_err(unavailable)??;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        if !Self::valid_setup(&mut t, &hash, now).await? {
            return Err(E::AccessDenied);
        }
        let n=sqlx::query("UPDATE identity_web_setup SET consumed_sec=?,ticket_digest=NULL WHERE singleton=1 AND consumed_sec IS NULL AND ticket_digest=? AND expires_sec>?").bind(now).bind(&hash).bind(now).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
        if n != 1 {
            return Err(E::AccessDenied);
        }
        let receipt = self
            .finish_enrollment(
                &mut t,
                &input.login,
                &input.display,
                &phc,
                true,
                now,
                "WEB_SETUP_ADMIN",
            )
            .await?;
        t.commit().await.map_err(unavailable)?;
        Ok(receipt)
    }
    pub(super) async fn web_admin(
        &self,
        t: &mut Tx<'_>,
        token: &str,
        now: i64,
    ) -> IdentityResult<String> {
        self.check_issuer(t).await?;
        let info = self.web_validate_in(t, token, now).await?;
        if !info.admin {
            return Err(E::AccessDenied);
        }
        Ok(info.principal_id)
    }
    pub async fn workbench_identity(&self, token: &str) -> IdentityResult<String> {
        Ok(self.web_validate(token).await?.principal_id)
    }
    pub async fn management_read(
        &self,
        sid: &str,
        principal: &str,
        admin: bool,
        q: &Observation,
    ) -> IdentityResult<ObservationPage> {
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        Self::require_web_session(&mut t, sid, principal, now).await?;
        let account:Option<i64>=sqlx::query_scalar("SELECT a.is_admin FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN'").bind(principal).fetch_optional(&mut *t).await.map_err(unavailable)?;
        let actual_admin = account == Some(1) && admin;
        if !actual_admin {
            return Err(E::AccessDenied);
        }
        let n = i64::from(q.limit);
        let off = n * i64::from(q.page);
        let (rows, total): (Vec<String>, i64) = match q.topic {
            Topic::ManageClients => {
                let rel = "SELECT json_object('id',c.id,'label',c.name,'version',c.version,'actor',i.actor_id,'actorLabel',p.display_name,'readOnly',i.read_only,'enabled',c.revoked_sec IS NULL,'created',c.created_sec,'lastUsed',(SELECT max(k.last_used_sec) FROM mcp_access_keys k WHERE k.client_id=c.id)) AS row FROM mcp_clients c JOIN mcp_invitations i ON i.id=c.invitation_id JOIN principals p ON p.id=i.actor_id ORDER BY c.created_sec DESC,c.id";
                (
                    sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ? OFFSET ?"))
                        .bind(n)
                        .bind(off)
                        .fetch_all(&mut *t)
                        .await
                        .map_err(unavailable)?,
                    sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                        .fetch_one(&mut *t)
                        .await
                        .map_err(unavailable)?,
                )
            }
            Topic::ManageClientInvitations => {
                let rel = "SELECT json_object('id',i.id,'label',p.display_name,'actor',i.actor_id,'readOnly',i.read_only,'expires',i.expires_sec,'consumed',i.consumed_sec,'revoked',i.revoked_sec) AS row FROM mcp_invitations i JOIN principals p ON p.id=i.actor_id ORDER BY i.created_sec DESC,i.id";
                (
                    sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ? OFFSET ?"))
                        .bind(n)
                        .bind(off)
                        .fetch_all(&mut *t)
                        .await
                        .map_err(unavailable)?,
                    sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                        .fetch_one(&mut *t)
                        .await
                        .map_err(unavailable)?,
                )
            }
            Topic::ManageKeys => {
                let rel = "SELECT json_object('id',k.id,'label',k.label,'clientId',k.client_id,'clientLabel',c.name,'clientEnabled',c.revoked_sec IS NULL,'actorId',i.actor_id,'actorLabel',p.display_name,'expires',k.expires_sec,'lastUsed',k.last_used_sec,'revoked',coalesce(k.revoked_sec,c.revoked_sec),'inGrace',k.revoked_sec IS NULL AND c.revoked_sec IS NULL AND k.expires_sec IS NOT NULL AND k.expires_sec>?1 AND EXISTS(SELECT 1 FROM identity_admin_events ev WHERE ev.previous_key_id=k.id AND ev.event_name='MCP_KEY_ROTATED')) AS row FROM mcp_access_keys k JOIN mcp_clients c ON c.id=k.client_id JOIN mcp_invitations i ON i.id=c.invitation_id JOIN principals p ON p.id=i.actor_id ORDER BY k.created_sec DESC,k.id";
                (
                    sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ?2 OFFSET ?3"))
                        .bind(now)
                        .bind(n)
                        .bind(off)
                        .fetch_all(&mut *t)
                        .await
                        .map_err(unavailable)?,
                    sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                        .bind(now)
                        .fetch_one(&mut *t)
                        .await
                        .map_err(unavailable)?,
                )
            }
            _ => return Err(E::AccessDenied),
        };
        t.commit().await.map_err(unavailable)?;
        Ok(ObservationPage {
            rows: rows
                .into_iter()
                .map(|s| serde_json::from_str(&s).map_err(unavailable))
                .collect::<IdentityResult<_>>()?,
            meta: json!({"total":total,"admin":actual_admin}),
        })
    }
    /// Returns active, non-rotated access keys expiring within 7 days for the Inbox view.
    pub async fn expiring_keys_page(
        &self,
        sid: &str,
        principal: &str,
        limit: u32,
        offset: u64,
    ) -> IdentityResult<(Vec<Value>, u64)> {
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        Self::require_web_session(&mut t, sid, principal, now).await?;
        let is_admin: Option<i64> = sqlx::query_scalar("SELECT a.is_admin FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN'")
            .bind(principal)
            .fetch_optional(&mut *t)
            .await
            .map_err(unavailable)?;
        if is_admin != Some(1) {
            return Err(E::AccessDenied);
        }
        let horizon = now.saturating_add(KEY_EXPIRY_WARNING_SECS);
        let rel = "FROM mcp_access_keys k JOIN mcp_clients c ON c.id=k.client_id \
                   JOIN mcp_invitations i ON i.id=c.invitation_id JOIN principals p ON p.id=i.actor_id \
                   WHERE k.revoked_sec IS NULL AND c.revoked_sec IS NULL AND p.enabled=1 \
                   AND k.expires_sec>?1 AND k.expires_sec<=?2 \
                   AND NOT EXISTS(SELECT 1 FROM identity_admin_events ev WHERE ev.previous_key_id=k.id AND ev.event_name='MCP_KEY_ROTATED')";
        let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {rel}"))
            .bind(now)
            .bind(horizon)
            .fetch_one(&mut *t)
            .await
            .map_err(unavailable)?;
        let raw: Vec<String> = if limit == 0 || offset >= total as u64 {
            Vec::new()
        } else {
            sqlx::query_scalar(&format!("SELECT json_object('id','key:'||k.id,'kind','expiringKey','keyId',k.id,'clientId',k.client_id,'clientLabel',c.name,'actorId',i.actor_id,'actorLabel',p.display_name,'label',k.label,'expires',k.expires_sec,'at',k.expires_sec*1000) {rel} ORDER BY k.expires_sec,k.id LIMIT ?3 OFFSET ?4"))
                .bind(now).bind(horizon).bind(i64::from(limit)).bind(offset as i64)
                .fetch_all(&mut *t).await.map_err(unavailable)?
        };
        t.commit().await.map_err(unavailable)?;
        let rows = raw
            .into_iter()
            .map(|s| serde_json::from_str(&s).map_err(unavailable))
            .collect::<IdentityResult<_>>()?;
        Ok((rows, total as u64))
    }
}

#[cfg(test)]
mod tests;
