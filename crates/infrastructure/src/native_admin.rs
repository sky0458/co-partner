//! Native authorization administration. All privileged identity changes validate the
//! actual live admin access token under the same SQLite write transaction.
use super::*;
use co_partner_contracts::observer::{Observation, ObservationPage, Topic};
use co_partner_contracts::web_admin::*;
use serde_json::{json, Value};

const SETUP_LIFE: i64 = 600;
const INVITE_LIFE: i64 = 86400;

impl NativeOAuth {
    async fn pristine(t: &mut Tx<'_>) -> OAuthResult<bool> {
        let n:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM principals WHERE kind<>'SYSTEM')+(SELECT count(*) FROM projects)+(SELECT count(*) FROM oauth_accounts)+(SELECT count(*) FROM oauth_grants)+(SELECT count(*) FROM oauth_clients WHERE client_type<>'WORKBENCH')").fetch_one(&mut **t).await.map_err(unavailable)?;
        Ok(n == 0)
    }
    pub async fn issue_web_setup(&self) -> OAuthResult<String> {
        let now = time()?;
        let mut t = self.write().await?;
        if !Self::pristine(&mut t).await? {
            return Err(E::AccessDenied);
        }
        let used: Option<i64> =
            sqlx::query_scalar("SELECT consumed_sec FROM oauth_web_setup WHERE singleton=1")
                .fetch_one(&mut *t)
                .await
                .map_err(unavailable)?;
        if used.is_some() {
            return Err(E::AccessDenied);
        }
        let existing: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM oauth_configuration WHERE singleton=1")
                .fetch_optional(&mut *t)
                .await
                .map_err(unavailable)?;
        match existing {
            None => {
                sqlx::query("INSERT INTO oauth_configuration(singleton,issuer) VALUES(1,?)")
                    .bind(&self.profile.issuer)
                    .execute(&mut *t)
                    .await
                    .map_err(unavailable)?;
                sqlx::query("INSERT INTO oauth_clients(client_id,redirect_uri,client_type) VALUES(?,?,'WORKBENCH')").bind(WB).bind(format!("{}/oauth/callback",self.profile.origin)).execute(&mut *t).await.map_err(unavailable)?;
            }
            Some(i) if i == self.profile.issuer => {}
            _ => return Err(E::AccessDenied),
        }
        let secret = format!("cpset_{}", random()?);
        sqlx::query("UPDATE oauth_web_setup SET ticket_digest=?,expires_sec=?,window_sec=0,attempt_count=0 WHERE singleton=1 AND consumed_sec IS NULL").bind(digest(&secret)).bind(now+SETUP_LIFE).execute(&mut *t).await.map_err(unavailable)?;
        Self::event(&mut t, None, None, "ISSUE_WEB_SETUP", now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(secret)
    }
    pub async fn web_setup_status(&self) -> OAuthResult<SetupStatus> {
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let (digest, expiry, consumed): (Option<String>, i64, Option<i64>) = sqlx::query_as(
            "SELECT ticket_digest,expires_sec,consumed_sec FROM oauth_web_setup WHERE singleton=1",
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
    async fn rate_enrollment(t: &mut Tx<'_>, now: i64) -> OAuthResult<bool> {
        let attempts:i64=sqlx::query_scalar("UPDATE oauth_web_setup SET attempt_count=CASE WHEN window_sec<=?-60 THEN 1 ELSE min(attempt_count+1,1000) END,window_sec=CASE WHEN window_sec<=?-60 THEN ? ELSE window_sec END WHERE singleton=1 RETURNING attempt_count").bind(now).bind(now).bind(now).fetch_one(&mut **t).await.map_err(unavailable)?;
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
    ) -> OAuthResult<WebEnrollmentReceipt> {
        let id = Uuid::new_v4().to_string();
        let recovery = random()?;
        let checkpoint = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES(?,?,?,'HUMAN',?,1,?)").bind(&id).bind(&self.profile.issuer).bind(&id).bind(display).bind(now*1000).execute(&mut **t).await.map_err(|_|E::InvalidRequest)?;
        sqlx::query("INSERT INTO oauth_accounts(principal_id,login_name,password_phc,is_admin,created_at_ms,recovery_digest,credential_checkpoint) VALUES(?,?,?,?,?,?,?)").bind(&id).bind(login).bind(phc).bind(admin).bind(now*1000).bind(digest(&recovery)).bind(&checkpoint).execute(&mut **t).await.map_err(|_|E::InvalidRequest)?;
        Self::credential_event(t, &id, event, &checkpoint, now).await?;
        Ok(WebEnrollmentReceipt {
            principal_id: id,
            login: login.into(),
            display_name: display.into(),
            recovery_code: recovery,
            credential_checkpoint: checkpoint,
        })
    }
    async fn valid_setup(t: &mut Tx<'_>, hash: &str, now: i64) -> OAuthResult<bool> {
        let row: (Option<String>, i64, Option<i64>) = sqlx::query_as(
            "SELECT ticket_digest,expires_sec,consumed_sec FROM oauth_web_setup WHERE singleton=1",
        )
        .fetch_one(&mut **t)
        .await
        .map_err(unavailable)?;
        Ok(row.2.is_none()
            && row.1 > now
            && row.0.is_some_and(|s| fixed_eq(&s, hash))
            && Self::pristine(t).await?)
    }
    async fn invite(
        t: &mut Tx<'_>,
        hash: &str,
        now: i64,
    ) -> OAuthResult<Option<(String, String, String, bool, String)>> {
        sqlx::query_as("SELECT i.id,i.login_name,i.display_name,i.is_admin,i.invited_by FROM oauth_web_invites i JOIN oauth_accounts a ON a.principal_id=i.invited_by JOIN principals p ON p.id=a.principal_id WHERE i.ticket_digest=? AND i.expires_sec>? AND i.consumed_sec IS NULL AND i.revoked_sec IS NULL AND a.is_admin=1 AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN'").bind(hash).bind(now).fetch_optional(&mut **t).await.map_err(unavailable)
    }
    pub async fn web_enroll(
        &self,
        input: WebEnrollment,
        setup: bool,
    ) -> OAuthResult<WebEnrollmentReceipt> {
        let code = Zeroizing::new(input.code);
        let password = Zeroizing::new(input.password);
        if !(14..=256).contains(&password.len())
            || (setup && (!login_name(&input.login) || !valid_text(&input.display, 200)))
            || !opaque(&code, if setup { "cpset_" } else { "cpinv_" })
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
        let allowed = if setup {
            Self::valid_setup(&mut t, &hash, now).await?
        } else {
            Self::invite(&mut t, &hash, now).await?.is_some()
        };
        t.commit().await.map_err(unavailable)?;
        if !allowed {
            return Err(E::AccessDenied);
        }
        let slot = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(unavailable)?;
        let phc = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            hash_password(&password)
        })
        .await
        .map_err(unavailable)??;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let receipt = if setup {
            if !Self::valid_setup(&mut t, &hash, now).await? {
                return Err(E::AccessDenied);
            }
            let n=sqlx::query("UPDATE oauth_web_setup SET consumed_sec=?,ticket_digest=NULL WHERE singleton=1 AND consumed_sec IS NULL AND ticket_digest=? AND expires_sec>?").bind(now).bind(&hash).bind(now).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
            if n != 1 {
                return Err(E::AccessDenied);
            }
            self.finish_enrollment(
                &mut t,
                &input.login,
                &input.display,
                &phc,
                true,
                now,
                "WEB_SETUP_ADMIN",
            )
            .await?
        } else {
            let (id, login, display, admin, _) = Self::invite(&mut t, &hash, now)
                .await?
                .ok_or(E::AccessDenied)?;
            let n=sqlx::query("UPDATE oauth_web_invites SET consumed_sec=? WHERE id=? AND consumed_sec IS NULL AND revoked_sec IS NULL AND expires_sec>?").bind(now).bind(id).bind(now).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
            if n != 1 {
                return Err(E::AccessDenied);
            }
            self.finish_enrollment(
                &mut t,
                &login,
                &display,
                &phc,
                admin,
                now,
                "WEB_INVITE_ACCEPT",
            )
            .await?
        };
        t.commit().await.map_err(unavailable)?;
        Ok(receipt)
    }
    async fn web_admin(&self, t: &mut Tx<'_>, token: &str, now: i64) -> OAuthResult<String> {
        self.check_issuer(t).await?;
        let info = self.web_validate_in(t, token, now).await?;
        if !info.admin {
            return Err(E::AccessDenied);
        }
        Ok(info.principal_id)
    }
    pub async fn workbench_identity(&self, token: &str) -> OAuthResult<String> {
        Ok(self.web_validate(token).await?.principal_id)
    }
    pub async fn identity_mutate(&self, token: &str, cmd: IdentityEnvelope) -> OAuthResult<Value> {
        let now = time()?;
        let mut t = self.write().await?;
        let administrator = self.web_admin(&mut t, token, now).await?;
        if !principal_id(&cmd.operation_id) {
            return Err(E::InvalidRequest);
        }
        let request = digest(&serde_json::to_string(&cmd.command).map_err(unavailable)?);
        let receipt:Option<(String,String)>=sqlx::query_as("SELECT request_digest,result_json FROM oauth_web_receipts WHERE principal_id=? AND operation_id=?").bind(&administrator).bind(&cmd.operation_id).fetch_optional(&mut *t).await.map_err(unavailable)?;
        if let Some((stored, value)) = receipt {
            if !fixed_eq(&request, &stored) {
                return Err(E::InvalidRequest);
            };
            let result = serde_json::from_str(&value).map_err(unavailable)?;
            t.commit().await.map_err(unavailable)?;
            return Ok(result);
        }
        let result = match cmd.command {
            IdentityMutation::InviteHuman {
                login,
                display,
                admin,
            } => {
                if !login_name(&login) || !valid_text(&display, 200) {
                    return Err(E::InvalidRequest);
                }
                let existing: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM oauth_accounts WHERE login_name=?")
                        .bind(&login)
                        .fetch_one(&mut *t)
                        .await
                        .map_err(unavailable)?;
                if existing != 0 {
                    return Err(E::InvalidRequest);
                }
                sqlx::query("UPDATE oauth_web_invites SET revoked_sec=? WHERE login_name=? AND consumed_sec IS NULL AND revoked_sec IS NULL AND expires_sec<=?").bind(now).bind(&login).bind(now).execute(&mut *t).await.map_err(unavailable)?;
                let id = Uuid::new_v4().to_string();
                let code = format!("cpinv_{}", random()?);
                sqlx::query("INSERT INTO oauth_web_invites(id,ticket_digest,login_name,display_name,is_admin,invited_by,created_sec,expires_sec) VALUES(?,?,?,?,?,?,?,?)").bind(&id).bind(digest(&code)).bind(login).bind(display).bind(admin).bind(&administrator).bind(now).bind(now+INVITE_LIFE).execute(&mut *t).await.map_err(|_|E::InvalidRequest)?;
                Self::event(&mut t, Some(&administrator), None, "WEB_INVITE_CREATE", now).await?;
                json!({"id":id,"invitation_code":code,"expires_sec":now+INVITE_LIFE})
            }
            IdentityMutation::RevokeInvite { id } => {
                if !principal_id(&id) {
                    return Err(E::InvalidRequest);
                }
                let n=sqlx::query("UPDATE oauth_web_invites SET revoked_sec=? WHERE id=? AND consumed_sec IS NULL AND revoked_sec IS NULL").bind(now).bind(id).execute(&mut *t).await.map_err(unavailable)?.rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                Self::event(&mut t, Some(&administrator), None, "WEB_INVITE_REVOKE", now).await?;
                json!({"ok":true})
            }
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
            IdentityMutation::SetAdministrator { id, admin } => {
                if !principal_id(&id) || id == administrator {
                    return Err(E::AccessDenied);
                }
                let target:Option<i64>=sqlx::query_scalar("SELECT a.is_admin FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN' AND p.issuer=?").bind(&id).bind(&self.profile.issuer).fetch_optional(&mut *t).await.map_err(unavailable)?;
                if target.is_none() {
                    return Err(E::AccessDenied);
                }
                if target == Some(i64::from(admin)) {
                    return Err(E::InvalidRequest);
                }
                // The acting verified admin is distinct and enabled; therefore removing
                // another administrator cannot remove the last effective admin.
                sqlx::query("UPDATE oauth_accounts SET is_admin=? WHERE principal_id=?")
                    .bind(admin)
                    .bind(&id)
                    .execute(&mut *t)
                    .await
                    .map_err(unavailable)?;
                sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE actor_id=? AND revoked_sec IS NULL").bind(now).bind(&id).execute(&mut *t).await.map_err(unavailable)?;
                Self::revoke_web_actor(&mut t, &id, Some(&administrator), "WEB_ADMIN_CHANGED", now)
                    .await?;
                if !admin {
                    Self::revoke_invites(&mut t, Some(&id), now).await?;
                }
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    if admin {
                        "WEB_ADMIN_GRANTED"
                    } else {
                        "WEB_ADMIN_REVOKED"
                    },
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::RegisterClient {
                client_id,
                redirect_uri,
                actor_id,
                grantor_id,
                client_type,
            } => {
                if !id_text(&client_id)
                    || client_id == WB
                    || !principal_id(&actor_id)
                    || !matches!(client_type.as_str(), "PUBLIC" | "CONFIDENTIAL" | "SERVICE")
                {
                    return Err(E::InvalidRequest);
                }
                let service = client_type == "SERVICE";
                if service != redirect_uri.is_none() || (service && grantor_id.is_some()) {
                    return Err(E::InvalidRequest);
                }
                if let Some(uri) = redirect_uri.as_deref() {
                    parsed_redirect(uri)?;
                }
                let exists:i64=sqlx::query_scalar("SELECT count(*) FROM principals WHERE id=? AND issuer=? AND kind='EXECUTOR' AND enabled=1").bind(&actor_id).bind(&self.profile.issuer).fetch_one(&mut *t).await.map_err(unavailable)?;
                if exists != 1 {
                    return Err(E::AccessDenied);
                }
                let secret = if client_type == "PUBLIC" {
                    None
                } else {
                    Some(random()?)
                };
                let grantor = if service {
                    None
                } else {
                    let selected = grantor_id.as_deref().unwrap_or(&administrator);
                    if !principal_id(selected) {
                        return Err(E::InvalidRequest);
                    }
                    let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE p.id=? AND p.issuer=? AND p.kind='HUMAN' AND p.enabled=1 AND a.enabled=1 AND a.restore_locked=0)").bind(selected).bind(&self.profile.issuer).fetch_one(&mut *t).await.map_err(unavailable)?;
                    if !valid {
                        return Err(E::AccessDenied);
                    }
                    Some(selected)
                };
                sqlx::query("INSERT INTO oauth_clients(client_id,redirect_uri,grantor_id,actor_id,secret_digest,client_type) VALUES(?,?,?,?,?,?)").bind(&client_id).bind(redirect_uri).bind(grantor).bind(actor_id).bind(secret.as_deref().map(digest)).bind(client_type).execute(&mut *t).await.map_err(|_|E::InvalidRequest)?;
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&client_id),
                    "WEB_CLIENT_REGISTER",
                    now,
                )
                .await?;
                json!({"id":client_id,"client_secret":secret})
            }
            IdentityMutation::DisableClient { id } => {
                if !id_text(&id) || id == WB {
                    return Err(E::InvalidRequest);
                }
                let n = sqlx::query(
                    "UPDATE oauth_clients SET enabled=0 WHERE client_id=? AND enabled=1",
                )
                .bind(&id)
                .execute(&mut *t)
                .await
                .map_err(unavailable)?
                .rows_affected();
                if n != 1 {
                    return Err(E::InvalidRequest);
                }
                sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE client_id=? AND revoked_sec IS NULL").bind(now).bind(&id).execute(&mut *t).await.map_err(unavailable)?;
                sqlx::query("DELETE FROM oauth_pending WHERE client_id=?")
                    .bind(&id)
                    .execute(&mut *t)
                    .await
                    .map_err(unavailable)?;
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "WEB_CLIENT_DISABLED",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
            IdentityMutation::RevokeGrant { id } => {
                if !principal_id(&id) {
                    return Err(E::InvalidRequest);
                }
                let g = Self::grant(&mut t, &id).await?;
                // Includes own sessions only on explicit user selection; no silent rotation.
                Self::revoke_family(&mut t, &g, now, "WEB_GRANT_REVOKED").await?;
                Self::event(
                    &mut t,
                    Some(&administrator),
                    Some(&id),
                    "WEB_GRANT_ADMIN",
                    now,
                )
                .await?;
                json!({"ok":true})
            }
        };

        let mut safe = result.clone();
        if let Some(obj) = safe.as_object_mut() {
            let hidden = obj.remove("invitation_code").is_some_and(|v| !v.is_null())
                | obj.remove("client_secret").is_some_and(|v| !v.is_null());
            if hidden {
                obj.insert("secretAlreadyShown".into(), json!(true));
            }
        }
        sqlx::query("INSERT INTO oauth_web_receipts(principal_id,operation_id,request_digest,result_json,created_sec) VALUES(?,?,?,?,?)").bind(&administrator).bind(&cmd.operation_id).bind(&request).bind(safe.to_string()).bind(now).execute(&mut *t).await.map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        Ok(result)
    }
    pub async fn management_read(
        &self,
        sid: &str,
        principal: &str,
        admin: bool,
        q: &Observation,
    ) -> OAuthResult<ObservationPage> {
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        Self::require_web_session(&mut t, sid, principal, time()?).await?;
        let account:Option<i64>=sqlx::query_scalar("SELECT a.is_admin FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN'").bind(principal).fetch_optional(&mut *t).await.map_err(unavailable)?;
        let actual_admin = account == Some(1) && admin;
        let n = i64::from(q.limit);
        let off = n * i64::from(q.page);
        let rel=match q.topic{
            Topic::ManageMe=>{let row=sqlx::query("SELECT id,display_name FROM principals WHERE id=? AND kind='HUMAN' AND enabled=1").bind(principal).fetch_optional(&mut *t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;if account.is_none(){return Err(E::AccessDenied)};t.commit().await.map_err(unavailable)?;return Ok(ObservationPage{rows:vec![json!({"id":row.get::<String,_>("id"),"label":row.get::<String,_>("display_name"),"admin":actual_admin})],meta:json!({"total":1})})}
            Topic::ManageUsers if actual_admin=>"SELECT json_object('id',p.id,'label',p.display_name,'kind',p.kind,'enabled',p.enabled AND coalesce(a.enabled,1),'login',a.login_name,'admin',coalesce(a.is_admin,0),'engine',ep.engine,'model',ep.model_label,'capabilities',json(coalesce(ep.capabilities_json,'[]')),'profileRevision',CAST(ep.revision AS TEXT),'profileEnabled',ep.enabled) AS row FROM principals p LEFT JOIN oauth_accounts a ON a.principal_id=p.id LEFT JOIN executor_profiles ep ON ep.principal_id=p.id WHERE p.kind IN ('HUMAN','EXECUTOR') AND (?1 IS NULL OR instr(lower(p.display_name),lower(?1))>0 OR instr(p.id,?1)>0 OR instr(lower(coalesce(a.login_name,'')),lower(?1))>0) AND (?2 IS NULL OR (?2='ENABLED_EXECUTOR' AND p.kind='EXECUTOR' AND p.enabled=1) OR (?2='ENABLED_HUMAN' AND p.kind='HUMAN' AND p.enabled=1 AND a.enabled=1 AND a.restore_locked=0)) ORDER BY p.display_name,p.id",
            Topic::ManageClients if actual_admin=>"SELECT json_object('id',client_id,'label',client_id,'type',client_type,'redirect',redirect_uri,'actor',actor_id,'grantor',grantor_id,'enabled',enabled) AS row FROM oauth_clients ORDER BY client_id",
            Topic::ManageInvites if actual_admin=>"SELECT json_object('id',id,'label',display_name,'login',login_name,'admin',is_admin,'expires',expires_sec,'consumed',consumed_sec,'revoked',revoked_sec) AS row FROM oauth_web_invites ORDER BY created_sec DESC,id",
            Topic::ManageGrants if actual_admin=>"SELECT json_object('id',grant_id,'label',client_id,'actor',actor_id,'grantor',grantor_id,'scope',oauth_scope,'expires',expires_sec,'revoked',revoked_sec) AS row FROM oauth_grants ORDER BY created_sec DESC,grant_id",
            _=>return Err(E::AccessDenied)
        };
        let (rows, total): (Vec<String>, i64) = if q.topic == Topic::ManageUsers {
            (
                sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ?3 OFFSET ?4"))
                    .bind(&q.keyword)
                    .bind(&q.status)
                    .bind(n)
                    .bind(off)
                    .fetch_all(&mut *t)
                    .await
                    .map_err(unavailable)?,
                sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                    .bind(&q.keyword)
                    .bind(&q.status)
                    .fetch_one(&mut *t)
                    .await
                    .map_err(unavailable)?,
            )
        } else {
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
        };
        t.commit().await.map_err(unavailable)?;
        Ok(ObservationPage {
            rows: rows
                .into_iter()
                .map(|s| serde_json::from_str(&s).map_err(unavailable))
                .collect::<OAuthResult<_>>()?,
            meta: json!({"total":total,"admin":actual_admin}),
        })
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
        let auth = NativeOAuth::connect(repo.clone(), "https://setup.example.invalid", true)
            .await
            .unwrap();
        let expired = auth.issue_web_setup().await.unwrap();
        sqlx::query("UPDATE oauth_web_setup SET expires_sec=0 WHERE singleton=1")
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
            auth.web_enroll(request(old, "expired"), true).await,
            Err(E::AccessDenied)
        ));
        let (a, b) = tokio::join!(
            auth.web_enroll(request(code.clone(), "first"), true),
            auth.web_enroll(request(code.clone(), "second"), true)
        );
        assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
        assert!(auth.web_setup_status().await.unwrap().initialized);
        assert!(!auth.web_setup_status().await.unwrap().available);
        assert!(matches!(auth.issue_web_setup().await, Err(E::AccessDenied)));
        assert!(matches!(
            auth.web_enroll(request(code, "third"), true).await,
            Err(E::AccessDenied)
        ));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_accounts WHERE is_admin=1")
            .fetch_one(&repo.pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let consumed: Option<String> =
            sqlx::query_scalar("SELECT ticket_digest FROM oauth_web_setup WHERE singleton=1")
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        assert!(consumed.is_none());
    }
}
