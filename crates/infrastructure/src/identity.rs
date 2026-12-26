//! Local account and Web JWT identity manager; MCP credentials are a distinct type.
//! cryptographic operations use RustCrypto Argon2id, SHA-256, and OS CSPRNG.
use crate::SqliteRepository;
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use co_partner_contracts::{identity::*, v1::SiteProfile};
use sha2::{Digest, Sha256};
use sqlx::{Row, Sqlite, Transaction};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;
type E = IdentityError;
type Tx<'a> = Transaction<'a, Sqlite>;
fn unavailable<T>(_: T) -> E {
    E::TemporarilyUnavailable
}
fn time() -> IdentityResult<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|x| i64::try_from(x.as_secs()).ok())
        .ok_or(E::TemporarilyUnavailable)
}
fn random() -> IdentityResult<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(unavailable)?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}
fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn fixed_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}
fn valid_text(s: &str, n: usize) -> bool {
    !s.is_empty() && s.len() <= n && !s.chars().any(char::is_control)
}
fn id_text(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}
fn login_name(s: &str) -> bool {
    id_text(s) && s == s.to_ascii_lowercase()
}
fn principal_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|x| x.to_string() == s)
}
fn opaque(x: &str, prefix: &str) -> bool {
    x.strip_prefix(prefix).is_some_and(|s| {
        s.len() == 43
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    })
}
fn hash_password(secret: &str) -> IdentityResult<String> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(unavailable)?;
    let salt = SaltString::encode_b64(&salt).map_err(unavailable)?;
    Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .map(|v| v.to_string())
        .map_err(unavailable)
}
#[derive(Clone)]
pub struct LocalIdentityStore {
    repository: SqliteRepository,
    profile: SiteProfile,
    dummy: Arc<String>,
    password_workers: Arc<crate::password_workers::PasswordWorkers>,
}
struct AccountState {
    preview: NativeAccountPreview,
    phc: String,
    recovery: Option<String>,
    checkpoint: Option<String>,
}
impl LocalIdentityStore {
    pub fn profile(&self) -> &SiteProfile {
        &self.profile
    }
    pub fn profile_for(origin: &str) -> IdentityResult<SiteProfile> {
        let u = Url::parse(origin).map_err(|_| E::InvalidRequest)?;
        if u.scheme() != "https"
            || u.origin().ascii_serialization() != origin
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err(E::InvalidRequest);
        }
        Ok(SiteProfile {
            issuer: origin.into(),
            resource: format!("{origin}/mcp"),
            origin: origin.into(),
        })
    }
    pub async fn connect(
        repository: SqliteRepository,
        origin: &str,
        bootstrap: bool,
    ) -> IdentityResult<Self> {
        let profile = Self::profile_for(origin)?;
        let existing: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM identity_configuration WHERE singleton=1")
                .fetch_optional(&repository.pool)
                .await
                .map_err(unavailable)?;
        if existing.as_deref() != Some(origin) && !(bootstrap && existing.is_none()) {
            return Err(E::InvalidRequest);
        }
        let password_workers =
            Arc::new(crate::password_workers::PasswordWorkers::new().map_err(unavailable)?);
        let dummy = password_workers
            .run(|| hash_password(&random()?))
            .await
            .map_err(unavailable)??;
        Ok(Self {
            repository,
            profile,
            dummy: Arc::new(dummy),
            password_workers,
        })
    }
    async fn revoke_invites(t: &mut Tx<'_>, id: Option<&str>, now: i64) -> IdentityResult<()> {
        sqlx::query("UPDATE mcp_invitations SET revoked_sec=? WHERE (? IS NULL OR grantor_id=?) AND revoked_sec IS NULL AND consumed_sec IS NULL").bind(now).bind(id).bind(id).execute(&mut **t).await.map_err(unavailable)?;
        sqlx::query("UPDATE identity_web_invites SET revoked_sec=? WHERE (? IS NULL OR invited_by=?) AND revoked_sec IS NULL AND consumed_sec IS NULL")
            .bind(now).bind(id).bind(id).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    async fn write(&self) -> IdentityResult<Tx<'_>> {
        self.repository
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)
    }
    async fn check_issuer(&self, t: &mut Tx<'_>) -> IdentityResult<()> {
        let i: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM identity_configuration WHERE singleton=1")
                .fetch_optional(&mut **t)
                .await
                .map_err(unavailable)?;
        if i.as_deref() == Some(&self.profile.issuer) {
            Ok(())
        } else {
            Err(E::TemporarilyUnavailable)
        }
    }
    async fn event(
        t: &mut Tx<'_>,
        id: Option<&str>,
        client: Option<&str>,
        event: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query("INSERT INTO identity_admin_events(id,principal_id,client_id,event_name,created_at_ms) VALUES(?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(id).bind(client).bind(event).bind(now*1000).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    async fn credential_event(
        t: &mut Tx<'_>,
        id: &str,
        event: &str,
        checkpoint: &str,
        now: i64,
    ) -> IdentityResult<()> {
        sqlx::query("INSERT INTO identity_admin_events(id,principal_id,event_name,created_at_ms,credential_checkpoint) VALUES(?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(id).bind(event).bind(now*1000).bind(checkpoint).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    pub async fn initialize(&self) -> IdentityResult<()> {
        let now = time()?;
        let mut t = self.write().await?;
        sqlx::query("INSERT INTO identity_configuration(singleton,issuer) VALUES(1,?)")
            .bind(&self.profile.issuer)
            .execute(&mut *t)
            .await
            .map_err(|_| E::InvalidRequest)?;
        Self::event(&mut t, None, None, "INITIALIZE", now).await?;
        t.commit().await.map_err(unavailable)
    }
    async fn owner_in(t: &mut Tx<'_>, id: &str) -> IdentityResult<OwnerBinding> {
        let p=sqlx::query("SELECT id,display_name,issuer,subject FROM principals WHERE id=? AND kind='HUMAN' AND enabled=1 AND NOT EXISTS(SELECT 1 FROM identity_accounts WHERE principal_id=principals.id)").bind(id).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        let projects:Vec<String>=sqlx::query_scalar("SELECT p.id || ' ' || p.name FROM project_members m JOIN projects p ON p.id=m.project_id WHERE m.principal_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL ORDER BY p.id").bind(id).fetch_all(&mut **t).await.map_err(unavailable)?;
        if projects.is_empty() {
            return Err(E::AccessDenied);
        }
        Ok(OwnerBinding {
            principal_id: p.get("id"),
            display_name: p.get("display_name"),
            issuer: p.get("issuer"),
            subject: p.get("subject"),
            projects,
        })
    }
    pub async fn owner_preview(&self, id: &str) -> IdentityResult<OwnerBinding> {
        if !principal_id(id) {
            return Err(E::InvalidRequest);
        }
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let p = Self::owner_in(&mut t, id).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(p)
    }
    pub async fn enroll(
        &self,
        input: LocalNativeAccount,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        if !login_name(&input.login)
            || !valid_text(&input.display, 200)
            || !(14..=256).contains(&input.password.len())
            || input.bind_owner.is_some() && input.admin
        {
            return Err(E::InvalidRequest);
        }
        let secret = Zeroizing::new(input.password);
        let phc = self
            .password_workers
            .run(move || hash_password(&secret))
            .await
            .map_err(unavailable)??;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let (id, event) = if let Some(expected) = input.bind_owner {
            let p = Self::owner_in(&mut t, &expected.principal_id).await?;
            if p != expected {
                return Err(E::AccessDenied);
            };
            (p.principal_id, "OWNER_BIND")
        } else {
            if input.admin {
                let count: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM identity_accounts WHERE is_admin=1")
                        .fetch_one(&mut *t)
                        .await
                        .map_err(unavailable)?;
                if count != 0 {
                    return Err(E::AccessDenied);
                }
            }
            let id = Uuid::new_v4().to_string();
            sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES(?,?,?,'HUMAN',?,1,?)").bind(&id).bind(&self.profile.issuer).bind(&id).bind(&input.display).bind(now*1000).execute(&mut *t).await.map_err(unavailable)?;
            (
                id,
                if input.admin {
                    "ENROLL_ADMIN"
                } else {
                    "ENROLL_HUMAN"
                },
            )
        };
        let recovery = random()?;
        let checkpoint = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO identity_accounts(principal_id,login_name,password_phc,is_admin,created_at_ms,recovery_digest,credential_checkpoint) VALUES(?,?,?,?,?,?,?)").bind(&id).bind(&input.login).bind(phc).bind(input.admin).bind(now*1000).bind(digest(&recovery)).bind(&checkpoint).execute(&mut *t).await.map_err(|_|E::InvalidRequest)?;
        Self::credential_event(&mut t, &id, event, &checkpoint, now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(NativeEnrollmentReceipt {
            principal_id: id,
            recovery_code: Some(recovery),
            credential_checkpoint: checkpoint,
        })
    }
    async fn account_state(t: &mut Tx<'_>, login: &str) -> IdentityResult<AccountState> {
        let state=sqlx::query("SELECT a.login_name,a.principal_id,a.password_phc,a.recovery_digest,a.is_admin,a.enabled,a.credential_revision,a.credential_checkpoint,a.restore_locked,p.display_name,p.issuer,p.subject FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.login_name=? AND p.kind='HUMAN' AND p.enabled=1").bind(login).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        let id: String = state.get("principal_id");
        let projects:Vec<String>=sqlx::query_scalar("SELECT p.id || ' ' || p.name FROM project_members m JOIN projects p ON p.id=m.project_id WHERE m.principal_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL ORDER BY p.id").bind(&id).fetch_all(&mut **t).await.map_err(unavailable)?;
        let recovery: Option<String> = state.get("recovery_digest");
        let preview = NativeAccountPreview {
            login: state.get("login_name"),
            principal_id: id,
            display_name: state.get("display_name"),
            issuer: state.get("issuer"),
            subject: state.get("subject"),
            projects,
            is_admin: state.get::<i64, _>("is_admin") == 1,
            enabled: state.get::<i64, _>("enabled") == 1,
            recovery_configured: recovery.is_some(),
            credential_revision: state.get("credential_revision"),
            restore_locked: state.get::<i64, _>("restore_locked") == 1,
        };
        Ok(AccountState {
            preview,
            phc: state.get("password_phc"),
            recovery,
            checkpoint: state.get("credential_checkpoint"),
        })
    }
    fn eligible_change(state: &AccountState, recovering: bool) -> bool {
        if recovering {
            state.preview.recovery_configured
                && (state.preview.is_admin || !state.preview.projects.is_empty())
        } else {
            state.preview.enabled
        }
    }
    pub async fn account_preview(
        &self,
        login: &str,
        recovering: bool,
    ) -> IdentityResult<NativeAccountPreview> {
        if !login_name(login) {
            return Err(E::InvalidRequest);
        }
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let state = Self::account_state(&mut t, login).await?;
        if !Self::eligible_change(&state, recovering) {
            return Err(E::AccessDenied);
        }
        t.commit().await.map_err(unavailable)?;
        Ok(state.preview)
    }
    pub async fn account_checkpoint(
        &self,
        login: &str,
    ) -> IdentityResult<NativeCredentialCheckpoint> {
        if !login_name(login) {
            return Err(E::InvalidRequest);
        }
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let state = Self::account_state(&mut t, login).await?;
        // Never expose the old checkpoint from a restore-locked account: it must be
        // proven from a separately retained, independently current audit/backup witness.
        if state.preview.restore_locked || !state.preview.enabled {
            return Err(E::AccessDenied);
        }
        let checkpoint = state.checkpoint.ok_or(E::AccessDenied)?;
        t.commit().await.map_err(unavailable)?;
        Ok(NativeCredentialCheckpoint {
            principal_id: state.preview.principal_id,
            credential_revision: state.preview.credential_revision,
            checkpoint,
        })
    }
    pub async fn rotate_local(
        &self,
        input: LocalPasswordChange,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        self.change_password(input, true, None).await
    }
    async fn change_password(
        &self,
        input: LocalPasswordChange,
        rotate_recovery: bool,
        web_session: Option<&str>,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        let proof = Zeroizing::new(input.proof);
        let new_secret = Zeroizing::new(input.new_password);
        if !login_name(&input.expected.login)
            || !(14..=256).contains(&new_secret.len())
            || proof.len() > 256
            || proof.is_empty()
            || (!input.recovering && proof.as_str() == new_secret.as_str())
        {
            return Err(E::InvalidRequest);
        }
        if input.recovering && !rotate_recovery {
            return Err(E::AccessDenied);
        }
        let mut read = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut read).await?;
        let old = Self::account_state(&mut read, &input.expected.login).await?;
        if old.preview != input.expected || !Self::eligible_change(&old, input.recovering) {
            return Err(E::AccessDenied);
        }
        if old.preview.restore_locked {
            if !input.recovering
                || !old.checkpoint.as_deref().is_some_and(|c| {
                    input
                        .restore_checkpoint
                        .as_deref()
                        .is_some_and(|v| fixed_eq(c, v))
                })
            {
                return Err(E::AccessDenied);
            }
        } else if input.restore_checkpoint.is_some() {
            return Err(E::InvalidRequest);
        }
        read.commit().await.map_err(unavailable)?;
        let old_phc = old.phc.clone();
        let old_recovery = old.recovery.clone();
        let recovering = input.recovering;
        let phc = self
            .password_workers
            .run(move || {
                let verified = if recovering {
                    opaque(&proof, "")
                        && old_recovery
                            .as_deref()
                            .is_some_and(|x| fixed_eq(x, &digest(&proof)))
                } else {
                    PasswordHash::new(&old_phc).ok().is_some_and(|h| {
                        Argon2::default()
                            .verify_password(proof.as_bytes(), &h)
                            .is_ok()
                    })
                };
                if !verified {
                    return Err(E::AccessDenied);
                }
                hash_password(&new_secret)
            })
            .await
            .map_err(unavailable)??;
        let recovery = if rotate_recovery {
            Some(random()?)
        } else {
            None
        };
        let digest_new = recovery.as_deref().map(digest).or(old.recovery.clone());
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let current = Self::account_state(&mut t, &input.expected.login).await?;
        if current.preview != input.expected
            || current.phc != old.phc
            || current.recovery != old.recovery
            || current.checkpoint != old.checkpoint
            || !Self::eligible_change(&current, input.recovering)
        {
            return Err(E::AccessDenied);
        }
        let id = &current.preview.principal_id;
        if let Some(sid) = web_session {
            Self::require_web_session(&mut t, sid, id, now).await?;
        }
        Self::revoke_web_actor(&mut t, id, Some(id), "WEB_CREDENTIAL_CHANGED", now).await?;
        let checkpoint = Uuid::new_v4().to_string();
        // Only the local native account row changes. Existing principals and roles never change.
        sqlx::query("UPDATE identity_accounts SET password_phc=?,recovery_digest=?,enabled=1,restore_locked=0,credential_revision=credential_revision+1,credential_checkpoint=? WHERE principal_id=?").bind(phc).bind(digest_new).bind(&checkpoint).bind(id).execute(&mut *t).await.map_err(unavailable)?;
        Self::revoke_invites(&mut t, Some(id), now).await?;
        Self::credential_event(
            &mut t,
            id,
            if input.recovering {
                "ACCOUNT_RECOVERY"
            } else if rotate_recovery {
                "PASSWORD_AND_RECOVERY_ROTATE"
            } else {
                "PASSWORD_CHANGE"
            },
            &checkpoint,
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)?;
        Ok(NativeEnrollmentReceipt {
            principal_id: id.clone(),
            recovery_code: recovery,
            credential_checkpoint: checkpoint,
        })
    }
    /// Authenticated browser self-change, if used: no recovery credential disclosed or reset.
    pub async fn change_authenticated(
        &self,
        principal: &str,
        web_session: &str,
        current_password: String,
        new_password: String,
    ) -> IdentityResult<()> {
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let login:String=sqlx::query_scalar("SELECT a.login_name FROM identity_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND p.enabled=1 AND p.kind='HUMAN'").bind(principal).fetch_optional(&mut *t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        let now = time()?;
        Self::require_web_session(&mut t, web_session, principal, now).await?;
        sqlx::query("DELETE FROM identity_account_rate WHERE window_sec<=?")
            .bind(now - 60)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        let attempts:i64=sqlx::query_scalar("INSERT INTO identity_account_rate(login_digest,window_sec,attempt_count) VALUES(?,?,1) ON CONFLICT(login_digest) DO UPDATE SET attempt_count=min(attempt_count+1,1000) RETURNING attempt_count").bind(digest(&format!("password-change:{login}"))).bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
        if attempts > 5 {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        let preview = Self::account_state(&mut t, &login).await?.preview;
        t.commit().await.map_err(unavailable)?;
        if preview.principal_id != principal {
            return Err(E::AccessDenied);
        }
        let _receipt = self
            .change_password(
                LocalPasswordChange {
                    expected: preview,
                    proof: current_password,
                    new_password,
                    recovering: false,
                    restore_checkpoint: None,
                },
                false,
                Some(web_session),
            )
            .await?;
        Ok(())
    }
    /// Irreversible native-only disable. Old issuer/subject and project role entries stay intact.
    pub async fn disable_login(&self, login: &str) -> IdentityResult<()> {
        if !login_name(login) {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let id: String = sqlx::query_scalar(
            "SELECT principal_id FROM identity_accounts WHERE login_name=? AND enabled=1",
        )
        .bind(login)
        .fetch_optional(&mut *t)
        .await
        .map_err(unavailable)?
        .ok_or(E::AccessDenied)?;
        // A native-only account is not a usable owner simply because its
        // historical principal remains enabled. Protect the last actual login.
        let allowed:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM identity_accounts a WHERE a.principal_id=? AND a.is_admin=1 AND a.enabled=1 AND a.restore_locked=0 AND NOT EXISTS(SELECT 1 FROM identity_accounts n JOIN principals p ON p.id=n.principal_id WHERE n.is_admin=1 AND n.enabled=1 AND n.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN' AND n.principal_id<>?)) AND NOT EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND NOT EXISTS(SELECT 1 FROM project_members n JOIN principals p ON p.id=n.principal_id JOIN identity_accounts a ON a.principal_id=p.id AND a.enabled=1 AND a.restore_locked=0 WHERE n.project_id=m.project_id AND n.role='OWNER' AND n.revoked_at_ms IS NULL AND p.kind='HUMAN' AND p.enabled=1 AND p.id<>?))").bind(&id).bind(&id).bind(&id).bind(&id).fetch_one(&mut *t).await.map_err(unavailable)?;
        if !allowed {
            return Err(E::AccessDenied);
        }
        sqlx::query("UPDATE identity_accounts SET enabled=0 WHERE principal_id=?")
            .bind(&id)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        Self::revoke_invites(&mut t, Some(&id), now).await?;
        Self::revoke_web_actor(&mut t, &id, Some(&id), "WEB_LOGIN_DISABLED", now).await?;
        Self::event(&mut t, Some(&id), None, "DISABLE_LOGIN", now).await?;
        t.commit().await.map_err(unavailable)
    }
    pub async fn restore_lock(&self) -> IdentityResult<()> {
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;

        sqlx::query("UPDATE mcp_clients SET revoked_sec=?,receipt_digest=NULL,receipt_expires_sec=NULL WHERE revoked_sec IS NULL").bind(now).execute(&mut *t).await.map_err(unavailable)?;
        sqlx::query("UPDATE mcp_invitations SET revoked_sec=? WHERE revoked_sec IS NULL")
            .bind(now)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        sqlx::query("UPDATE identity_accounts SET enabled=0,restore_locked=1")
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        Self::revoke_invites(&mut t, None, now).await?;
        // A restored pre-enrollment image must not resurrect a previously
        // distributed initialization authorization either.
        sqlx::query("UPDATE identity_web_setup SET ticket_digest=NULL,expires_sec=0 WHERE singleton=1 AND consumed_sec IS NULL")
            .execute(&mut *t).await.map_err(unavailable)?;
        Self::revoke_web_all(&mut t, None, "WEB_RESTORE_INVALIDATE_ALL", now).await?;
        Self::event(&mut t, None, None, "RESTORE_INVALIDATE_ALL", now).await?;
        t.commit().await.map_err(unavailable)
    }
}
#[path = "native_admin.rs"]
mod native_admin;

#[path = "web_jwt.rs"]
mod web_jwt;

#[path = "access_key.rs"]
mod access_key;

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[tokio::test]
    async fn migrated_account_recovery_is_personal_atomic_and_one_time() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let db = SqliteRepository::open(&dir.path().join("recovery.db"))
            .await
            .unwrap();
        let srv = LocalIdentityStore::connect(db.clone(), "https://recovery-unit.example", true)
            .await
            .unwrap();
        srv.initialize().await.unwrap();
        let password = "unit-initial-valid-password";
        let receipt = srv
            .enroll(LocalNativeAccount {
                login: "theadmin".into(),
                display: "Fixture admin".into(),
                password: password.into(),
                bind_owner: None,
                admin: true,
            })
            .await
            .unwrap();
        let id = receipt.principal_id;
        // Isolated fixture models a pre-0013 account with no recovery material, not production.
        sqlx::query("UPDATE identity_accounts SET recovery_digest=NULL,credential_checkpoint=NULL WHERE principal_id=?").bind(&id).execute(&db.pool).await.unwrap();
        assert!(srv.account_preview("theadmin", true).await.is_err());
        let preview = srv.account_preview("theadmin", false).await.unwrap();
        assert!(!preview.recovery_configured);
        let changed = srv
            .rotate_local(LocalPasswordChange {
                expected: preview,
                proof: password.into(),
                new_password: "unit-normal-change-password".into(),
                recovering: false,
                restore_checkpoint: None,
            })
            .await
            .unwrap();
        let code = changed.recovery_code.unwrap();
        let expected = srv.account_preview("theadmin", true).await.unwrap();
        let change = |p: &str| LocalPasswordChange {
            expected: expected.clone(),
            proof: code.clone(),
            new_password: p.into(),
            recovering: true,
            restore_checkpoint: None,
        };
        let (a, b) = tokio::join!(
            srv.rotate_local(change("unit-a-recovered-password")),
            srv.rotate_local(change("unit-b-recovered-password"))
        );
        assert_ne!(a.is_ok(), b.is_ok());
        let winner = a.or(b).unwrap();
        assert_eq!(winner.principal_id, id);
        assert_ne!(winner.recovery_code.unwrap(), code);
        let latest = srv.account_preview("theadmin", true).await.unwrap();
        assert!(srv
            .rotate_local(LocalPasswordChange {
                expected: latest,
                proof: code,
                new_password: "unit-must-not-replay".into(),
                recovering: true,
                restore_checkpoint: None
            })
            .await
            .is_err());
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM identity_accounts WHERE principal_id=? AND is_admin=1",
        )
        .bind(&id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        db.close().await;
    }
}
