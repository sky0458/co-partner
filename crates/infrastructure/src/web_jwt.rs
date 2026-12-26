//! Browser-only JWT. The JWT signature is not authorization: every use must also
//! find the unexpired, unrevoked session and current enabled account in SQLite.
use super::*;
use co_partner_contracts::{
    observer::{Observation, ObservationPage},
    web_session::*,
};
use jsonwebtoken::{
    decode, decode_header, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

const LIFE: i64 = 7 * 86400;
const KIND: &str = "cp-web+jwt";
const LIVE: &str = " FROM web_jwt_sessions s JOIN identity_accounts a ON a.principal_id=s.principal_id JOIN principals p ON p.id=a.principal_id JOIN web_jwt_signing k ON k.singleton=1 AND k.key_id=s.key_id WHERE p.kind='HUMAN' AND p.enabled=1 AND a.enabled=1 AND a.restore_locked=0 AND a.credential_revision=s.credential_revision AND a.is_admin=s.is_admin AND s.revoked_sec IS NULL";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    sid: String,
    jti: String,
    csrf: String,
    iat: i64,
    exp: i64,
}
#[derive(sqlx::FromRow)]
struct LoginAccount {
    principal_id: String,
    login_name: String,
    display_name: String,
    password_phc: String,
    credential_revision: i64,
    is_admin: i64,
}
impl LocalIdentityStore {
    const WEB_ACCOUNT_QUERY: &str = "SELECT a.principal_id,a.login_name,p.display_name,a.password_phc,a.credential_revision,a.is_admin FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.login_name=? AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN' AND (p.issuer=? OR (a.is_admin=0 AND EXISTS(SELECT 1 FROM identity_admin_events e WHERE e.principal_id=p.id AND e.event_name='OWNER_BIND') AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=p.id AND m.role='OWNER' AND m.revoked_at_ms IS NULL)))";

    async fn password_proof(&self, login: &str, password: String) -> IdentityResult<LoginAccount> {
        let secret = Zeroizing::new(password);
        if login.len() > 64 || secret.len() > 256 || secret.is_empty() {
            return Err(E::AccessDenied);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        // Uniform rate limit for local Web login credentials. No username-specific
        // observable distinction between unknown/disabled/wrong-password users.
        let count:i64=sqlx::query_scalar("INSERT INTO identity_login_rate(singleton,window_sec,attempt_count) VALUES(1,?,1) ON CONFLICT(singleton) DO UPDATE SET window_sec=CASE WHEN window_sec<=excluded.window_sec-60 THEN excluded.window_sec ELSE window_sec END,attempt_count=CASE WHEN window_sec<=excluded.window_sec-60 THEN 1 ELSE min(attempt_count+1,1000) END RETURNING attempt_count").bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
        sqlx::query("DELETE FROM identity_account_rate WHERE window_sec<=?")
            .bind(now - 60)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        if count > 40 {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        let attempts:i64=sqlx::query_scalar("INSERT INTO identity_account_rate(login_digest,window_sec,attempt_count) VALUES(?,?,1) ON CONFLICT(login_digest) DO UPDATE SET attempt_count=min(attempt_count+1,1000) RETURNING attempt_count").bind(digest(&login.to_ascii_lowercase())).bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
        if attempts > 8 {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        let a = sqlx::query_as::<_, LoginAccount>(Self::WEB_ACCOUNT_QUERY)
            .bind(login)
            .bind(&self.profile.issuer)
            .fetch_optional(&mut *t)
            .await
            .map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        let slot = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(unavailable)?;
        let expected = a
            .as_ref()
            .map(|a| a.password_phc.clone())
            .unwrap_or_else(|| (*self.dummy).clone());
        let verified = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            PasswordHash::new(&expected).ok().is_some_and(|h| {
                Argon2::default()
                    .verify_password(secret.as_bytes(), &h)
                    .is_ok()
            })
        })
        .await
        .map_err(unavailable)?;
        a.filter(|_| verified && login_name(login))
            .ok_or(E::AccessDenied)
    }
    async fn unchanged_web_account(
        &self,
        t: &mut Tx<'_>,
        a: &LoginAccount,
    ) -> IdentityResult<LoginAccount> {
        let current = sqlx::query_as::<_, LoginAccount>(Self::WEB_ACCOUNT_QUERY)
            .bind(&a.login_name)
            .bind(&self.profile.issuer)
            .fetch_optional(&mut **t)
            .await
            .map_err(unavailable)?
            .ok_or(E::AccessDenied)?;
        if current.principal_id != a.principal_id
            || current.password_phc != a.password_phc
            || current.credential_revision != a.credential_revision
            || current.is_admin != a.is_admin
        {
            return Err(E::AccessDenied);
        }
        Ok(current)
    }
    async fn web_key(t: &mut Tx<'_>) -> IdentityResult<Option<(String, Zeroizing<Vec<u8>>)>> {
        Ok(sqlx::query_as::<_, (String, Vec<u8>)>(
            "SELECT key_id,signing_key FROM web_jwt_signing WHERE singleton=1",
        )
        .fetch_optional(&mut **t)
        .await
        .map_err(unavailable)?
        .map(|(kid, key)| (kid, Zeroizing::new(key))))
    }
    async fn fresh_web_key(
        t: &mut Tx<'_>,
        now: i64,
    ) -> IdentityResult<(String, Zeroizing<Vec<u8>>)> {
        let mut key = Zeroizing::new(vec![0u8; 32]);
        getrandom::fill(&mut key).map_err(unavailable)?;
        let kid = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO web_jwt_signing(singleton,key_id,signing_key,created_sec) VALUES(1,?,?,?)",
        )
        .bind(&kid)
        .bind(key.as_slice())
        .bind(now)
        .execute(&mut **t)
        .await
        .map_err(unavailable)?;
        Ok((kid, key))
    }
    async fn web_event(
        t: &mut Tx<'_>,
        actor: Option<&str>,
        target: Option<&str>,
        sid: Option<&str>,
        event: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query("INSERT INTO web_jwt_events(id,actor_id,target_id,session_id,event_name,created_at_ms) VALUES(?,?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(actor).bind(target).bind(sid).bind(event).bind(now*1000).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    pub(super) async fn revoke_web_actor(
        t: &mut Tx<'_>,
        target: &str,
        actor: Option<&str>,
        reason: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query("UPDATE web_jwt_sessions SET revoked_sec=?,revoke_reason=? WHERE principal_id=? AND revoked_sec IS NULL").bind(now).bind(reason).bind(target).execute(&mut **t).await.map_err(unavailable)?;
        Self::web_event(t, actor, Some(target), None, reason, now).await
    }
    pub(super) async fn revoke_web_all(
        t: &mut Tx<'_>,
        actor: Option<&str>,
        reason: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query(
            "UPDATE web_jwt_sessions SET revoked_sec=?,revoke_reason=? WHERE revoked_sec IS NULL",
        )
        .bind(now)
        .bind(reason)
        .execute(&mut **t)
        .await
        .map_err(unavailable)?;
        sqlx::query("DELETE FROM web_jwt_signing")
            .execute(&mut **t)
            .await
            .map_err(unavailable)?;
        Self::web_event(t, actor, None, None, reason, now).await
    }
    async fn revoke_web_id(
        t: &mut Tx<'_>,
        sid: &str,
        target: &str,
        actor: &str,
        reason: &str,
        now: i64,
    ) -> IdentityResult<()> {
        let n=sqlx::query("UPDATE web_jwt_sessions SET revoked_sec=?,revoke_reason=? WHERE id=? AND principal_id=? AND revoked_sec IS NULL").bind(now).bind(reason).bind(sid).bind(target).execute(&mut **t).await.map_err(unavailable)?.rows_affected();
        if n == 1 {
            Self::web_event(t, Some(actor), Some(target), Some(sid), reason, now).await?;
        }
        Ok(())
    }
    pub async fn web_login(
        &self,
        login: &str,
        password: String,
        prior: Option<&str>,
    ) -> IdentityResult<WebLoginResult> {
        let a = self.password_proof(login, password).await?;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let a = self.unchanged_web_account(&mut t, &a).await?;
        if let Some(old) = prior {
            if let Ok(old) = self.web_validate_in(&mut t, old, now).await {
                Self::revoke_web_id(
                    &mut t,
                    &old.session_id,
                    &old.principal_id,
                    &old.principal_id,
                    "WEB_REPLACED",
                    now,
                )
                .await?;
            }
        }
        // Blacklist entries survive the entire possible JWT lifetime, even after key
        // rotation. Expired entries alone may be removed; audit rows are separate.
        sqlx::query("DELETE FROM web_jwt_sessions WHERE expires_sec<=?")
            .bind(now)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        let (all,own,active):(i64,i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(principal_id=?),0),coalesce(sum(principal_id=? AND revoked_sec IS NULL),0) FROM web_jwt_sessions").bind(&a.principal_id).bind(&a.principal_id).fetch_one(&mut *t).await.map_err(unavailable)?;
        if all >= 4096 || own >= 128 || active >= 24 {
            return Err(E::TemporarilyUnavailable);
        }
        let (kid, key) = match Self::web_key(&mut t).await? {
            Some(v) => v,
            None => Self::fresh_web_key(&mut t, now).await?,
        };
        let claims = Claims {
            iss: format!("{}/web-session", self.profile.origin),
            aud: format!("{}/ui", self.profile.origin),
            sub: a.principal_id.clone(),
            sid: Uuid::new_v4().to_string(),
            jti: random()?,
            csrf: random()?,
            iat: now,
            exp: now + LIFE,
        };
        let mut h = Header::new(Algorithm::HS256);
        h.typ = Some(KIND.into());
        h.kid = Some(kid.clone());
        let token =
            encode(&h, &claims, &EncodingKey::from_secret(key.as_slice())).map_err(unavailable)?;
        sqlx::query("INSERT INTO web_jwt_sessions(id,key_id,principal_id,jti_digest,csrf_digest,credential_revision,is_admin,created_sec,expires_sec) VALUES(?,?,?,?,?,?,?,?,?)").bind(&claims.sid).bind(&kid).bind(&claims.sub).bind(digest(&claims.jti)).bind(digest(&claims.csrf)).bind(a.credential_revision).bind(a.is_admin).bind(now).bind(claims.exp).execute(&mut *t).await.map_err(unavailable)?;
        Self::web_event(
            &mut t,
            Some(&a.principal_id),
            Some(&a.principal_id),
            Some(&claims.sid),
            "WEB_LOGIN",
            now,
        )
        .await?;
        let info = WebSessionInfo {
            session_id: claims.sid,
            principal_id: a.principal_id,
            display_name: a.display_name,
            login: a.login_name,
            admin: a.is_admin == 1,
            expires_at: claims.exp,
            csrf: claims.csrf,
        };
        t.commit().await.map_err(unavailable)?;
        Ok(WebLoginResult { token, info })
    }
    pub(super) async fn web_validate_in(
        &self,
        t: &mut Tx<'_>,
        raw: &str,
        now: i64,
    ) -> IdentityResult<WebSessionInfo> {
        if raw.len() > 4096 {
            return Err(E::AccessDenied);
        }
        let h = decode_header(raw).map_err(|_| E::AccessDenied)?;
        if h.alg != Algorithm::HS256 || h.typ.as_deref() != Some(KIND) {
            return Err(E::AccessDenied);
        }
        let (kid, key) = Self::web_key(t).await?.ok_or(E::AccessDenied)?;
        if h.kid.as_deref() != Some(&kid) {
            return Err(E::AccessDenied);
        }
        let mut v = Validation::new(Algorithm::HS256);
        v.leeway = 0;
        v.set_issuer(&[format!("{}/web-session", self.profile.origin)]);
        v.set_audience(&[format!("{}/ui", self.profile.origin)]);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let c = decode::<Claims>(raw, &DecodingKey::from_secret(key.as_slice()), &v)
            .map_err(|_| E::AccessDenied)?
            .claims;
        if c.iat > now
            || c.exp <= now
            || c.iat.checked_add(LIFE) != Some(c.exp)
            || !principal_id(&c.sub)
            || !principal_id(&c.sid)
            || !opaque(&c.jti, "")
            || !opaque(&c.csrf, "")
        {
            return Err(E::AccessDenied);
        }
        let row=sqlx::query(&format!("SELECT p.display_name,a.login_name,a.is_admin{LIVE} AND (p.issuer=? OR (a.is_admin=0 AND EXISTS(SELECT 1 FROM identity_admin_events e WHERE e.principal_id=p.id AND e.event_name='OWNER_BIND') AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=p.id AND m.role='OWNER' AND m.revoked_at_ms IS NULL))) AND s.id=? AND s.principal_id=? AND s.jti_digest=? AND s.csrf_digest=? AND s.created_sec=? AND s.expires_sec=? AND s.expires_sec>?")).bind(&self.profile.issuer).bind(&c.sid).bind(&c.sub).bind(digest(&c.jti)).bind(digest(&c.csrf)).bind(c.iat).bind(c.exp).bind(now).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        Ok(WebSessionInfo {
            session_id: c.sid,
            principal_id: c.sub,
            display_name: row.get("display_name"),
            login: row.get("login_name"),
            admin: row.get::<i64, _>("is_admin") == 1,
            expires_at: c.exp,
            csrf: c.csrf,
        })
    }
    pub async fn web_validate(&self, raw: &str) -> IdentityResult<WebSessionInfo> {
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let info = self.web_validate_in(&mut t, raw, now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(info)
    }
    pub(super) async fn require_web_session(
        t: &mut Tx<'_>,
        sid: &str,
        principal: &str,
        now: i64,
    ) -> IdentityResult<()> {
        let valid:bool=sqlx::query_scalar(&format!("SELECT EXISTS(SELECT 1{LIVE} AND s.id=? AND s.principal_id=? AND s.created_sec<=? AND s.expires_sec>?)")).bind(sid).bind(principal).bind(now).bind(now).fetch_one(&mut **t).await.map_err(unavailable)?;
        if valid {
            Ok(())
        } else {
            Err(E::AccessDenied)
        }
    }
    pub async fn web_revoke(&self, raw: &str, sid: &str) -> IdentityResult<bool> {
        if !principal_id(sid) {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let active = self.web_validate_in(&mut t, raw, now).await?;
        let target: String =
            sqlx::query_scalar("SELECT principal_id FROM web_jwt_sessions WHERE id=?")
                .bind(sid)
                .fetch_optional(&mut *t)
                .await
                .map_err(unavailable)?
                .ok_or(E::AccessDenied)?;
        if target != active.principal_id && !active.admin {
            return Err(E::AccessDenied);
        }
        Self::revoke_web_id(
            &mut t,
            sid,
            &target,
            &active.principal_id,
            if active.session_id == sid {
                "WEB_LOGOUT"
            } else {
                "WEB_REVOKED"
            },
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)?;
        Ok(active.session_id == sid)
    }
    pub async fn web_rotate(&self, raw: &str, password: String) -> IdentityResult<()> {
        let active = self.web_validate(raw).await?;
        if !active.admin {
            return Err(E::AccessDenied);
        }
        let a = self.password_proof(&active.login, password).await?;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let active = self.web_validate_in(&mut t, raw, now).await?;
        let a = self.unchanged_web_account(&mut t, &a).await?;
        if !active.admin || a.principal_id != active.principal_id || a.is_admin != 1 {
            return Err(E::AccessDenied);
        }
        Self::revoke_web_all(
            &mut t,
            Some(&a.principal_id),
            "WEB_SIGNING_KEY_ROTATED",
            now,
        )
        .await?;
        Self::fresh_web_key(&mut t, now).await?;
        t.commit().await.map_err(unavailable)
    }
    pub async fn web_sessions(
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
        let actual: bool =
            sqlx::query_scalar("SELECT is_admin=1 FROM identity_accounts WHERE principal_id=?")
                .bind(principal)
                .fetch_one(&mut *t)
                .await
                .map_err(unavailable)?;
        let global = actual && admin;
        let rel=" FROM web_jwt_sessions s JOIN principals p ON p.id=s.principal_id WHERE (?1 OR s.principal_id=?2) AND s.expires_sec>?3 AND (?4 IS NULL OR instr(lower(p.display_name),lower(?4))>0 OR instr(s.id,?4)>0) AND (?5 IS NULL OR s.principal_id=?5)";
        let rows:Vec<String>=sqlx::query_scalar(&format!("SELECT json_object('id',s.id,'label',p.display_name,'principal',s.principal_id,'created',s.created_sec,'expires',s.expires_sec,'revoked',s.revoked_sec,'reason',s.revoke_reason,'current',s.id=?6,'enabled',s.revoked_sec IS NULL){rel} ORDER BY s.created_sec DESC,s.id LIMIT ?7 OFFSET ?8")).bind(global).bind(principal).bind(now).bind(&q.keyword).bind(&q.agent).bind(sid).bind(i64::from(q.limit)).bind(i64::from(q.limit)*i64::from(q.page)).fetch_all(&mut *t).await.map_err(unavailable)?;
        let total: i64 = sqlx::query_scalar(&format!("SELECT count(*){rel}"))
            .bind(global)
            .bind(principal)
            .bind(now)
            .bind(&q.keyword)
            .bind(&q.agent)
            .fetch_one(&mut *t)
            .await
            .map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        Ok(ObservationPage {
            rows: rows
                .into_iter()
                .map(|s| serde_json::from_str(&s).map_err(unavailable))
                .collect::<IdentityResult<_>>()?,
            meta: json!({"total":total,"admin":global}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use co_partner_contracts::web_admin::WebEnrollment;
    #[tokio::test]
    async fn signed_web_sessions_have_absolute_life_revocation_and_atomic_identity_binding() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let path = dir.path().join("synthetic.db");
        let repo = SqliteRepository::open(&path).await.unwrap();
        let origin = "https://web-fixture.example.invalid";
        let auth = LocalIdentityStore::connect(repo.clone(), origin, true)
            .await
            .unwrap();
        let setup = auth.issue_web_setup().await.unwrap();
        let pw = "a synthetic long fixture password";
        let enrolled = auth
            .web_enroll(
                WebEnrollment {
                    code: setup,
                    csrf: "transport-check".into(),
                    login: "fixture".into(),
                    display: "Synthetic fixture".into(),
                    password: pw.into(),
                },
                true,
            )
            .await
            .unwrap();
        let a = auth.web_login("fixture", pw.into(), None).await.unwrap();
        let b = auth.web_login("fixture", pw.into(), None).await.unwrap();
        assert_ne!(a.info.session_id, b.info.session_id);
        assert!(auth.web_validate(&a.token).await.unwrap().admin);
        assert!(auth.verify_key(&a.token).await.is_err());
        assert!(auth.web_validate("cpac_fixture").await.is_err());
        let (kid, key): (String, Vec<u8>) =
            sqlx::query_as("SELECT key_id,signing_key FROM web_jwt_signing")
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_aud = false;
        let mut c = decode::<Claims>(&a.token, &DecodingKey::from_secret(&key), &validation)
            .unwrap()
            .claims;
        assert_eq!(c.exp - c.iat, LIFE);
        let mut header = Header::new(Algorithm::HS256);
        header.typ = Some(KIND.into());
        header.kid = Some(kid.clone());
        let old_aud = c.aud.clone();
        c.aud = "https://wrong.invalid/ui".into();
        let bad = encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap();
        assert!(auth.web_validate(&bad).await.is_err());
        c.aud = old_aud;
        c.iat += 86400;
        c.exp += 86400;
        assert!(auth
            .web_validate(&encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap())
            .await
            .is_err());
        c.iat = time().unwrap() - LIFE - 1;
        c.exp = c.iat + LIFE;
        assert!(auth
            .web_validate(&encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap())
            .await
            .is_err());
        let row: (String, String) =
            sqlx::query_as("SELECT jti_digest,csrf_digest FROM web_jwt_sessions WHERE id=?")
                .bind(&a.info.session_id)
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        assert_eq!((row.0, row.1), (digest(&c.jti), digest(&c.csrf)));
        assert!(!auth.web_revoke(&a.token, &b.info.session_id).await.unwrap());
        assert!(auth.web_validate(&b.token).await.is_err());
        let revoked: Option<i64> =
            sqlx::query_scalar("SELECT revoked_sec FROM web_jwt_sessions WHERE id=?")
                .bind(&b.info.session_id)
                .fetch_one(&repo.pool)
                .await
                .unwrap();
        assert!(revoked.is_some());
        let reopened = LocalIdentityStore::connect(repo.clone(), origin, false)
            .await
            .unwrap();
        assert!(reopened.web_validate(&a.token).await.is_ok());
        assert!(reopened.web_validate(&b.token).await.is_err());
        assert!(reopened
            .web_rotate(&a.token, "wrong fixture password".into())
            .await
            .is_err());
        assert!(reopened.web_validate(&a.token).await.is_ok());
        reopened.web_rotate(&a.token, pw.into()).await.unwrap();
        assert!(reopened.web_validate(&a.token).await.is_err());
        let new_key: String = sqlx::query_scalar("SELECT key_id FROM web_jwt_signing")
            .fetch_one(&repo.pool)
            .await
            .unwrap();
        assert_ne!(kid, new_key);
        let c = reopened
            .web_login("fixture", pw.into(), None)
            .await
            .unwrap();
        assert_eq!(c.info.principal_id, enrolled.principal_id);
        reopened
            .change_authenticated(
                &enrolled.principal_id,
                &c.info.session_id,
                pw.into(),
                "a different fixture password".into(),
            )
            .await
            .unwrap();
        assert!(reopened.web_validate(&c.token).await.is_err());
        assert!(reopened
            .change_authenticated(
                &enrolled.principal_id,
                &c.info.session_id,
                "a different fixture password".into(),
                "another fixture password".into()
            )
            .await
            .is_err());
        assert!(reopened
            .web_login("fixture", pw.into(), None)
            .await
            .is_err());
        let d = reopened
            .web_login("fixture", "a different fixture password".into(), None)
            .await
            .unwrap();
        reopened.restore_lock().await.unwrap();
        assert!(reopened.web_validate(&d.token).await.is_err());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM web_jwt_signing")
                .fetch_one(&repo.pool)
                .await
                .unwrap(),
            0
        );
    }
}
