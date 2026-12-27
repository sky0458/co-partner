//! Native authorization administration. All privileged identity changes validate the
//! actual live admin access token under the same SQLite write transaction.
use super::*;
use co_partner_contracts::observer::{Observation, ObservationPage, Topic};
use co_partner_contracts::web_admin::*;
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
    async fn web_admin(&self, t: &mut Tx<'_>, token: &str, now: i64) -> IdentityResult<String> {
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
    pub async fn identity_mutate(
        &self,
        token: &str,
        cmd: IdentityEnvelope,
    ) -> IdentityResult<Value> {
        let now = time()?;
        let mut t = self.write().await?;
        let administrator = self.web_admin(&mut t, token, now).await?;
        if !principal_id(&cmd.operation_id) {
            return Err(E::InvalidRequest);
        }
        let request = digest(&serde_json::to_string(&cmd.command).map_err(unavailable)?);
        let receipt:Option<(String,String)>=sqlx::query_as("SELECT request_digest,result_json FROM identity_web_receipts WHERE principal_id=? AND operation_id=?").bind(&administrator).bind(&cmd.operation_id).fetch_optional(&mut *t).await.map_err(unavailable)?;
        if let Some((stored, value)) = receipt {
            if !fixed_eq(&request, &stored) {
                return Err(E::InvalidRequest);
            };
            let result = serde_json::from_str(&value).map_err(unavailable)?;
            t.commit().await.map_err(unavailable)?;
            return Ok(result);
        }
        let result = match cmd.command {
            IdentityMutation::CreateExecutor { display } => {
                if !valid_text(&display, 200) {
                    return Err(E::InvalidRequest);
                }
                let id = Uuid::new_v4().to_string();
                sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES(?,?,?,'EXECUTOR',?,1,?)").bind(&id).bind(&self.profile.issuer).bind(&id).bind(display).bind(now*1000).execute(&mut *t).await.map_err(unavailable)?;
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "WEB_EXECUTOR_CREATE",
                    now,
                )
                .await?;
                json!({"id":id})
            }
            IdentityMutation::Rename { id, display } => {
                if !principal_id(&id) || !valid_text(&display, 200) {
                    return Err(E::InvalidRequest);
                }
                let n=sqlx::query("UPDATE principals SET display_name=? WHERE id=? AND issuer=? AND kind IN ('HUMAN','EXECUTOR') AND enabled=1").bind(display).bind(&id).bind(&self.profile.issuer).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "WEB_IDENTITY_RENAME",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::InviteClient {
                actor_id,
                read_only,
            } => {
                self.invite_client(&mut t, &administrator, &actor_id, read_only, now)
                    .await?
            }
            IdentityMutation::RevokeClientInvitation { id } => {
                let n=sqlx::query("UPDATE mcp_invitations SET revoked_sec=? WHERE id=? AND consumed_sec IS NULL AND revoked_sec IS NULL").bind(now).bind(&id).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "MCP_INVITE_REVOKED",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::DisableClient { id } => {
                let n=sqlx::query("UPDATE mcp_clients SET revoked_sec=?,receipt_digest=NULL,receipt_expires_sec=NULL WHERE id=? AND revoked_sec IS NULL").bind(now).bind(&id).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "MCP_CLIENT_DISABLED",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::CreateKey {
                client_id,
                label,
                expires_sec,
            } => {
                Self::create_key(
                    &mut t,
                    &administrator,
                    &client_id,
                    &label,
                    expires_sec,
                    None,
                    now,
                )
                .await?
            }
            IdentityMutation::RotateKey {
                client_id,
                id,
                label,
                expires_sec,
                grace_seconds,
            } => {
                match grace_seconds {
                    None | Some(0) => Self::revoke_key(&mut t, &client_id, &id, now).await?,
                    Some(g) => Self::expire_key_after(&mut t, &client_id, &id, g, now).await?,
                }
                Self::create_key(
                    &mut t,
                    &administrator,
                    &client_id,
                    &label,
                    expires_sec,
                    Some(&id),
                    now,
                )
                .await?
            }
            IdentityMutation::RevokeKey { client_id, id } => {
                Self::revoke_key(&mut t, &client_id, &id, now).await?;
                Self::key_event(
                    &mut t,
                    &administrator,
                    &client_id,
                    &id,
                    None,
                    "MCP_KEY_REVOKED",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::DeleteKey { client_id, id } => {
                let n = sqlx::query("DELETE FROM mcp_access_keys WHERE id=? AND client_id=?")
                    .bind(&id)
                    .bind(&client_id)
                    .execute(&mut *t)
                    .await
                    .map_err(unavailable)?
                    .rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                Self::key_event(
                    &mut t,
                    &administrator,
                    &client_id,
                    &id,
                    None,
                    "MCP_KEY_DELETED",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
        };

        let mut safe = result.clone();
        if let Some(obj) = safe.as_object_mut() {
            let hidden =
                obj.remove("invitation_url").is_some() | obj.remove("access_key").is_some();
            if hidden {
                obj.insert("secretAlreadyShown".into(), json!(true));
            }
        }
        sqlx::query("INSERT INTO identity_web_receipts(principal_id,operation_id,request_digest,result_json,created_sec) VALUES(?,?,?,?,?)").bind(&administrator).bind(&cmd.operation_id).bind(&request).bind(safe.to_string()).bind(now).execute(&mut *t).await.map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        Ok(result)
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
mod tests {
    use super::*;
    #[tokio::test]
    async fn setup_rotates_only_before_use_and_atomic_first_administrator() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let repo = SqliteRepository::open(&dir.path().join("native.sqlite"))
            .await
            .unwrap();
        let auth = LocalIdentityStore::connect(repo.clone(), "https://setup.example.invalid", true)
            .await
            .unwrap();
        let expired = auth.issue_web_setup().await.unwrap();
        sqlx::query("UPDATE identity_web_setup SET expires_sec=0 WHERE singleton=1")
            .execute(&repo.pool)
            .await
            .unwrap();
        assert!(!auth.web_setup_status().await.unwrap().available);
        let old = auth.issue_web_setup().await.unwrap();
        assert_ne!(expired, old);
        let code = auth.issue_web_setup().await.unwrap();
        assert!(auth.web_setup_status().await.unwrap().available);
        let request = |value: String, login: &str| WebEnrollment {
            code: value,
            csrf: "transport-test-not-used-in-domain".into(),
            login: login.into(),
            display: "Synthetic independent person".into(),
            password: "fixture-long-random-password".into(),
        };
        assert!(matches!(
            auth.web_enroll(request(old, "expired")).await,
            Err(E::AccessDenied)
        ));
        let (a, b) = tokio::join!(
            auth.web_enroll(request(code.clone(), "first")),
            auth.web_enroll(request(code.clone(), "second"))
        );
        assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
        assert!(auth.web_setup_status().await.unwrap().initialized);
        assert!(!auth.web_setup_status().await.unwrap().available);
        assert!(matches!(auth.issue_web_setup().await, Err(E::AccessDenied)));
        assert!(matches!(
            auth.web_enroll(request(code, "third")).await,
            Err(E::AccessDenied)
        ));
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM identity_accounts WHERE is_admin=1")
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        assert_eq!(count, 1);
        let consumed: Option<String> =
            sqlx::query_scalar("SELECT ticket_digest FROM identity_web_setup WHERE singleton=1")
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        assert!(consumed.is_none());
    }

    #[tokio::test]
    async fn rotate_key_with_grace_period_keeps_old_key_valid_until_deadline() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let repo = SqliteRepository::open(&dir.path().join("grace.sqlite"))
            .await
            .unwrap();
        let auth = LocalIdentityStore::connect(repo.clone(), "https://grace.example.invalid", true)
            .await
            .unwrap();
        let setup = auth.issue_web_setup().await.unwrap();
        auth.web_enroll(WebEnrollment {
            code: setup,
            csrf: "test".into(),
            login: "admin".into(),
            display: "Admin".into(),
            password: "fixture-long-random-password".into(),
        })
        .await
        .unwrap();
        let login = auth
            .web_login("admin", "fixture-long-random-password".into(), None)
            .await
            .unwrap();
        let exec = auth
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::CreateExecutor {
                        display: "Dev Agent".into(),
                    },
                },
            )
            .await
            .unwrap();
        let actor_id = exec["id"].as_str().unwrap().to_string();
        let inv = auth
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::InviteClient {
                        actor_id: actor_id.clone(),
                        read_only: false,
                    },
                },
            )
            .await
            .unwrap();
        let raw_inv = inv["invitation_url"]
            .as_str()
            .unwrap()
            .split("#invite=")
            .nth(1)
            .unwrap()
            .to_string();
        let reg = auth
            .register_access_client(ClientRegistration {
                invitation: raw_inv,
                name: "Dev CLI".into(),
                version: "1.0".into(),
                defer_key: false,
            })
            .await
            .unwrap();
        let client_id = reg["client_id"].as_str().unwrap().to_string();
        let old_key_id = reg["key"]["id"].as_str().unwrap().to_string();
        let old_secret = reg["key"]["access_key"].as_str().unwrap().to_string();

        // Reject negative or >7d grace period.
        assert!(matches!(
            auth.identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::RotateKey {
                        client_id: client_id.clone(),
                        id: old_key_id.clone(),
                        label: "Rotated".into(),
                        expires_sec: None,
                        grace_seconds: Some(-10),
                    },
                },
            )
            .await,
            Err(E::InvalidRequest)
        ));

        // Rotate with 1 hour grace period.
        let rotated = auth
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::RotateKey {
                        client_id: client_id.clone(),
                        id: old_key_id.clone(),
                        label: "Rotated 90d".into(),
                        expires_sec: Some(time().unwrap() + 90 * 86400),
                        grace_seconds: Some(3600),
                    },
                },
            )
            .await
            .unwrap();
        let new_key_id = rotated["id"].as_str().unwrap().to_string();
        let new_secret = rotated["access_key"].as_str().unwrap().to_string();

        // Both old (in grace) and new keys authenticate during grace window.
        assert_eq!(
            auth.verify_key(&old_secret).await.unwrap().principal_id,
            actor_id
        );
        assert_eq!(
            auth.verify_key(&new_secret).await.unwrap().principal_id,
            actor_id
        );

        // ManageKeys flags old key as inGrace=true and new key as inGrace=false.
        let keys_q: Observation = serde_json::from_value(json!({"topic":"manageKeys"})).unwrap();
        let keys_page = auth
            .management_read(
                &login.info.session_id,
                &login.info.principal_id,
                true,
                &keys_q,
            )
            .await
            .unwrap();
        let old_row = keys_page
            .rows
            .iter()
            .find(|r| r["id"] == old_key_id)
            .unwrap();
        let new_row = keys_page
            .rows
            .iter()
            .find(|r| r["id"] == new_key_id)
            .unwrap();
        assert_eq!(old_row["inGrace"], json!(1));
        assert_eq!(new_row["inGrace"], json!(0));

        // Old key in grace does NOT trigger expiring_keys_inbox warning.
        let (inbox_keys, _) = auth
            .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 100, 0)
            .await
            .unwrap();
        assert!(inbox_keys.is_empty());

        // Simulate grace expiry: old key fails authentication immediately.
        sqlx::query("UPDATE mcp_access_keys SET created_sec=1, expires_sec=2 WHERE id=?")
            .bind(&old_key_id)
            .execute(&repo.pool)
            .await
            .unwrap();
        assert!(auth.verify_key(&old_secret).await.is_err());
        assert_eq!(
            auth.verify_key(&new_secret).await.unwrap().principal_id,
            actor_id
        );

        // Rotate new key with grace_seconds = Some(0) revokes immediately.
        let rotated2 = auth
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::RotateKey {
                        client_id: client_id.clone(),
                        id: new_key_id,
                        label: "Immediate".into(),
                        expires_sec: Some(time().unwrap() + 3 * 86400),
                        grace_seconds: Some(0),
                    },
                },
            )
            .await
            .unwrap();
        assert!(auth.verify_key(&new_secret).await.is_err());
        assert!(auth
            .verify_key(rotated2["access_key"].as_str().unwrap())
            .await
            .is_ok());
        // Expiring within 3 days appears in expiring_keys_inbox.
        let (inbox_keys, _) = auth
            .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 100, 0)
            .await
            .unwrap();
        assert_eq!(inbox_keys.len(), 1);
        assert_eq!(inbox_keys[0]["keyId"], rotated2["id"]);
        // Synthetic public IDs and test-only digests in the isolated file database.
        for n in 0..53 {
            sqlx::query("INSERT INTO mcp_access_keys(id,client_id,digest,label,created_sec,expires_sec) VALUES(?,?,?,?,?,?)")
                .bind(format!("warn-{n:02}")).bind(&client_id).bind(format!("{n:064x}")).bind("Fixture").bind(1).bind(time().unwrap()+3600)
                .execute(&repo.pool).await.unwrap();
        }
        let mut ids = std::collections::BTreeSet::new();
        for offset in [0, 20, 40, 60] {
            let (rows, total) = auth
                .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 20, offset)
                .await
                .unwrap();
            assert_eq!(total, 54);
            for row in rows {
                assert!(ids.insert(row["keyId"].as_str().unwrap().to_owned()));
            }
        }
        assert_eq!(ids.len(), 54);
    }
}
