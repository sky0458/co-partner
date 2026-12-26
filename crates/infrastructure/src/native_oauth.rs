//! Native first-party OAuth authorization manager. Atomic SQLite grant transitions;
//! cryptographic operations use RustCrypto Argon2id, SHA-256, and OS CSPRNG.
use crate::SqliteRepository;
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use co_partner_contracts::{native_oauth::*, v1::FederatedProfile};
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

const ACCESS: i64 = 300;
const REFRESH_IDLE: i64 = 30 * 86400;
const GRANT_LIFE: i64 = 180 * 86400;
const CODE_LIFE: i64 = 60;
const WB: &str = "co-partner-workbench";
const MCP: &str = "co-partner:mcp";
const ADMIN: &str = "co-partner:admin";
type E = OAuthError;
type Tx<'a> = Transaction<'a, Sqlite>;
fn unavailable<T>(_: T) -> E {
    E::TemporarilyUnavailable
}
fn time() -> OAuthResult<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|x| i64::try_from(x.as_secs()).ok())
        .ok_or(E::TemporarilyUnavailable)
}
fn random() -> OAuthResult<String> {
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
fn verifier(x: &str) -> bool {
    (43..=128).contains(&x.len())
        && x.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~'))
}
fn parsed_redirect(s: &str) -> OAuthResult<Url> {
    let u = Url::parse(s).map_err(|_| E::InvalidRequest)?;
    if !valid_text(s, 1500)
        || u.as_str() != s
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || u.query_pairs().any(|(k, _)| {
            matches!(
                &*k,
                "code" | "state" | "error" | "iss" | "error_description"
            )
        })
        || !(u.scheme() == "https" && u.host_str().is_some()
            || u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "[::1]"))
                && u.port().is_some())
    {
        return Err(E::InvalidRequest);
    }
    Ok(u)
}
fn match_redirect(registered: &str, input: &str) -> bool {
    if registered == input {
        return parsed_redirect(input).is_ok();
    }
    if let (Ok(mut reg), Ok(incoming)) = (parsed_redirect(registered), parsed_redirect(input)) {
        if reg.scheme() == "http"
            && incoming.scheme() == "http"
            && reg.host_str() == incoming.host_str()
            && incoming.port().is_some()
        {
            return reg.set_port(incoming.port()).is_ok() && reg.as_str() == incoming.as_str();
        }
    }
    false
}
fn normalize_scope(value: &str) -> OAuthResult<String> {
    let mut v = value.split_ascii_whitespace().collect::<Vec<_>>();
    v.sort_unstable();
    v.dedup();
    match v.as_slice() {
        [MCP] => Ok(MCP.into()),
        [ADMIN, MCP] => Ok(format!("{ADMIN} {MCP}")),
        _ => Err(E::InvalidScope),
    }
}
fn hash_password(secret: &str) -> OAuthResult<String> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(unavailable)?;
    let salt = SaltString::encode_b64(&salt).map_err(unavailable)?;
    Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .map(|v| v.to_string())
        .map_err(unavailable)
}
#[derive(Clone)]
pub struct NativeOAuth {
    repository: SqliteRepository,
    profile: FederatedProfile,
    dummy: Arc<String>,
    password_slots: Arc<tokio::sync::Semaphore>,
    native_only: bool,
}
#[derive(sqlx::FromRow)]
struct ClientRow {
    client_id: String,
    redirect_uri: Option<String>,
    grantor_id: Option<String>,
    actor_id: Option<String>,
    secret_digest: Option<String>,
    client_type: String,
    enabled: bool,
}
#[derive(sqlx::FromRow)]
struct Pending {
    client_id: String,
    redirect_uri: String,
    resource: String,
    oauth_scope: String,
    oauth_state: String,
    pkce_challenge: String,
}
struct GrantIntent<'a> {
    grantor: Option<&'a str>,
    scope: &'a str,
    pending: Option<&'a Pending>,
    now: i64,
}
#[derive(sqlx::FromRow)]
struct Account {
    principal_id: String,
    password_phc: String,
    is_admin: i64,
}
struct AccountState {
    preview: NativeAccountPreview,
    phc: String,
    recovery: Option<String>,
    checkpoint: Option<String>,
}
#[derive(sqlx::FromRow)]
struct Grant {
    grant_id: String,
    client_id: String,
    actor_id: String,
    grantor_id: Option<String>,
    resource: String,
    oauth_scope: String,
    redirect_uri: Option<String>,
    pkce_challenge: Option<String>,
    expires_sec: i64,
    revoked_sec: Option<i64>,
}
#[derive(sqlx::FromRow)]
struct Token {
    grant_id: String,
    token_kind: String,
    created_sec: i64,
    expires_sec: i64,
    consumed_sec: Option<i64>,
}
impl NativeOAuth {
    pub fn profile(&self) -> &FederatedProfile {
        &self.profile
    }
    pub fn profile_for(origin: &str) -> OAuthResult<FederatedProfile> {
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
        Ok(FederatedProfile {
            issuer: origin.into(),
            resource: format!("{origin}/mcp"),
            origin: origin.into(),
            workbench_client_id: WB.into(),
        })
    }
    pub async fn connect(
        repository: SqliteRepository,
        origin: &str,
        bootstrap: bool,
    ) -> OAuthResult<Self> {
        let profile = Self::profile_for(origin)?;
        let existing: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM oauth_configuration WHERE singleton=1")
                .fetch_optional(&repository.pool)
                .await
                .map_err(unavailable)?;
        if existing.as_deref() != Some(origin) && !(bootstrap && existing.is_none()) {
            return Err(E::InvalidRequest);
        }
        let dummy = tokio::task::spawn_blocking(|| hash_password(&random()?))
            .await
            .map_err(unavailable)??;
        Ok(Self {
            repository,
            profile,
            dummy: Arc::new(dummy),
            password_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            native_only: false,
        })
    }
    pub fn with_native_only(mut self, enabled: bool) -> Self {
        self.native_only = enabled;
        self
    }
    pub fn native_only(&self) -> bool {
        self.native_only
    }
    async fn strict_native(&self, t: &mut Tx<'_>) -> OAuthResult<bool> {
        Ok(self.native_only
            || sqlx::query_scalar::<_, bool>(
                "SELECT consumed_sec IS NOT NULL FROM oauth_web_setup WHERE singleton=1",
            )
            .fetch_one(&mut **t)
            .await
            .map_err(unavailable)?)
    }
    async fn revoke_invites(t: &mut Tx<'_>, id: Option<&str>, now: i64) -> OAuthResult<()> {
        sqlx::query("UPDATE oauth_web_invites SET revoked_sec=? WHERE (? IS NULL OR invited_by=?) AND revoked_sec IS NULL AND consumed_sec IS NULL")
            .bind(now).bind(id).bind(id).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    async fn write(&self) -> OAuthResult<Tx<'_>> {
        self.repository
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(unavailable)
    }
    async fn check_issuer(&self, t: &mut Tx<'_>) -> OAuthResult<()> {
        let i: Option<String> =
            sqlx::query_scalar("SELECT issuer FROM oauth_configuration WHERE singleton=1")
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
    ) -> OAuthResult<()> {
        sqlx::query("INSERT INTO oauth_admin_events(id,principal_id,client_id,event_name,created_at_ms) VALUES(?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(id).bind(client).bind(event).bind(now*1000).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    async fn credential_event(
        t: &mut Tx<'_>,
        id: &str,
        event: &str,
        checkpoint: &str,
        now: i64,
    ) -> OAuthResult<()> {
        sqlx::query("INSERT INTO oauth_admin_events(id,principal_id,event_name,created_at_ms,credential_checkpoint) VALUES(?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(id).bind(event).bind(now*1000).bind(checkpoint).execute(&mut **t).await.map_err(unavailable)?;
        Ok(())
    }
    pub async fn initialize(&self) -> OAuthResult<()> {
        let now = time()?;
        let mut t = self.write().await?;
        sqlx::query("INSERT INTO oauth_configuration(singleton,issuer) VALUES(1,?)")
            .bind(&self.profile.issuer)
            .execute(&mut *t)
            .await
            .map_err(|_| E::InvalidRequest)?;
        sqlx::query(
            "INSERT INTO oauth_clients(client_id,redirect_uri,client_type) VALUES(?,?,'WORKBENCH')",
        )
        .bind(WB)
        .bind(format!("{}/oauth/callback", self.profile.origin))
        .execute(&mut *t)
        .await
        .map_err(unavailable)?;
        Self::event(&mut t, None, None, "INITIALIZE", now).await?;
        t.commit().await.map_err(unavailable)
    }
    async fn owner_in(t: &mut Tx<'_>, id: &str) -> OAuthResult<OwnerBinding> {
        let p=sqlx::query("SELECT id,display_name,issuer,subject FROM principals WHERE id=? AND kind='HUMAN' AND enabled=1 AND NOT EXISTS(SELECT 1 FROM oauth_accounts WHERE principal_id=principals.id)").bind(id).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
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
    pub async fn owner_preview(&self, id: &str) -> OAuthResult<OwnerBinding> {
        if !principal_id(id) {
            return Err(E::InvalidRequest);
        }
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let p = Self::owner_in(&mut t, id).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(p)
    }
    pub async fn enroll(&self, input: LocalNativeAccount) -> OAuthResult<NativeEnrollmentReceipt> {
        if !login_name(&input.login)
            || !valid_text(&input.display, 200)
            || !(14..=256).contains(&input.password.len())
            || input.bind_owner.is_some() && input.admin
        {
            return Err(E::InvalidRequest);
        }
        let secret = Zeroizing::new(input.password);
        let phc = tokio::task::spawn_blocking(move || hash_password(&secret))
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
                    sqlx::query_scalar("SELECT count(*) FROM oauth_accounts WHERE is_admin=1")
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
        sqlx::query("INSERT INTO oauth_accounts(principal_id,login_name,password_phc,is_admin,created_at_ms,recovery_digest,credential_checkpoint) VALUES(?,?,?,?,?,?,?)").bind(&id).bind(&input.login).bind(phc).bind(input.admin).bind(now*1000).bind(digest(&recovery)).bind(&checkpoint).execute(&mut *t).await.map_err(|_|E::InvalidRequest)?;
        Self::credential_event(&mut t, &id, event, &checkpoint, now).await?;
        t.commit().await.map_err(unavailable)?;
        Ok(NativeEnrollmentReceipt {
            principal_id: id,
            recovery_code: Some(recovery),
            credential_checkpoint: checkpoint,
        })
    }
    async fn account_state(t: &mut Tx<'_>, login: &str) -> OAuthResult<AccountState> {
        let state=sqlx::query("SELECT a.login_name,a.principal_id,a.password_phc,a.recovery_digest,a.is_admin,a.enabled,a.credential_revision,a.credential_checkpoint,a.restore_locked,p.display_name,p.issuer,p.subject FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.login_name=? AND p.kind='HUMAN' AND p.enabled=1").bind(login).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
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
    ) -> OAuthResult<NativeAccountPreview> {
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
    pub async fn account_checkpoint(&self, login: &str) -> OAuthResult<NativeCredentialCheckpoint> {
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
    ) -> OAuthResult<NativeEnrollmentReceipt> {
        self.change_password(input, true, None).await
    }
    async fn change_password(
        &self,
        input: LocalPasswordChange,
        rotate_recovery: bool,
        web_session: Option<&str>,
    ) -> OAuthResult<NativeEnrollmentReceipt> {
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
        let slot = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(unavailable)?;
        let old_phc = old.phc.clone();
        let old_recovery = old.recovery.clone();
        let recovering = input.recovering;
        let phc = tokio::task::spawn_blocking(move || {
            let _slot = slot;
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
        sqlx::query("UPDATE oauth_accounts SET password_phc=?,recovery_digest=?,enabled=1,restore_locked=0,credential_revision=credential_revision+1,credential_checkpoint=? WHERE principal_id=?").bind(phc).bind(digest_new).bind(&checkpoint).bind(id).execute(&mut *t).await.map_err(unavailable)?;
        sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE (grantor_id=? OR actor_id=?) AND revoked_sec IS NULL").bind(now).bind(id).bind(id).execute(&mut *t).await.map_err(unavailable)?;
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
    ) -> OAuthResult<()> {
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let login:String=sqlx::query_scalar("SELECT a.login_name FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND p.enabled=1 AND p.kind='HUMAN'").bind(principal).fetch_optional(&mut *t).await.map_err(unavailable)?.ok_or(E::AccessDenied)?;
        let now = time()?;
        Self::require_web_session(&mut t, web_session, principal, now).await?;
        sqlx::query("DELETE FROM oauth_account_rate WHERE window_sec<=?")
            .bind(now - 60)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        let attempts:i64=sqlx::query_scalar("INSERT INTO oauth_account_rate(login_digest,window_sec,attempt_count) VALUES(?,?,1) ON CONFLICT(login_digest) DO UPDATE SET attempt_count=min(attempt_count+1,1000) RETURNING attempt_count").bind(digest(&format!("password-change:{login}"))).bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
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
    pub async fn register_client(&self, c: LocalNativeClient) -> OAuthResult<Option<String>> {
        if !id_text(&c.client_id)
            || c.client_id == WB
            || !principal_id(&c.actor_id)
            || !matches!(
                c.client_type.as_str(),
                "PUBLIC" | "CONFIDENTIAL" | "SERVICE" | "HUMAN_CONSOLE"
            )
        {
            return Err(E::InvalidRequest);
        }
        let service = c.client_type == "SERVICE";
        if service != (c.redirect_uri.is_none() && c.grantor_id.is_none()) {
            return Err(E::InvalidRequest);
        }
        if !service {
            parsed_redirect(c.redirect_uri.as_deref().ok_or(E::InvalidRequest)?)?;
            if !c.grantor_id.as_deref().is_some_and(principal_id) {
                return Err(E::InvalidRequest);
            }
        }
        let human_console = c.client_type == "HUMAN_CONSOLE";
        if human_console
            && (c.grantor_id.as_deref() != Some(&c.actor_id)
                || !c
                    .redirect_uri
                    .as_deref()
                    .and_then(|u| parsed_redirect(u).ok())
                    .is_some_and(|u| u.scheme() == "http"))
        {
            return Err(E::InvalidRequest);
        }
        let secret = if !matches!(c.client_type.as_str(), "PUBLIC" | "HUMAN_CONSOLE") {
            Some(random()?)
        } else {
            None
        };
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let enabled:i64=sqlx::query_scalar("SELECT count(*) FROM principals WHERE id=? AND kind='EXECUTOR' AND enabled=1 AND issuer=?").bind(&c.actor_id).bind(&self.profile.issuer).fetch_one(&mut *t).await.map_err(unavailable)?;
        if !human_console && enabled != 1 {
            return Err(E::AccessDenied);
        }
        if let Some(ref g) = c.grantor_id {
            let allowed:i64=sqlx::query_scalar("SELECT count(*) FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND p.enabled=1 AND p.kind='HUMAN'").bind(g).fetch_one(&mut *t).await.map_err(unavailable)?;
            if allowed != 1 {
                return Err(E::AccessDenied);
            }
        }
        sqlx::query("INSERT INTO oauth_clients(client_id,redirect_uri,grantor_id,actor_id,secret_digest,client_type) VALUES(?,?,?,?,?,?)").bind(&c.client_id).bind(c.redirect_uri).bind(c.grantor_id).bind(&c.actor_id).bind(secret.as_deref().map(digest)).bind(&c.client_type).execute(&mut *t).await.map_err(|_|E::InvalidRequest)?;
        Self::event(
            &mut t,
            Some(&c.actor_id),
            Some(&c.client_id),
            "REGISTER_CLIENT",
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)?;
        Ok(secret)
    }
    pub async fn disable_client(&self, id: &str) -> OAuthResult<()> {
        if !id_text(id) || id == WB {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let c = Self::client(&mut t, id).await?;
        sqlx::query("UPDATE oauth_clients SET enabled=0 WHERE client_id=?")
            .bind(id)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        sqlx::query(
            "UPDATE oauth_grants SET revoked_sec=? WHERE client_id=? AND revoked_sec IS NULL",
        )
        .bind(now)
        .bind(id)
        .execute(&mut *t)
        .await
        .map_err(unavailable)?;
        sqlx::query("DELETE FROM oauth_pending WHERE client_id=?")
            .bind(id)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        Self::event(
            &mut t,
            c.actor_id.as_deref(),
            Some(id),
            "DISABLE_CLIENT",
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)
    }
    /// Irreversible native-only disable. Old issuer/subject and project role entries stay intact.
    pub async fn disable_login(&self, login: &str) -> OAuthResult<()> {
        if !login_name(login) {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let id: String = sqlx::query_scalar(
            "SELECT principal_id FROM oauth_accounts WHERE login_name=? AND enabled=1",
        )
        .bind(login)
        .fetch_optional(&mut *t)
        .await
        .map_err(unavailable)?
        .ok_or(E::AccessDenied)?;
        if self.strict_native(&mut t).await? {
            // A native-only account is not a usable owner simply because its
            // historical principal remains enabled. Protect the last actual login.
            let allowed:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM oauth_accounts a WHERE a.principal_id=? AND a.is_admin=1 AND a.enabled=1 AND a.restore_locked=0 AND NOT EXISTS(SELECT 1 FROM oauth_accounts n JOIN principals p ON p.id=n.principal_id WHERE n.is_admin=1 AND n.enabled=1 AND n.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN' AND n.principal_id<>?)) AND NOT EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND NOT EXISTS(SELECT 1 FROM project_members n JOIN principals p ON p.id=n.principal_id JOIN oauth_accounts a ON a.principal_id=p.id AND a.enabled=1 AND a.restore_locked=0 WHERE n.project_id=m.project_id AND n.role='OWNER' AND n.revoked_at_ms IS NULL AND p.kind='HUMAN' AND p.enabled=1 AND p.id<>?))").bind(&id).bind(&id).bind(&id).bind(&id).fetch_one(&mut *t).await.map_err(unavailable)?;
            if !allowed {
                return Err(E::AccessDenied);
            }
        }
        sqlx::query("UPDATE oauth_accounts SET enabled=0 WHERE principal_id=?")
            .bind(&id)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE (grantor_id=? OR actor_id=?) AND revoked_sec IS NULL").bind(now).bind(&id).bind(&id).execute(&mut *t).await.map_err(unavailable)?;
        Self::revoke_invites(&mut t, Some(&id), now).await?;
        Self::revoke_web_actor(&mut t, &id, Some(&id), "WEB_LOGIN_DISABLED", now).await?;
        Self::event(&mut t, Some(&id), None, "DISABLE_LOGIN", now).await?;
        t.commit().await.map_err(unavailable)
    }
    pub async fn reset_grants(&self) -> OAuthResult<()> {
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE revoked_sec IS NULL")
            .bind(now)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        // A restored backup may predate a client's revocation. Refuse to reuse any
        // non-workbench client registration/secret after restore, including machine clients.
        sqlx::query("UPDATE oauth_clients SET enabled=0 WHERE client_id<>?")
            .bind(WB)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        // A historical backup may contain superseded passwords/recovery digests. Keep native
        // login disabled by default until genuine operator re-verification/recovery; never
        // expose credentials just because they existed in the backup.
        sqlx::query("UPDATE oauth_accounts SET enabled=0,restore_locked=1")
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM oauth_pending")
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        Self::revoke_invites(&mut t, None, now).await?;
        // A restored pre-enrollment image must not resurrect a previously
        // distributed initialization authorization either.
        sqlx::query("UPDATE oauth_web_setup SET ticket_digest=NULL,expires_sec=0 WHERE singleton=1 AND consumed_sec IS NULL")
            .execute(&mut *t).await.map_err(unavailable)?;
        Self::revoke_web_all(&mut t, None, "WEB_RESTORE_INVALIDATE_ALL", now).await?;
        Self::event(&mut t, None, None, "RESTORE_INVALIDATE_ALL", now).await?;
        t.commit().await.map_err(unavailable)
    }
    async fn client_record(t: &mut Tx<'_>, id: &str) -> OAuthResult<Option<ClientRow>> {
        sqlx::query_as::<_,ClientRow>("SELECT client_id,redirect_uri,grantor_id,actor_id,secret_digest,client_type,enabled FROM oauth_clients WHERE client_id=?").bind(id).fetch_optional(&mut **t).await.map_err(unavailable)
    }
    async fn client(t: &mut Tx<'_>, id: &str) -> OAuthResult<ClientRow> {
        Self::client_record(t, id)
            .await?
            .filter(|row| row.enabled)
            .ok_or(E::InvalidClient)
    }
    /// Classify the rejection internally without changing the public invalid_client response.
    async fn authenticate_client(
        t: &mut Tx<'_>,
        c: &ClientAuthentication,
    ) -> OAuthResult<ClientRow> {
        if !id_text(&c.client_id) {
            return Err(E::ClientIdShape);
        }
        let row = Self::client_record(t, &c.client_id).await?;
        // Run the digest and fixed-width comparison even when the client is missing,
        // disabled or public. Classification is only for protected operational logs.
        let candidate = digest(c.secret.as_deref().unwrap_or(""));
        let expected = row
            .as_ref()
            .and_then(|r| r.secret_digest.as_deref())
            .unwrap_or("0000000000000000000000000000000000000000000000000000000000000000");
        let matches = fixed_eq(expected, &candidate);
        let row = row.ok_or(E::ClientNotRegistered)?;
        if !row.enabled {
            return Err(E::ClientDisabled);
        }
        match (&row.secret_digest, &c.secret) {
            (None, None) => Ok(row),
            // Preserve prior acceptance semantics for existing clients.
            (Some(_), Some(b)) if b.len() == 43 && matches => Ok(row),
            (Some(_), Some(b)) if !opaque(b, "") => Err(E::ClientCredentialShape),
            (Some(_), Some(_)) => Err(E::ClientCredentialMismatch),
            _ => Err(E::ClientCredentialMethod),
        }
    }
    async fn cleanup(t: &mut Tx<'_>, now: i64) -> OAuthResult<()> {
        sqlx::query("DELETE FROM oauth_pending WHERE expires_sec<=?")
            .bind(now)
            .execute(&mut **t)
            .await
            .map_err(unavailable)?;
        // Keep spent refresh/code hashes until family expiry (replay detection).
        sqlx::query("DELETE FROM oauth_grants WHERE expires_sec<=? OR revoked_sec IS NOT NULL")
            .bind(now)
            .execute(&mut **t)
            .await
            .map_err(unavailable)?;
        sqlx::query("DELETE FROM oauth_grants WHERE EXISTS(SELECT 1 FROM oauth_tokens t WHERE t.grant_id=oauth_grants.grant_id AND t.token_kind='CODE' AND t.consumed_sec IS NULL AND t.expires_sec<=?)").bind(now).execute(&mut **t).await.map_err(unavailable)?;
        sqlx::query("DELETE FROM oauth_tokens WHERE token_kind='ACCESS' AND expires_sec<=?")
            .bind(now)
            .execute(&mut **t)
            .await
            .map_err(unavailable)?;
        Ok(())
    }
    pub async fn begin_authorization(
        &self,
        r: AuthorizationRequest,
    ) -> OAuthResult<AuthorizationPage> {
        if r.resource != self.profile.resource {
            return Err(E::InvalidTarget);
        }
        if r.response_type != "code"
            || r.challenge_method != "S256"
            || !opaque(&r.challenge, "")
            || !valid_text(&r.state, 512)
            || !id_text(&r.client_id)
        {
            return Err(E::InvalidRequest);
        }
        let scope = normalize_scope(&r.scope)?;
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let c = Self::client(&mut t, &r.client_id).await?;
        if c.client_type == "SERVICE"
            || !c
                .redirect_uri
                .as_deref()
                .is_some_and(|v| match_redirect(v, &r.redirect_uri))
        {
            return Err(E::InvalidRequest);
        }
        if scope.contains(ADMIN) && !matches!(c.client_type.as_str(), "WORKBENCH" | "HUMAN_CONSOLE")
        {
            return Err(E::InvalidScope);
        }
        Self::cleanup(&mut t, now).await?;
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_pending")
            .fetch_one(&mut *t)
            .await
            .map_err(unavailable)?;
        if pending >= 256 {
            return Err(E::TemporarilyUnavailable);
        }
        let cookie = random()?;
        let csrf = random()?;
        sqlx::query("INSERT INTO oauth_pending(request_digest,csrf_digest,client_id,redirect_uri,resource,oauth_scope,oauth_state,pkce_challenge,expires_sec) VALUES(?,?,?,?,?,?,?,?,?)").bind(digest(&cookie)).bind(digest(&csrf)).bind(&c.client_id).bind(&r.redirect_uri).bind(&r.resource).bind(&scope).bind(&r.state).bind(&r.challenge).bind(now+300).execute(&mut *t).await.map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        Ok(AuthorizationPage {
            cookie,
            csrf,
            client_id: c.client_id,
            scope,
        })
    }
    fn redirect(&self, p: &Pending, key: &str, value: &str) -> OAuthResult<AuthorizationRedirect> {
        let mut u = parsed_redirect(&p.redirect_uri)?;
        u.query_pairs_mut()
            .append_pair(key, value)
            .append_pair("state", &p.oauth_state)
            .append_pair("iss", &self.profile.issuer);
        Ok(AuthorizationRedirect {
            location: u.to_string(),
        })
    }
    pub async fn decide(&self, r: AuthorizationDecision) -> OAuthResult<AuthorizationRedirect> {
        if !opaque(&r.cookie, "")
            || !opaque(&r.csrf, "")
            || r.password.len() > 256
            || r.login.len() > 64
        {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let p=sqlx::query_as::<_,Pending>("SELECT client_id,redirect_uri,resource,oauth_scope,oauth_state,pkce_challenge FROM oauth_pending WHERE request_digest=? AND csrf_digest=? AND expires_sec>?").bind(digest(&r.cookie)).bind(digest(&r.csrf)).bind(now).fetch_optional(&mut *t).await.map_err(unavailable)?.ok_or(E::InvalidRequest)?;
        sqlx::query("DELETE FROM oauth_pending WHERE request_digest=?")
            .bind(digest(&r.cookie))
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        if !r.approve {
            t.commit().await.map_err(unavailable)?;
            return self.redirect(&p, "error", "access_denied");
        }
        let count:i64=sqlx::query_scalar("INSERT INTO oauth_login_rate(singleton,window_sec,attempt_count) VALUES(1,?,1) ON CONFLICT(singleton) DO UPDATE SET window_sec=CASE WHEN window_sec<=excluded.window_sec-60 THEN excluded.window_sec ELSE window_sec END, attempt_count=CASE WHEN window_sec<=excluded.window_sec-60 THEN 1 ELSE min(attempt_count+1,1000) END RETURNING attempt_count").bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
        if count > 40 {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        sqlx::query("DELETE FROM oauth_account_rate WHERE window_sec<=?")
            .bind(now - 60)
            .execute(&mut *t)
            .await
            .map_err(unavailable)?;
        let attempts:i64=sqlx::query_scalar("INSERT INTO oauth_account_rate(login_digest,window_sec,attempt_count) VALUES(?,?,1) ON CONFLICT(login_digest) DO UPDATE SET attempt_count=min(attempt_count+1,1000) RETURNING attempt_count").bind(digest(&r.login.to_ascii_lowercase())).bind(now).fetch_one(&mut *t).await.map_err(unavailable)?;
        if attempts > 8 {
            t.commit().await.map_err(unavailable)?;
            return Err(E::TemporarilyUnavailable);
        }
        let account=sqlx::query_as::<_,Account>("SELECT a.principal_id,a.password_phc,a.is_admin FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE login_name=? AND a.enabled=1 AND p.enabled=1 AND p.kind='HUMAN'").bind(&r.login).fetch_optional(&mut *t).await.map_err(unavailable)?;
        t.commit().await.map_err(unavailable)?;
        let slot = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(unavailable)?;
        let expected = account
            .as_ref()
            .map(|a| a.password_phc.clone())
            .unwrap_or_else(|| (*self.dummy).clone());
        let secret = Zeroizing::new(r.password);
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
        let Some(a) = account.filter(|_| verified && login_name(&r.login)) else {
            return Err(E::AccessDenied);
        };
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let unchanged:i64=sqlx::query_scalar("SELECT count(*) FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND p.enabled=1 AND p.kind='HUMAN' AND a.password_phc=? AND a.is_admin=?").bind(&a.principal_id).bind(&a.password_phc).bind(a.is_admin).fetch_one(&mut *t).await.map_err(unavailable)?;
        if unchanged != 1 {
            return Err(E::AccessDenied);
        }
        let c = Self::client(&mut t, &p.client_id).await?;
        if !c
            .redirect_uri
            .as_deref()
            .is_some_and(|v| match_redirect(v, &p.redirect_uri))
            || p.resource != self.profile.resource
        {
            return Err(E::AccessDenied);
        }
        let actor = if c.client_type == "WORKBENCH" {
            &a.principal_id
        } else {
            if c.grantor_id.as_deref() != Some(&a.principal_id) {
                return Err(E::AccessDenied);
            }
            c.actor_id.as_ref().ok_or(E::AccessDenied)?
        };
        if p.oauth_scope.contains(ADMIN)
            && (!matches!(c.client_type.as_str(), "WORKBENCH" | "HUMAN_CONSOLE") || a.is_admin != 1)
        {
            return Err(E::AccessDenied);
        }
        let g = self
            .new_grant(
                &mut t,
                &c,
                actor,
                GrantIntent {
                    grantor: Some(&a.principal_id),
                    scope: &p.oauth_scope,
                    pending: Some(&p),
                    now,
                },
            )
            .await?;
        let code =
            Self::new_token(&mut t, &g.grant_id, "CODE", "cpco_", now, now + CODE_LIFE).await?;
        Self::event(
            &mut t,
            Some(&a.principal_id),
            Some(&c.client_id),
            "CONSENT_GRANTED",
            now,
        )
        .await?;
        t.commit().await.map_err(unavailable)?;
        self.redirect(&p, "code", &code)
    }
    async fn new_grant(
        &self,
        t: &mut Tx<'_>,
        c: &ClientRow,
        actor: &str,
        grant: GrantIntent<'_>,
    ) -> OAuthResult<Grant> {
        let GrantIntent {
            grantor,
            scope,
            pending: p,
            now,
        } = grant;
        Self::cleanup(t, now).await?;
        let count:i64=sqlx::query_scalar("SELECT count(*) FROM oauth_grants WHERE client_id=? AND actor_id=? AND revoked_sec IS NULL AND expires_sec>?").bind(&c.client_id).bind(actor).bind(now).fetch_one(&mut **t).await.map_err(unavailable)?;
        if count >= 32 {
            return Err(E::TemporarilyUnavailable);
        }
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_grants")
            .fetch_one(&mut **t)
            .await
            .map_err(unavailable)?;
        if total >= 128 {
            return Err(E::TemporarilyUnavailable);
        }
        let expires = now
            + if c.client_type == "SERVICE" {
                ACCESS
            } else {
                GRANT_LIFE
            };
        let g = Grant {
            grant_id: Uuid::new_v4().to_string(),
            client_id: c.client_id.clone(),
            actor_id: actor.into(),
            grantor_id: grantor.map(str::to_owned),
            resource: self.profile.resource.clone(),
            oauth_scope: scope.into(),
            redirect_uri: p.map(|p| p.redirect_uri.clone()),
            pkce_challenge: p.map(|p| p.pkce_challenge.clone()),
            expires_sec: expires,
            revoked_sec: None,
        };
        sqlx::query("INSERT INTO oauth_grants(grant_id,client_id,actor_id,grantor_id,resource,oauth_scope,redirect_uri,pkce_challenge,created_sec,expires_sec) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(&g.grant_id).bind(&g.client_id).bind(&g.actor_id).bind(&g.grantor_id).bind(&g.resource).bind(&g.oauth_scope).bind(&g.redirect_uri).bind(&g.pkce_challenge).bind(now).bind(expires).execute(&mut **t).await.map_err(unavailable)?;
        self.live_grant(t, &g, c, now).await?;
        Ok(g)
    }
    async fn live_grant(
        &self,
        t: &mut Tx<'_>,
        g: &Grant,
        c: &ClientRow,
        now: i64,
    ) -> OAuthResult<bool> {
        if g.revoked_sec.is_some()
            || g.expires_sec <= now
            || g.resource != self.profile.resource
            || g.client_id != c.client_id
        {
            return Err(E::InvalidGrant);
        }
        let principal: Option<String> =
            sqlx::query_scalar("SELECT kind FROM principals WHERE id=? AND enabled=1")
                .bind(&g.actor_id)
                .fetch_optional(&mut **t)
                .await
                .map_err(unavailable)?;
        if matches!(c.client_type.as_str(), "WORKBENCH" | "HUMAN_CONSOLE") {
            if c.client_type == "HUMAN_CONSOLE"
                && (c.actor_id.as_deref() != Some(&g.actor_id) || c.grantor_id != g.grantor_id)
            {
                return Err(E::InvalidGrant);
            }
            if principal.as_deref() != Some("HUMAN") || g.grantor_id.as_deref() != Some(&g.actor_id)
            {
                return Err(E::InvalidGrant);
            }
        } else if principal.as_deref() != Some("EXECUTOR")
            || c.actor_id.as_deref() != Some(&g.actor_id)
            || c.grantor_id != g.grantor_id
        {
            return Err(E::InvalidGrant);
        }
        if let Some(id) = g.grantor_id.as_ref() {
            let admin:Option<i64>=sqlx::query_scalar("SELECT a.is_admin FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.enabled=1 AND p.kind='HUMAN' AND p.enabled=1").bind(id).fetch_optional(&mut **t).await.map_err(unavailable)?;
            let admin = admin.ok_or(E::InvalidGrant)?;
            if g.oauth_scope.contains(ADMIN) {
                if matches!(c.client_type.as_str(), "WORKBENCH" | "HUMAN_CONSOLE") && admin == 1 {
                    return Ok(true);
                }
                return Err(E::InvalidGrant);
            }
        }
        Ok(false)
    }
    async fn new_token(
        t: &mut Tx<'_>,
        id: &str,
        kind: &str,
        prefix: &str,
        now: i64,
        expiry: i64,
    ) -> OAuthResult<String> {
        let value = format!("{prefix}{}", random()?);
        sqlx::query("INSERT INTO oauth_tokens(token_digest,grant_id,token_kind,created_sec,expires_sec) VALUES(?,?,?,?,?)").bind(digest(&value)).bind(id).bind(kind).bind(now).bind(expiry).execute(&mut **t).await.map_err(unavailable)?;
        Ok(value)
    }
    async fn token_row(t: &mut Tx<'_>, raw: &str) -> OAuthResult<Token> {
        sqlx::query_as::<_,Token>("SELECT grant_id,token_kind,created_sec,expires_sec,consumed_sec FROM oauth_tokens WHERE token_digest=?").bind(digest(raw)).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::InvalidGrant)
    }
    async fn grant(t: &mut Tx<'_>, id: &str) -> OAuthResult<Grant> {
        sqlx::query_as::<_,Grant>("SELECT grant_id,client_id,actor_id,grantor_id,resource,oauth_scope,redirect_uri,pkce_challenge,expires_sec,revoked_sec FROM oauth_grants WHERE grant_id=?").bind(id).fetch_optional(&mut **t).await.map_err(unavailable)?.ok_or(E::InvalidGrant)
    }
    async fn revoke_family(t: &mut Tx<'_>, g: &Grant, now: i64, event: &str) -> OAuthResult<()> {
        let n = sqlx::query(
            "UPDATE oauth_grants SET revoked_sec=? WHERE grant_id=? AND revoked_sec IS NULL",
        )
        .bind(now)
        .bind(&g.grant_id)
        .execute(&mut **t)
        .await
        .map_err(unavailable)?
        .rows_affected();
        if n != 0 {
            Self::event(t, Some(&g.actor_id), Some(&g.client_id), event, now).await?
        }
        Ok(())
    }
    async fn issue(t: &mut Tx<'_>, g: &Grant, now: i64, refresh: bool) -> OAuthResult<TokenReply> {
        // Old access credentials from this same family stop immediately on successful renewal.
        sqlx::query("UPDATE oauth_tokens SET consumed_sec=? WHERE grant_id=? AND token_kind='ACCESS' AND consumed_sec IS NULL").bind(now).bind(&g.grant_id).execute(&mut **t).await.map_err(unavailable)?;
        if refresh {
            let rows:i64=sqlx::query_scalar("SELECT count(*) FROM oauth_tokens WHERE grant_id=? AND token_kind='REFRESH' AND created_sec>?").bind(&g.grant_id).bind(now-60).fetch_one(&mut **t).await.map_err(unavailable)?;
            if rows >= 16 {
                return Err(E::TemporarilyUnavailable);
            }
            let rows: i64 =
                sqlx::query_scalar("SELECT count(*) FROM oauth_tokens WHERE grant_id=?")
                    .bind(&g.grant_id)
                    .fetch_one(&mut **t)
                    .await
                    .map_err(unavailable)?;
            if rows >= 100000 {
                return Err(E::TemporarilyUnavailable);
            }
        }
        let expires = (now + ACCESS).min(g.expires_sec);
        let access = Self::new_token(t, &g.grant_id, "ACCESS", "cpac_", now, expires).await?;
        let r = if refresh {
            Some(
                Self::new_token(
                    t,
                    &g.grant_id,
                    "REFRESH",
                    "cprt_",
                    now,
                    (now + REFRESH_IDLE).min(g.expires_sec),
                )
                .await?,
            )
        } else {
            None
        };
        Ok(TokenReply {
            access_token: access,
            token_type: "Bearer",
            expires_in: expires - now,
            refresh_token: r,
            scope: g.oauth_scope.clone(),
        })
    }
    pub async fn token(&self, r: TokenRequest) -> OAuthResult<TokenReply> {
        if r.resource.as_deref() != Some(&self.profile.resource) {
            return Err(E::InvalidTarget);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let c = Self::authenticate_client(&mut t, &r.client).await?;
        let reply = if r.grant_type == "client_credentials" {
            if c.client_type != "SERVICE" {
                return Err(E::ClientGrantType);
            }
            if r.code.is_some()
                || r.refresh_token.is_some()
                || r.verifier.is_some()
                || r.redirect_uri.is_some()
            {
                return Err(E::ClientGrantFields);
            }
            let scope = normalize_scope(r.scope.as_deref().unwrap_or(MCP))?;
            if scope != MCP {
                return Err(E::InvalidScope);
            }
            let actor = c.actor_id.as_ref().ok_or(E::InvalidClient)?;
            let g = self
                .new_grant(
                    &mut t,
                    &c,
                    actor,
                    GrantIntent {
                        grantor: None,
                        scope: &scope,
                        pending: None,
                        now,
                    },
                )
                .await?;
            let r = Self::issue(&mut t, &g, now, false).await?;
            Self::event(
                &mut t,
                Some(actor),
                Some(&c.client_id),
                "SERVICE_GRANT",
                now,
            )
            .await?;
            r
        } else {
            let code = r.grant_type == "authorization_code";
            if !code && r.grant_type != "refresh_token" {
                return Err(E::UnsupportedGrantType);
            }
            if c.client_type == "SERVICE" {
                return Err(E::ClientGrantType);
            }
            let raw = if code {
                if r.refresh_token.is_some() || r.scope.is_some() {
                    return Err(E::InvalidRequest);
                }
                r.code
                    .as_deref()
                    .filter(|x| opaque(x, "cpco_"))
                    .ok_or(E::InvalidGrant)?
            } else {
                if r.code.is_some() || r.verifier.is_some() || r.redirect_uri.is_some() {
                    return Err(E::InvalidRequest);
                }
                r.refresh_token
                    .as_deref()
                    .filter(|x| opaque(x, "cprt_"))
                    .ok_or(E::InvalidGrant)?
            };
            let tok = Self::token_row(&mut t, raw).await?;
            if tok.token_kind != if code { "CODE" } else { "REFRESH" } {
                return Err(E::InvalidGrant);
            }
            let mut g = Self::grant(&mut t, &tok.grant_id).await?;
            self.live_grant(&mut t, &g, &c, now).await?;
            if code {
                let v = r
                    .verifier
                    .as_deref()
                    .filter(|v| verifier(v))
                    .ok_or(E::InvalidGrant)?;
                if g.redirect_uri.as_deref() != r.redirect_uri.as_deref()
                    || !g.pkce_challenge.as_deref().is_some_and(|p| {
                        fixed_eq(p, &URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())))
                    })
                {
                    return Err(E::InvalidGrant);
                }
            }
            // A consumed credential is a reuse even after its own nominal expiry, while the grant lives.
            if tok.consumed_sec.is_some() {
                Self::revoke_family(&mut t, &g, now, "TOKEN_REPLAY_REVOKED").await?;
                t.commit().await.map_err(unavailable)?;
                return Err(E::InvalidGrant);
            }
            let requested = if code {
                None
            } else {
                r.scope.as_deref().map(normalize_scope).transpose()?
            };
            if requested.as_ref().is_some_and(|s| {
                s.split_ascii_whitespace()
                    .any(|v| !g.oauth_scope.split_ascii_whitespace().any(|old| v == old))
            }) {
                return Err(E::InvalidScope);
            }
            if tok.created_sec > now || tok.expires_sec <= now {
                return Err(E::InvalidGrant);
            }
            if let Some(scope) = requested {
                if scope != g.oauth_scope {
                    sqlx::query("UPDATE oauth_grants SET oauth_scope=? WHERE grant_id=?")
                        .bind(&scope)
                        .bind(&g.grant_id)
                        .execute(&mut *t)
                        .await
                        .map_err(unavailable)?;
                    g.oauth_scope = scope;
                }
            }
            sqlx::query("UPDATE oauth_tokens SET consumed_sec=? WHERE token_digest=? AND consumed_sec IS NULL").bind(now).bind(digest(raw)).execute(&mut *t).await.map_err(unavailable)?;
            Self::issue(&mut t, &g, now, true).await?
        };
        t.commit().await.map_err(unavailable)?;
        Ok(reply)
    }
    pub async fn revoke(&self, c: ClientAuthentication, token: &str) -> OAuthResult<()> {
        if token.len() > 256 {
            return Err(E::InvalidRequest);
        }
        let now = time()?;
        let mut t = self.write().await?;
        self.check_issuer(&mut t).await?;
        let c = Self::authenticate_client(&mut t, &c).await?;
        if opaque(token, "cpac_") || opaque(token, "cprt_") {
            match Self::token_row(&mut t, token).await {
                Ok(tok) => {
                    let g = Self::grant(&mut t, &tok.grant_id).await?;
                    if g.client_id == c.client_id {
                        Self::revoke_family(&mut t, &g, now, "CLIENT_REVOKE").await?
                    }
                }
                Err(E::InvalidGrant) => {}
                Err(e) => return Err(e),
            }
        }
        t.commit().await.map_err(unavailable)
    }
    /// Internal resource-server introspection. No external endpoint, no public identity disclosure.
    pub async fn validate(&self, raw: &str) -> OAuthResult<OAuthIdentity> {
        if !opaque(raw, "cpac_") {
            return Err(E::InvalidGrant);
        }
        let now = time()?;
        let mut t = self.repository.pool.begin().await.map_err(unavailable)?;
        self.check_issuer(&mut t).await?;
        let tok = Self::token_row(&mut t, raw).await?;
        if tok.token_kind != "ACCESS"
            || tok.consumed_sec.is_some()
            || tok.created_sec > now
            || tok.expires_sec <= now
        {
            return Err(E::InvalidGrant);
        }
        let g = Self::grant(&mut t, &tok.grant_id).await?;
        let c = Self::client(&mut t, &g.client_id).await?;
        let admin = self.live_grant(&mut t, &g, &c, now).await?;
        if !g.oauth_scope.split_ascii_whitespace().any(|s| s == MCP) {
            return Err(E::InvalidScope);
        }
        t.commit().await.map_err(unavailable)?;
        Ok(OAuthIdentity {
            principal_id: g.actor_id,
            global_admin: admin,
            expires_at: tok.expires_sec.min(g.expires_sec),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_redirects_and_scopes_never_alias() {
        assert!(match_redirect(
            "https://client.example/cb",
            "https://client.example/cb"
        ));
        assert!(!match_redirect(
            "https://client.example/cb",
            "https://client.example:444/cb"
        ));
        assert!(!match_redirect(
            "https://client.example/cb",
            "https://client.example/cb/"
        ));
        assert!(!match_redirect(
            "https://client.example/cb",
            "https://client.example@other.example/cb"
        ));
        assert!(!match_redirect(
            "https://client.example/cb",
            "https://client.example/cb?code=anything"
        ));
        assert!(match_redirect(
            "http://127.0.0.1:17170/callback",
            "http://127.0.0.1:19000/callback"
        ));
        assert!(!match_redirect(
            "http://127.0.0.1:17170/callback",
            "http://127.0.0.1:19000/other"
        ));
        assert!(!match_redirect(
            "http://127.0.0.1:17170/callback",
            "http://localhost:19000/callback"
        ));
        assert!(normalize_scope("co-partner:mcp co-partner:admin").is_ok());
        assert_eq!(
            normalize_scope("co-partner:mcp other"),
            Err(E::InvalidScope)
        );
        assert!(NativeOAuth::profile_for("https://api.example:8443").is_ok());
        assert!(NativeOAuth::profile_for("https://api.example:8443/").is_err());
        assert!(NativeOAuth::profile_for("http://api.example").is_err());
    }
    #[tokio::test]
    async fn native_grant_rotation_and_replay_never_restore_access() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let db = SqliteRepository::open(&dir.path().join("test.db"))
            .await
            .unwrap();
        let origin = "https://unit-native.example";
        let asrv = NativeOAuth::connect(db.clone(), origin, true)
            .await
            .unwrap();
        asrv.initialize().await.unwrap();
        let password = String::from("fixture-long-password-123456");
        let receipt = asrv
            .enroll(LocalNativeAccount {
                login: "unitperson".into(),
                display: "Unit person".into(),
                password: password.clone(),
                bind_owner: None,
                admin: false,
            })
            .await
            .unwrap();
        let id = receipt.principal_id;
        let verifier = random().unwrap();
        let resource = format!("{origin}/mcp");
        let redirect = format!("{origin}/oauth/callback");
        let request = asrv
            .begin_authorization(AuthorizationRequest {
                client_id: WB.into(),
                redirect_uri: redirect.clone(),
                resource: resource.clone(),
                scope: MCP.into(),
                state: "unit-fixture-state".into(),
                challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
                challenge_method: "S256".into(),
                response_type: "code".into(),
            })
            .await
            .unwrap();
        let result = asrv
            .decide(AuthorizationDecision {
                cookie: request.cookie,
                csrf: request.csrf,
                login: "unitperson".into(),
                password,
                approve: true,
            })
            .await
            .unwrap();
        let url = Url::parse(&result.location).unwrap();
        let code = url
            .query_pairs()
            .find(|(k, _)| k == "code")
            .unwrap()
            .1
            .to_string();
        let exchange = |challenge: String| TokenRequest {
            client: ClientAuthentication {
                client_id: WB.into(),
                secret: None,
            },
            grant_type: "authorization_code".into(),
            resource: Some(resource.clone()),
            code: Some(code.clone()),
            redirect_uri: Some(redirect.clone()),
            verifier: Some(challenge),
            refresh_token: None,
            scope: None,
        };
        assert!(matches!(
            asrv.token(exchange(random().unwrap())).await,
            Err(E::InvalidGrant)
        ));
        let a = asrv.token(exchange(verifier)).await.unwrap();
        let actor = asrv.validate(&a.access_token).await.unwrap();
        assert_eq!(actor.principal_id, id);
        assert!(!actor.global_admin);
        let refresh = a.refresh_token.unwrap();
        let exchange2 = || TokenRequest {
            client: ClientAuthentication {
                client_id: WB.into(),
                secret: None,
            },
            grant_type: "refresh_token".into(),
            resource: Some(resource.clone()),
            code: None,
            redirect_uri: None,
            verifier: None,
            refresh_token: Some(refresh.clone()),
            scope: None,
        };
        let b = asrv.token(exchange2()).await.unwrap();
        assert!(asrv.validate(&a.access_token).await.is_err());
        assert!(asrv.validate(&b.access_token).await.is_ok());
        assert!(matches!(
            asrv.token(exchange2()).await,
            Err(E::InvalidGrant)
        ));
        assert!(asrv.validate(&b.access_token).await.is_err());
        let resumed = NativeOAuth::connect(db.clone(), origin, false)
            .await
            .unwrap();
        assert!(resumed.validate(&b.access_token).await.is_err());
        assert!(
            NativeOAuth::connect(db.clone(), "https://wrong.example", false)
                .await
                .is_err()
        );
        db.close().await;
    }
    #[tokio::test]
    async fn migrated_account_recovery_is_personal_atomic_and_one_time() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let db = SqliteRepository::open(&dir.path().join("recovery.db"))
            .await
            .unwrap();
        let srv = NativeOAuth::connect(db.clone(), "https://recovery-unit.example", true)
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
        sqlx::query("UPDATE oauth_accounts SET recovery_digest=NULL,credential_checkpoint=NULL WHERE principal_id=?").bind(&id).execute(&db.pool).await.unwrap();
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
            "SELECT count(*) FROM oauth_accounts WHERE principal_id=? AND is_admin=1",
        )
        .bind(&id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        db.close().await;
    }

    #[tokio::test]
    async fn explicit_token_expiry_boundaries_are_enforced_in_ephemeral_fixture() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let db = SqliteRepository::open(&dir.path().join("expiry.db"))
            .await
            .unwrap();
        let origin = "https://expiry-unit.example";
        let srv = NativeOAuth::connect(db.clone(), origin, true)
            .await
            .unwrap();
        srv.initialize().await.unwrap();
        let password = "fixture-expiry-password";
        srv.enroll(LocalNativeAccount {
            login: "expiryuser".into(),
            display: "Fixture expiry".into(),
            password: password.into(),
            bind_owner: None,
            admin: false,
        })
        .await
        .unwrap();
        let verifier = random().unwrap();
        let resource = format!("{origin}/mcp");
        let redirect = format!("{origin}/oauth/callback");
        async fn code(
            srv: &NativeOAuth,
            verifier: &str,
            resource: &str,
            redirect: &str,
            password: &str,
        ) -> String {
            let p = srv
                .begin_authorization(AuthorizationRequest {
                    client_id: WB.into(),
                    redirect_uri: redirect.into(),
                    resource: resource.into(),
                    scope: MCP.into(),
                    state: random().unwrap(),
                    challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
                    challenge_method: "S256".into(),
                    response_type: "code".into(),
                })
                .await
                .unwrap();
            let r = srv
                .decide(AuthorizationDecision {
                    cookie: p.cookie,
                    csrf: p.csrf,
                    login: "expiryuser".into(),
                    password: password.into(),
                    approve: true,
                })
                .await
                .unwrap();
            Url::parse(&r.location)
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == "code")
                .unwrap()
                .1
                .to_string()
        }
        let exchange = |code: String| TokenRequest {
            client: ClientAuthentication {
                client_id: WB.into(),
                secret: None,
            },
            grant_type: "authorization_code".into(),
            resource: Some(resource.clone()),
            code: Some(code),
            redirect_uri: Some(redirect.clone()),
            verifier: Some(verifier.clone()),
            refresh_token: None,
            scope: None,
        };
        let expired = code(&srv, &verifier, &resource, &redirect, password).await;
        sqlx::query("UPDATE oauth_tokens SET expires_sec=? WHERE token_digest=?")
            .bind(time().unwrap() - 1)
            .bind(digest(&expired))
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            srv.token(exchange(expired)).await,
            Err(E::InvalidGrant)
        ));
        let issued = srv
            .token(exchange(
                code(&srv, &verifier, &resource, &redirect, password).await,
            ))
            .await
            .unwrap();
        assert!(srv.validate(&issued.access_token).await.is_ok());
        let refresh = issued.refresh_token.unwrap();
        // Simulate boundary in this temporary DB only, not the live clock.
        sqlx::query("UPDATE oauth_tokens SET expires_sec=? WHERE token_digest IN (?,?)")
            .bind(time().unwrap() - 1)
            .bind(digest(&issued.access_token))
            .bind(digest(&refresh))
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            srv.validate(&issued.access_token).await,
            Err(E::InvalidGrant)
        ));
        assert!(matches!(
            srv.token(TokenRequest {
                client: ClientAuthentication {
                    client_id: WB.into(),
                    secret: None
                },
                grant_type: "refresh_token".into(),
                resource: Some(resource),
                code: None,
                redirect_uri: None,
                verifier: None,
                refresh_token: Some(refresh),
                scope: None
            })
            .await,
            Err(E::InvalidGrant)
        ));
        db.close().await;
    }
}

#[path = "native_admin.rs"]
mod native_admin;

#[path = "web_jwt.rs"]
mod web_jwt;
