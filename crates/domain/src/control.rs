//! Durable project and requirement invariants. No SQLx, HTTP, MCP or external I/O.

use chrono::{DateTime, SecondsFormat, Utc};
use co_partner_contracts::native_oauth::*;
use co_partner_contracts::v1::{records::*, *};
use co_partner_infrastructure::{
    ControlStore, ControlTransaction, SummaryFacts, TrustedDelivery, TrustedEvidence, TrustedGit,
    TrustedResourceManager,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[path = "history.rs"]
mod history;
const HUMAN_REVIEW: &str = "human-review";
const REGISTER: &str = "co_partner_project_register";
const CREATE: &str = "co_partner_requirement_create";
const UPDATE: &str = "co_partner_requirement_update";

/// Owns project/requirement invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ControlDomain {
    store: Arc<dyn ControlStore>,
    #[cfg(unix)]
    oauth: Option<Arc<co_partner_infrastructure::OAuthProvider>>,
    native_oauth: Option<Arc<co_partner_infrastructure::NativeOAuth>>,
    git: Option<Arc<dyn TrustedGit>>,
    evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    delivery_manager: Option<Arc<dyn TrustedDelivery>>,
    resource_manager: Option<Arc<TrustedResourceManager>>,
    scan_positions: Arc<Mutex<BTreeMap<String, ClaimPosition>>>,
    reaper_position: Arc<Mutex<Option<PagePosition>>>,
}
impl ControlDomain {
    pub async fn wait_observation(&self, seen: u64) -> u64 {
        self.store.wait_observation(seen).await
    }
    pub async fn observation_stamp(&self, actor: &AuthContext) -> ControlResult<(i64, i64)> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut *tx, actor).await?;
        tx.observation_stamp(&actor.principal_id).await
    }
    pub async fn observe(
        &self,
        actor: &AuthContext,
        q: &co_partner_contracts::observer::Observation,
    ) -> ControlResult<co_partner_contracts::observer::ObservationPage> {
        use co_partner_contracts::observer::Topic;
        if matches!(
            q.topic,
            Topic::HistoryProjects | Topic::HistoryTasks | Topic::HistoryDetail
        ) {
            return self.observe_history(actor, q).await;
        }
        if !(1..=100).contains(&q.limit)
            || q.page > 100_000
            || q.priority.is_some_and(|v| v > 100)
            || q.keyword.as_ref().is_some_and(|v| v.len() > 200)
            || q.agent.as_ref().is_some_and(|v| !canonical_uuid(v))
            || q.status.as_deref().is_some_and(|s| {
                !matches!(
                    s,
                    "DRAFT"
                        | "READY"
                        | "ACTIVE"
                        | "PAUSED"
                        | "CANCELLING"
                        | "CANCELLED"
                        | "DONE"
                        | "ATTENTION"
                ) && !(q.topic == Topic::ManageUsers
                    && matches!(s, "ENABLED_EXECUTOR" | "ENABLED_HUMAN"))
            })
        {
            return Err(invalid("query"));
        }
        if matches!(q.topic, Topic::Detail | Topic::Body | Topic::ActiveAgents)
            && (q.project.is_none() || !q.requirement.as_deref().is_some_and(canonical_uuid))
        {
            return Err(invalid("requirement"));
        }
        if matches!(q.topic, Topic::Body | Topic::ActiveAgents) {
            let version = q.version.as_deref().ok_or_else(|| invalid("version"))?;
            positive_integer(version, "version")?;
        } else if q.version.is_some() {
            return Err(invalid("version"));
        }
        if q.topic == Topic::ProjectRef && q.project.is_none() {
            return Err(invalid("project"));
        }
        if matches!(
            q.topic,
            Topic::WebSessions
                | Topic::ManageMe
                | Topic::ManageUsers
                | Topic::ManageClients
                | Topic::ManageInvites
                | Topic::ManageGrants
        ) {
            if q.project.is_some() || q.requirement.is_some() {
                return Err(invalid("management_query"));
            }
            let p = self.native_oauth.as_ref().ok_or_else(not_found)?;
            let sid = actor.web_session_id.as_deref().ok_or_else(|| {
                error(
                    ErrorCode::AuthenticationRequired,
                    "Browser session required.",
                )
            })?;
            let result = if q.topic == Topic::WebSessions {
                p.web_sessions(sid, &actor.principal_id, actor.global_admin, q)
                    .await
            } else {
                p.management_read(sid, &actor.principal_id, actor.global_admin, q)
                    .await
            };
            let mut page = result.map_err(|_| {
                error(
                    ErrorCode::Forbidden,
                    "Management observation requires the authorized human scope.",
                )
            })?;
            if q.topic == Topic::ManageMe {
                for row in &mut page.rows {
                    if row["admin"].as_bool() == Some(true) {
                        row["trustedRepositories"] =
                            json!(self.git.as_ref().map_or_else(Vec::new, |g| g
                                .trusted_repositories()
                                .into_iter()
                                .filter(|r| validate_repository_ref(r, "refs/heads/main").is_ok())
                                .collect::<Vec<_>>()));
                    }
                }
            }
            return Ok(page);
        }
        let mut tx = self.store.begin_read().await?;
        if matches!(
            q.topic,
            Topic::ManageProject
                | Topic::ManageMembers
                | Topic::ManageRequirements
                | Topic::ManageRequirement
                | Topic::ManageReconcile
                | Topic::ManageDecisions
        ) {
            let project = q.project.as_deref().ok_or_else(|| invalid("project"))?;
            if matches!(q.topic, Topic::ManageRequirement)
                && (!q.requirement.as_deref().is_some_and(canonical_uuid) || q.limit != 1)
            {
                return Err(invalid("requirement"));
            }
            if !matches!(q.topic, Topic::ManageRequirement) && q.requirement.is_some() {
                return Err(invalid("requirement"));
            }
            authorize(
                &mut *tx,
                actor,
                project,
                if matches!(
                    q.topic,
                    Topic::ManageProject
                        | Topic::ManageMembers
                        | Topic::ManageReconcile
                        | Topic::ManageDecisions
                ) {
                    &["OWNER"]
                } else {
                    &["OWNER", "EDITOR"]
                },
            )
            .await?;
            if !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
            {
                return Err(error(ErrorCode::Forbidden, "Human management required."));
            }
            let mut page = tx
                .observe(&actor.principal_id, q, Utc::now().timestamp_millis())
                .await?;
            if matches!(
                q.topic,
                Topic::ManageProject | Topic::ManageRequirements | Topic::ManageRequirement
            ) {
                let urls = self.git.as_ref().map_or_else(Vec::new, |g| {
                    g.trusted_repositories()
                        .into_iter()
                        .filter(|r| {
                            g.allows_binding(project, r)
                                && validate_repository_ref(r, "refs/heads/main").is_ok()
                        })
                        .collect::<Vec<_>>()
                });
                if q.topic == Topic::ManageProject {
                    for row in &mut page.rows {
                        row["boundRepositories"] = json!(urls);
                    }
                } else {
                    // EDITOR may prepare a draft from actual project-bound repos without
                    // being granted OWNER-only project policy and activation operations.
                    let p = tx.project(project).await?.ok_or_else(not_found)?;
                    page.meta["boundRepositories"] = json!(urls);
                    page.meta["defaultRepository"] = json!(p.repository_url);
                    page.meta["defaultBaseRef"] = json!(p.target_ref);
                }
            }
            return Ok(page);
        }
        if let Some(project) = &q.project {
            authorize(&mut *tx, actor, project, &[]).await?
        } else {
            authenticate(&mut *tx, actor).await?
        }
        tx.observe(&actor.principal_id, q, Utc::now().timestamp_millis())
            .await
    }
    /// Construct the domain independently of the concrete database implementation.
    pub fn new(store: Arc<dyn ControlStore>) -> Self {
        Self {
            store,
            git: None,
            evidence_manager: None,
            delivery_manager: None,
            resource_manager: None,
            #[cfg(unix)]
            oauth: None,
            native_oauth: None,
            scan_positions: Arc::new(Mutex::new(BTreeMap::new())),
            reaper_position: Arc::new(Mutex::new(None)),
        }
    }

    #[cfg(unix)]
    pub fn with_oauth(mut self, p: Arc<co_partner_infrastructure::OAuthProvider>) -> Self {
        self.oauth = Some(p);
        self
    }
    pub fn with_native_oauth(mut self, p: Arc<co_partner_infrastructure::NativeOAuth>) -> Self {
        self.native_oauth = Some(p);
        self
    }
    pub async fn web_login(
        &self,
        login: &str,
        password: String,
        prior: Option<&str>,
    ) -> OAuthResult<co_partner_contracts::web_session::WebLoginResult> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_login(login, password, prior)
            .await
    }
    pub async fn web_validate(
        &self,
        raw: &str,
    ) -> OAuthResult<co_partner_contracts::web_session::WebSessionInfo> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_validate(raw)
            .await
    }
    pub async fn web_revoke(&self, raw: &str, sid: &str) -> OAuthResult<bool> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_revoke(raw, sid)
            .await
    }
    pub async fn web_rotate(&self, raw: &str, password: String) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_rotate(raw, password)
            .await
    }
    pub fn native_oauth_enabled(&self) -> bool {
        self.native_oauth.is_some()
    }
    pub fn federated_profile(&self) -> Option<FederatedProfile> {
        if let Some(p) = self.native_oauth.as_ref() {
            return Some(p.profile().clone());
        }
        #[cfg(unix)]
        {
            self.oauth.as_ref().map(|v| v.profile().clone())
        }
        #[cfg(not(unix))]
        {
            None
        }
    }
    pub async fn federated_auth(&self, token: &str) -> ControlResult<(AuthContext, i64)> {
        let denied = || {
            error(
                ErrorCode::AuthenticationRequired,
                "OAuth authorization is inactive, unavailable, or unregistered.",
            )
        };
        if let Some(p) = self.native_oauth.as_ref() {
            let x = p.validate(token).await.map_err(|_| denied())?;
            return Ok((
                AuthContext {
                    principal_id: x.principal_id,
                    global_admin: x.global_admin,
                    request_id: new_id(),
                    web_session_id: None,
                },
                x.expires_at,
            ));
        }
        #[cfg(unix)]
        {
            let s = self
                .oauth
                .as_ref()
                .ok_or_else(denied)?
                .validate(token)
                .await
                .map_err(|_| denied())?;
            let mut tx = self.store.begin_read().await?;
            let p = tx
                .principal_by_subject(&s.issuer, &s.subject)
                .await?
                .filter(|p| p.enabled && p.kind == s.kind)
                .ok_or_else(denied)?;
            tx.commit().await?;
            Ok((
                AuthContext {
                    principal_id: p.id,
                    request_id: new_id(),
                    global_admin: s.independently_enrolled_admin && p.kind == "HUMAN",
                    web_session_id: None,
                },
                s.expires_at,
            ))
        }
        #[cfg(not(unix))]
        {
            let _ = token;
            Err(denied())
        }
    }
    pub async fn issue_web_setup(&self) -> OAuthResult<String> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .issue_web_setup()
            .await
    }
    pub async fn web_setup_status(
        &self,
    ) -> OAuthResult<co_partner_contracts::web_admin::SetupStatus> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_setup_status()
            .await
    }
    pub async fn web_enroll(
        &self,
        input: co_partner_contracts::web_admin::WebEnrollment,
        setup: bool,
    ) -> OAuthResult<co_partner_contracts::web_admin::WebEnrollmentReceipt> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .web_enroll(input, setup)
            .await
    }
    pub async fn workbench_identity(&self, token: &str) -> OAuthResult<String> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .workbench_identity(token)
            .await
    }
    pub async fn identity_mutate(
        &self,
        token: &str,
        cmd: co_partner_contracts::web_admin::IdentityEnvelope,
    ) -> OAuthResult<Value> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .identity_mutate(token, cmd)
            .await
    }
    pub async fn oauth_initialize(&self) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .initialize()
            .await
    }
    pub async fn oauth_owner_preview(&self, id: &str) -> OAuthResult<OwnerBinding> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .owner_preview(id)
            .await
    }
    pub async fn oauth_enroll(
        &self,
        input: LocalNativeAccount,
    ) -> OAuthResult<NativeEnrollmentReceipt> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .enroll(input)
            .await
    }
    pub async fn oauth_account_checkpoint(
        &self,
        login: &str,
    ) -> OAuthResult<NativeCredentialCheckpoint> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .account_checkpoint(login)
            .await
    }
    pub async fn oauth_account_preview(
        &self,
        login: &str,
        recover: bool,
    ) -> OAuthResult<NativeAccountPreview> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .account_preview(login, recover)
            .await
    }
    pub async fn oauth_rotate_local(
        &self,
        input: LocalPasswordChange,
    ) -> OAuthResult<NativeEnrollmentReceipt> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .rotate_local(input)
            .await
    }
    pub async fn oauth_change_authenticated(
        &self,
        actor: &AuthContext,
        current: String,
        new: String,
    ) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .change_authenticated(
                &actor.principal_id,
                actor
                    .web_session_id
                    .as_deref()
                    .ok_or(OAuthError::AccessDenied)?,
                current,
                new,
            )
            .await
    }
    pub async fn oauth_register_client(
        &self,
        input: LocalNativeClient,
    ) -> OAuthResult<Option<String>> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .register_client(input)
            .await
    }
    pub async fn oauth_reset_grants(&self) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .reset_grants()
            .await
    }
    pub async fn oauth_begin(&self, input: AuthorizationRequest) -> OAuthResult<AuthorizationPage> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .begin_authorization(input)
            .await
    }
    pub async fn oauth_decide(
        &self,
        input: AuthorizationDecision,
    ) -> OAuthResult<AuthorizationRedirect> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .decide(input)
            .await
    }
    pub async fn oauth_token(&self, input: TokenRequest) -> OAuthResult<TokenReply> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .token(input)
            .await
    }
    pub async fn oauth_revoke(&self, client: ClientAuthentication, token: &str) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .revoke(client, token)
            .await
    }
    pub async fn oauth_disable_login(&self, login: &str) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .disable_login(login)
            .await
    }
    pub async fn oauth_disable_client(&self, id: &str) -> OAuthResult<()> {
        self.native_oauth
            .as_ref()
            .ok_or(OAuthError::TemporarilyUnavailable)?
            .disable_client(id)
            .await
    }
    fn validate_repository_base(
        &self,
        project: &str,
        base: Option<RepositoryBase>,
    ) -> ControlResult<Option<RepositoryBase>> {
        if let Some(b) = &base {
            validate_repository_ref(&b.repository_url, &b.base_ref)?;
            if b.base_ref.len() > 1024
                || b.base_ref.ends_with('.')
                || b.base_ref.ends_with('/')
                || b.base_ref.starts_with("refs/heads/co-partner/")
            {
                return Err(invalid("base_ref"));
            }
            if self
                .git
                .as_ref()
                .is_none_or(|g| !g.allows_binding(project, &b.repository_url))
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "The deployment does not authorize this repository for this project.",
                ));
            }
        }
        Ok(base)
    }
    pub fn with_trusted_git(mut self, git: Arc<dyn TrustedGit>) -> Self {
        self.git = Some(git);
        self
    }

    pub fn with_trusted_evidence(mut self, manager: Arc<dyn TrustedEvidence>) -> Self {
        self.evidence_manager = Some(manager);
        self
    }
    pub fn with_trusted_delivery(mut self, manager: Arc<dyn TrustedDelivery>) -> Self {
        self.delivery_manager = Some(manager);
        self
    }
    pub fn with_trusted_resources(mut self, manager: Arc<TrustedResourceManager>) -> Self {
        self.resource_manager = Some(manager);
        self
    }
    /// Trusted local deployment bootstrap, never registered as an MCP tool.
    pub async fn provision_local_human(&self, human: LocalHuman) -> ControlResult<()> {
        if !canonical_uuid(&human.id) {
            return Err(invalid("principal_id"));
        }
        bounded_nonempty(&human.issuer, 1024, "issuer")?;
        bounded_nonempty(&human.subject, 1024, "subject")?;
        bounded_nonempty(&human.display_name, 1024, "display_name")?;
        self.store
            .provision_human(
                &human.id,
                &human.issuer,
                &human.subject,
                &human.display_name,
            )
            .await
    }

    /// Trusted local operator provisions an executor identity; no tool can self-provision.
    pub async fn provision_local_executor(&self, executor: LocalExecutor) -> ControlResult<()> {
        if !canonical_uuid(&executor.id) {
            return Err(invalid("principal_id"));
        }
        bounded_nonempty(&executor.issuer, 1024, "issuer")?;
        bounded_nonempty(&executor.subject, 1024, "subject")?;
        bounded_nonempty(&executor.display_name, 1024, "display_name")?;
        self.store
            .provision_executor(
                &executor.id,
                &executor.issuer,
                &executor.subject,
                &executor.display_name,
            )
            .await
    }

    async fn native_owner_required(&self, tx: &mut dyn ControlTransaction) -> ControlResult<bool> {
        Ok(self.native_oauth.as_ref().is_some_and(|n| n.native_only())
            || tx.web_native_initialized().await?)
    }

    // A concurrently demoted native administrator cannot use a previously
    // authenticated admin flag to cross a later serialized domain write.
    // Legacy/federated issuers retain their existing independent authority path.
    async fn current_global_admin(
        &self,
        tx: &mut dyn ControlTransaction,
        actor: &AuthContext,
    ) -> ControlResult<bool> {
        if !actor.global_admin {
            return Ok(false);
        }
        if let Some(native) = self.native_oauth.as_ref() {
            if let Some(current) = tx
                .native_admin_current(&actor.principal_id, &native.profile().issuer)
                .await?
            {
                return Ok(current);
            }
        }
        Ok(true)
    }

    /// Register or revise a preprovisioned executor. Global admin cannot grant themselves project roles.
    pub async fn executor_register(
        &self,
        actor: &AuthContext,
        input: ExecutorRegister,
    ) -> ControlResult<ApiSuccess<PrincipalProfile>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut *tx, actor).await?;
        if !self.current_global_admin(&mut *tx, actor).await?
            || !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global executor registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            None,
            "co_partner_executor_register",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| {
                p.enabled
                    && if p.kind == "HUMAN" {
                        input.engine == HUMAN_REVIEW
                            && p.id != actor.principal_id
                            && input.model_label.is_none()
                    } else {
                        p.kind == "EXECUTOR" && input.engine != HUMAN_REVIEW
                    }
            })
            .ok_or_else(|| invalid("principal_id"))?;
        bounded_nonempty(&input.engine, 256, "engine")?;
        if let Some(label) = &input.model_label {
            bounded_nonempty(label, 256, "model_label")?;
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        if input.capabilities.len() > 100 {
            return Err(limit("capabilities"));
        }
        distinct_labels(&input.capabilities, "capabilities")?;
        let before = tx.executor_profile(&input.principal_id).await?;
        let expected = input
            .expected_revision
            .as_deref()
            .map(|r| positive_integer(r, "expected_revision"))
            .transpose()?;
        let revision = match (&before, expected) {
            (None, None) => 1,
            (None, Some(_)) => return Err(not_found()),
            (Some(prior), Some(r)) if prior.revision == r => {
                r.checked_add(1).ok_or_else(internal)?
            }
            (Some(prior), _) => return Err(conflict(prior.revision)),
        };
        let mut capabilities = input.capabilities.clone();
        capabilities.sort();
        let row = ExecutorProfileRow {
            principal_id: principal.id.clone(),
            engine: input.engine,
            model_label: input.model_label,
            capabilities_json: canonical(&capabilities)?,
            enabled: input.enabled,
            revision,
            updated_at_ms: context.now,
        };
        if let Some(prior) = before {
            // Security-profile changes revoke all potentially affected live attempts,
            // conservatively retaining resource reservations until independent reconciliation.
            if !row.enabled
                || prior.engine != row.engine
                || prior.capabilities_json != row.capabilities_json
            {
                let executions = tx.live_executions(Some(&principal.id), None).await?;
                revoke_executions(&mut *tx, &context, executions).await?;
                invalidate_manual_authorizations(&mut *tx, &context, None, Some(&principal.id))
                    .await?;
            }
            if !tx.replace_executor_profile(&row, prior.revision).await? {
                return Err(conflict(prior.revision));
            }
        } else {
            tx.insert_executor_profile(&row).await?;
        }
        let result = PrincipalProfile {
            principal_id: principal.id.clone(),
            kind: principal.kind,
            display_name: principal.display_name,
            engine: Some(row.engine),
            model_label: row.model_label,
            capabilities,
            enabled: row.enabled,
            revision: row.revision.to_string(),
        };
        let mut event=context.event("","PRINCIPAL",&principal.id,"EXECUTOR_PROFILE_CHANGED",json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        event.project_id = None;
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Replace one project's member roles; safely revoke affected in-flight authorization.
    pub async fn project_member_set(
        &self,
        actor: &AuthContext,
        input: ProjectMemberSet,
    ) -> ControlResult<ApiSuccess<MembershipResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_member_set",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if project.revision != expected {
            return Err(conflict(project.revision));
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| p.enabled || !input.enabled)
            .ok_or_else(|| invalid("principal_id"))?;
        let requested: BTreeSet<String> = input
            .roles
            .iter()
            .map(|r| role_name(*r).to_owned())
            .collect();
        if requested.len() != input.roles.len() || input.enabled && requested.is_empty() {
            return Err(invalid("roles"));
        }
        let strict = self.native_owner_required(&mut *tx).await?;
        let can_login =
            principal.enabled && (!strict || tx.native_login_active(&principal.id).await?);
        if input.enabled
            && requested.contains("OWNER")
            && (principal.kind != "HUMAN" || (strict && !can_login))
        {
            return Err(invalid("roles"));
        }
        let old: BTreeSet<String> = tx
            .roles(&project.id, &principal.id)
            .await?
            .into_iter()
            .collect();
        let new = if input.enabled {
            requested
        } else {
            BTreeSet::new()
        };
        if can_login
            && old.contains("OWNER")
            && !new.contains("OWNER")
            && if strict {
                tx.count_enabled_native_owners(&project.id).await?
            } else {
                tx.count_enabled_owners(&project.id).await?
            } <= 1
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "The last enabled OWNER cannot be removed.",
            ));
        }
        let removed: Vec<_> = old.difference(&new).cloned().collect();
        let added: Vec<_> = new.difference(&old).cloned().collect();
        let live = tx
            .live_executions(Some(&principal.id), Some(&project.id))
            .await?;
        let affected = live
            .into_iter()
            .filter(|e| match e.phase.as_str() {
                "DEVELOP" => !new.contains("DEVELOPER"),
                "VALIDATE" => !new.contains("VALIDATOR"),
                "REVIEW" => !new.contains("REVIEWER"),
                _ => true,
            })
            .collect();
        revoke_executions(&mut *tx, &context, affected).await?;
        tx.set_member_roles(&project.id, &principal.id, &removed, &added, context.now)
            .await?;
        if !removed.is_empty() && principal.kind == "HUMAN" {
            tx.revoke_web_sessions(
                &principal.id,
                &actor.principal_id,
                "WEB_PROJECT_PERMISSION_REVOKED",
                context.now / 1000,
            )
            .await?;
        }
        if removed
            .iter()
            .any(|r| matches!(r.as_str(), "OWNER" | "REVIEWER" | "VERIFIER"))
        {
            invalidate_manual_authorizations(
                &mut *tx,
                &context,
                Some(&project.id),
                Some(&principal.id),
            )
            .await?;
        }
        project.revision = project.revision.checked_add(1).ok_or_else(internal)?;
        project.updated_at_ms = context.now;
        if !tx.replace_project_state(&project, expected).await? {
            return Err(conflict(expected));
        }
        let result = MembershipResult {
            project: project_dto(&project)?,
            membership: Membership {
                principal_id: principal.id.clone(),
                roles: new
                    .iter()
                    .map(|r| role_dto(r))
                    .collect::<ControlResult<_>>()?,
                enabled: input.enabled,
            },
        };
        let event=context.event(&project.id,"PROJECT",&project.id,"PROJECT_MEMBERSHIP_CHANGED",json!({"principal_id":principal.id,"roles":new,"enabled":input.enabled,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Trusted internal schedule: bounded lease expiry sweep. No external resource is released.
    /// Competing processes serialize and re-read expired rows under the write transaction.
    pub async fn reap_expired(&self) -> ControlResult<(usize, usize)> {
        let now = Utc::now().timestamp_millis();
        let after = self
            .reaper_position
            .lock()
            .map_err(|_| internal())?
            .clone()
            .unwrap_or(PagePosition {
                time: i64::MIN,
                id: String::new(),
            });
        let mut read = self.store.begin_read().await?;
        let pending = read.expired_executions(now, &after, 128).await?;
        read.commit().await?;
        *self.reaper_position.lock().map_err(|_| internal())? = if pending.len() == 128 {
            pending.last().map(|r| PagePosition {
                time: r.lease_expires_at_ms,
                id: r.id.clone(),
            })
        } else {
            None
        };
        let mut expired = 0;
        let mut deferred = 0;
        for observed in pending {
            // Per-row transaction isolates malformed facts; later rows and pages keep being checked.
            // Any inconsistency rolls back and retains its resources, never grants a replacement.
            let result: ControlResult<bool> = async {
                let actor = AuthContext {
                    principal_id: LEASE_REAPER_PRINCIPAL.into(),
                    global_admin: false,
                    request_id: new_id(),
                    web_session_id: None,
                };
                let mut tx = self.store.begin_write().await?;
                if !tx
                    .principal(LEASE_REAPER_PRINCIPAL)
                    .await?
                    .is_some_and(|p| p.enabled && p.kind == "SYSTEM")
                {
                    return Err(internal());
                }
                let context = WriteContext::new(
                    &actor,
                    None,
                    "internal_lease_reaper",
                    "internal-reaper",
                    &json!({}),
                )?;
                let Some(ex) = tx.execution_row(&observed.project_id, &observed.id).await? else {
                    return Err(internal());
                };
                if matches!(ex.state.as_str(), "LEASED" | "RUNNING")
                    && ex.lease_expires_at_ms <= context.now
                {
                    expire_live_execution(&mut *tx, &context, &ex).await?;
                    tx.commit().await?;
                    Ok(true)
                } else {
                    tx.commit().await?;
                    Ok(false)
                }
            }
            .await;
            match result {
                Ok(true) => expired += 1,
                Ok(false) => {}
                Err(_) => deferred += 1,
            }
        }
        if let Some(git) = &self.git {
            let mut read = self.store.begin_read().await?;
            let rows = read
                .workspace_retirements(Utc::now().timestamp_millis())
                .await?;
            read.commit().await?;
            for (proj, id) in rows {
                // Global lock order: persisted write authority -> repository mutex ->
                // cross-process directory lock. Never acquire SQLite while a Git
                // lock is held. Revalidate stale scan rows under the write txn;
                // another process cannot prepare or reclassify this worktree.
                let mut t = self.store.begin_write().await?;
                let Some((url, work_ref, attempts)) = t
                    .workspace_retirement(&proj, &id, Utc::now().timestamp_millis())
                    .await?
                else {
                    t.commit().await?;
                    continue;
                };
                let result = git.retire_workspace(&proj, &url, &work_ref).await;
                match result {
                    Ok(()) => t.workspace_phase(&proj, &id, "RETIRED", None).await?,
                    Err(e) if e.retryable => {
                        // Backoff starts at the actual failed attempt, not the
                        // potentially old timestamp of the initial expiry sweep.
                        t.workspace_cleanup_defer(
                            &proj,
                            &id,
                            attempts,
                            Utc::now().timestamp_millis(),
                        )
                        .await?
                    }
                    Err(_) => t.workspace_phase(&proj, &id, "RETAINED", None).await?,
                }
                t.commit().await?;
            }
        }
        Ok((expired, deferred))
    }
    /// Resolve only a preprovisioned authenticated issuer/subject; no token or caller-supplied UUID is stored.
    pub async fn authenticate_remote_subject(
        &self,
        issuer: &str,
        subject: &str,
        admin_scope: bool,
    ) -> ControlResult<AuthContext> {
        let mut tx = self.store.begin_read().await?;
        let p = tx
            .principal_by_subject(issuer, subject)
            .await?
            .filter(|p| p.enabled && matches!(p.kind.as_str(), "HUMAN" | "EXECUTOR"))
            .ok_or_else(|| {
                error(
                    ErrorCode::AuthenticationRequired,
                    "Unknown or disabled OAuth subject.",
                )
            })?;
        let actor = AuthContext {
            principal_id: p.id,
            global_admin: admin_scope && p.kind == "HUMAN",
            request_id: new_id(),
            web_session_id: None,
        };
        tx.commit().await?;
        Ok(actor)
    }
    /// Verify a locally supplied, already-provisioned principal before accepting protocol traffic.
    pub async fn check_local_identity(&self, actor: &AuthContext) -> ControlResult<()> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut *tx, actor).await?;
        if actor.principal_id == LEASE_REAPER_PRINCIPAL {
            return Err(error(
                ErrorCode::Forbidden,
                "Internal schedule identity is not an MCP caller.",
            ));
        }
        if actor.global_admin
            && !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global administrator profile requires a human principal.",
            ));
        }
        tx.commit().await
    }

    /// Register a new project, policy v1 and its owner atomically.
    pub async fn project_register(
        &self,
        actor: &AuthContext,
        input: ProjectRegister,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut *tx, actor).await?;
        if !self.current_global_admin(&mut *tx, actor).await?
            || !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global project registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(actor, None, REGISTER, &input.idempotency_key, &input)?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let owner = tx
            .principal(&input.owner_principal_id)
            .await?
            .filter(|p| p.enabled && p.kind == "HUMAN")
            .ok_or_else(|| {
                error(
                    ErrorCode::InvalidArgument,
                    "The project owner must be an enabled preprovisioned human.",
                )
            })?;
        if self.native_owner_required(&mut *tx).await? {
            if !tx.native_login_active(&owner.id).await? {
                return Err(invalid("owner_principal_id"));
            }
            if self
                .git
                .as_ref()
                .is_none_or(|g| !g.trusted_repositories().contains(&input.repository_url))
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Select a repository already registered by the deployment operator.",
                ));
            }
        }
        if !canonical_uuid(&owner.id) {
            return Err(invalid("owner_principal_id"));
        }
        let result = register_project_rows(&mut *tx, actor, &input, new_id(), context.now).await?;
        let row = &result.project;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_REGISTERED",
            json!({"policy_version":"1"}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Return a project only to its presently authorized members, even for a global administrator.
    pub async fn project_get(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<ProjectDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, project, &[]).await?;
        let row = tx.project(project).await?.ok_or_else(not_found)?;
        let policy = tx
            .policy(project, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let facts = tx.summary(project).await?;
        let result = ProjectDetails {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
            status_summary: summary_dto(facts)?,
        };
        tx.commit().await?;
        Ok(result)
    }

    /// Append an immutable policy version, without modifying frozen run snapshots.
    pub async fn project_policy_update(
        &self,
        actor: &AuthContext,
        input: ProjectPolicyUpdate,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_policy_update",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        validate_policy(&input.policy)?;
        let previous = tx
            .policy(&row.id, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let old = policy_dto(&previous)?.policy;
        // A frozen quality policy is immutable, but removal of currently allowed security
        // scope cannot remain effective on a live attempt. Conservatively revoke when
        // an engine/capability/path rule is removed or the required resource set changes.
        if old
            .allowed_engines
            .iter()
            .any(|v| !input.policy.allowed_engines.contains(v))
            || old
                .allowed_capabilities
                .iter()
                .any(|v| !input.policy.allowed_capabilities.contains(v))
            || old
                .allowed_paths
                .iter()
                .any(|v| !input.policy.allowed_paths.contains(v))
            || old.resource_policy != input.policy.resource_policy
        {
            let live = tx.live_executions(None, Some(&row.id)).await?;
            revoke_executions(&mut *tx, &context, live).await?;
        }
        if old != input.policy {
            invalidate_manual_authorizations(&mut *tx, &context, Some(&row.id), None).await?;
        }
        let policy_json = canonical(&input.policy)?;
        row.policy_version = row.policy_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let policy = PolicyRow {
            project_id: row.id.clone(),
            version: row.policy_version,
            digest: digest(policy_json.as_bytes()),
            policy_json,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        tx.insert_policy(&policy).await?;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = ProjectResult {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
        };
        let event=context.event(&row.id,"PROJECT",&row.id,"PROJECT_POLICY_UPDATED",json!({"policy_version":row.policy_version.to_string(),"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    pub async fn web_project_rename(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::web_admin::ProjectRename,
    ) -> ControlResult<ApiSuccess<Project>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.name, 1024, "name")?;
        let cx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "web_project_rename",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut p = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if p.revision != expected
            || !tx
                .web_project_rename(&p.id, &input.name, expected, cx.now)
                .await?
        {
            return Err(conflict(p.revision));
        }
        p.name = input.name;
        p.revision += 1;
        p.updated_at_ms = cx.now;
        let result = project_dto(&p)?;
        let event = cx.event(
            &p.id,
            "PROJECT",
            &p.id,
            "PROJECT_RENAMED",
            json!({"revision":p.revision.to_string()}),
        );
        let response = cx.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn web_requirement_archive(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::web_admin::ArchiveRequirement,
    ) -> ControlResult<ApiSuccess<Value>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let cx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "web_requirement_archive",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if tx
            .latest_run(&row.project_id, &row.id, None)
            .await?
            .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Cancel and independently reconcile the active Run before archiving.",
            ));
        }
        if !tx
            .web_requirement_archive(
                &row.project_id,
                &row.id,
                &actor.principal_id,
                input.archived,
                expected,
                cx.now,
            )
            .await?
        {
            return Err(conflict(expected));
        }
        let event = cx.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            if input.archived {
                "REQUIREMENT_ARCHIVED"
            } else {
                "REQUIREMENT_RESTORED"
            },
            json!({"revision":(expected+1).to_string(),"reason":audit_reason(&input.reason)}),
        );
        let response = cx
            .finish(
                &mut *tx,
                json!({"id":row.id,"archived":input.archived,"revision":(expected+1).to_string()}),
                event,
            )
            .await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn web_disable_principal(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::web_admin::DisablePrincipal,
    ) -> ControlResult<ApiSuccess<Value>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut *tx, actor).await?;
        if !actor.global_admin
            || actor.principal_id == input.principal_id
            || !canonical_uuid(&input.principal_id)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Only another authorized human administrator may disable an identity.",
            ));
        }
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let cx = WriteContext::new(
            actor,
            None,
            "web_disable_principal",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        if !tx
            .web_principal_disable_allowed(&actor.principal_id, &input.principal_id)
            .await?
        {
            return Err(error(ErrorCode::Forbidden,"The identity cannot be disabled; preserve the last enabled administrator and project OWNER."));
        }
        let live = tx.live_executions(Some(&input.principal_id), None).await?;
        revoke_executions(&mut *tx, &cx, live).await?;
        invalidate_manual_authorizations(&mut *tx, &cx, None, Some(&input.principal_id)).await?;
        tx.revoke_web_sessions(
            &input.principal_id,
            &actor.principal_id,
            "WEB_PRINCIPAL_DISABLED",
            cx.now / 1000,
        )
        .await?;
        if !tx
            .web_principal_disable(&input.principal_id, cx.now)
            .await?
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Identity already inactive.",
            ));
        }
        let mut event = cx.event(
            "",
            "PRINCIPAL",
            &input.principal_id,
            "PRINCIPAL_DISABLED",
            json!({"reason":audit_reason(&input.reason)}),
        );
        event.project_id = None;
        let response = cx
            .finish(
                &mut *tx,
                json!({"id":input.principal_id,"enabled":false}),
                event,
            )
            .await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Disable new scheduling/delivery eligibility without directly changing existing leases.
    pub async fn project_set_enabled(
        &self,
        actor: &AuthContext,
        input: ProjectSetEnabled,
    ) -> ControlResult<ApiSuccess<Project>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_set_enabled",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if !input.enabled {
            invalidate_manual_authorizations(&mut *tx, &context, Some(&row.id), None).await?;
        }
        row.enabled = input.enabled;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = project_dto(&row)?;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_ENABLED_CHANGED",
            json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Create a draft and its immutable first content version.
    pub async fn requirement_create(
        &self,
        actor: &AuthContext,
        input: RequirementCreate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            CREATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if let Some(reference) = &input.external_ref {
            bounded_nonempty(reference, 512, "external_ref")?;
        }
        let mut content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            input.priority.unwrap_or(50),
        )?;
        let base = if input.repository_base.is_none()
            && self
                .git
                .as_ref()
                .is_some_and(|g| g.manages_project(&input.project_id))
        {
            let pr = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
            Some(RepositoryBase {
                repository_url: pr.repository_url,
                base_ref: pr.target_ref,
            })
        } else {
            input.repository_base
        };
        content.base = self.validate_repository_base(&input.project_id, base)?;
        let row = RequirementRow {
            id: new_id(),
            project_id: input.project_id.clone(),
            external_ref: input.external_ref,
            head_version: 1,
            revision: 1,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
            updated_at_ms: context.now,
        };
        let version = content.record(&row, 1, &actor.principal_id, context.now)?;
        let result = requirement_result(&row, &version, &version, None, None)?;
        tx.insert_requirement(&row).await?;
        tx.insert_version(&version).await?;
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_CREATED",
            json!({"version":"1","revision":"1"}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Atomically CAS the head and append a new version, provided no run is nonterminal.
    pub async fn requirement_update(
        &self,
        actor: &AuthContext,
        input: RequirementUpdate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            UPDATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        if tx.requirement_archived(&row.project_id, &row.id).await? {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Restore the archived requirement before editing.",
            ));
        }
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if tx
            .latest_run(&row.project_id, &row.id, None)
            .await?
            .is_some_and(|run| matches!(run.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run freezes this requirement.",
            ));
        }
        let prior = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let old_criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&prior.acceptance_json).map_err(|_| internal())?;
        stable_criteria(&old_criteria, &input.acceptance_criteria)?;
        let priority = input
            .priority
            .unwrap_or(u8::try_from(prior.priority).map_err(|_| internal())?);
        let mut content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            priority,
        )?;
        content.base = self.validate_repository_base(
            &input.project_id,
            input
                .repository_base
                .or(decode_repo(&prior.repository_base_json)?),
        )?;
        row.head_version = row.head_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let version = content.record(&row, row.head_version, &actor.principal_id, context.now)?;
        tx.insert_version(&version).await?;
        if !tx.replace_requirement_head(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = requirement_result(&row, &version, &version, None, None)?;
        // Avoid copying arbitrary user-written reason/description into audit event payload.
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_UPDATED",
            json!({"version":row.head_version.to_string(),"revision":row.revision.to_string()}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Freeze current requirement, policy and a validated full DAG in exactly one transaction.
    pub async fn requirement_activate(
        &self,
        actor: &AuthContext,
        input: RequirementActivate,
    ) -> ControlResult<ApiSuccess<ActivationResult>> {
        // Observe trusted local Git outside the write transaction, after initial authorization.
        // A committed replay keeps its original proof/envelope even if the local ref later moves.
        let proof = if let Some(git) = &self.git {
            let mut pre = self.store.begin_read().await?;
            authorize(&mut *pre, actor, &input.project_id, &["OWNER"]).await?;
            key(&input.idempotency_key)?;
            let context = WriteContext::new(
                actor,
                Some(&input.project_id),
                "co_partner_requirement_activate",
                &input.idempotency_key,
                &input,
            )?;
            if let Some(result) = context.replay(&mut *pre).await? {
                pre.commit().await?;
                return Ok(result);
            }
            let p = pre
                .project(&input.project_id)
                .await?
                .ok_or_else(not_found)?;
            if !p.enabled {
                return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
            }
            let v = pre
                .version(
                    &input.project_id,
                    &input.requirement_id,
                    positive_integer(&input.version, "version")?,
                )
                .await?
                .ok_or_else(not_found)?;
            let b = self.validate_repository_base(
                &input.project_id,
                decode_repo(&v.repository_base_json)?,
            )?;
            if self.native_owner_required(&mut *pre).await? && b.is_none() {
                return Err(error(ErrorCode::Forbidden,"The deployment operator must bind this new project UUID to a trusted repository, and the requirement must select its base branch before activation."));
            }
            let p = scoped_project(p, &v.repository_base_json)?;
            pre.commit().await?;
            let verified = git
                .verify_base(&p.repository_url, &p.target_ref, &input.base_sha)
                .await?;
            validate_base_proof(&input.base_sha, &verified)?;
            if b.is_some() && verified.target_sha != input.base_sha {
                return Err(error(
                    ErrorCode::RevisionConflict,
                    "Base branch advanced; review and reselect the exact tip.",
                ));
            }
            Some(verified)
        } else {
            None
        };
        let mut tx = self.store.begin_write().await?;
        // Explicit EDITOR activation delegation is not in the current deployed policy model.
        // Until such a delegation exists, only an OWNER can authorize activation.
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_activate",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if !project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        let mut requirement = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        if tx
            .requirement_archived(&requirement.project_id, &requirement.id)
            .await?
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Restore the archived requirement before activation.",
            ));
        }
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if requirement.revision != expected {
            return Err(conflict(requirement.revision));
        }
        let version = positive_integer(&input.version, "version")?;
        if version != requirement.head_version {
            return Err(error(
                ErrorCode::PlanFrozen,
                "Only the current version can be activated.",
            ));
        }
        let previous = tx
            .latest_run(&input.project_id, &input.requirement_id, None)
            .await?;
        if previous
            .as_ref()
            .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run already exists.",
            ));
        }
        if let Some(source) = input.rerun_from.as_ref() {
            if !previous.as_ref().is_some_and(|r| &r.id == source) {
                return Err(invalid("rerun_from"));
            }
        } else if previous
            .as_ref()
            .is_some_and(|r| r.requirement_version == version)
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Explicit rerun source is required.",
            ));
        }
        if !(matches!(input.base_sha.len(), 40 | 64)
            && input
                .base_sha
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        {
            return Err(invalid("base_sha"));
        }
        let content = tx
            .version(&project.id, &requirement.id, version)
            .await?
            .ok_or_else(internal)?;
        if self.native_owner_required(&mut *tx).await? && content.repository_base_json.is_none() {
            return Err(error(
                ErrorCode::Forbidden,
                "Select an operator-authorized repository and base branch before activation.",
            ));
        }
        if content.repository_base_json.is_some() && proof.is_none() {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Selected repository unavailable.",
            ));
        }
        let policy_record = tx
            .policy(&project.id, project.policy_version)
            .await?
            .ok_or_else(internal)?;
        let policy = policy_dto(&policy_record)?.policy;
        let criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&content.acceptance_json).map_err(|_| internal())?;
        if content.body_markdown.trim().is_empty()
            || criteria.is_empty()
            || criteria.iter().any(|c| c.text.trim().is_empty())
        {
            return Err(error(
                ErrorCode::PlanInvalid,
                "Activation requires complete content and acceptance criteria.",
            ));
        }
        let plan = input.plan.unwrap_or_else(|| PlanInput {
            delivery_key: "main".into(),
            items: vec![PlanItemInput {
                key: "main".into(),
                title: content.title.clone(),
                instructions: "Implement, validate and integrate the complete frozen requirement version and its acceptance criteria, supplied separately in the assignment.".into(),
                criterion_ids: criteria.iter().map(|c| c.id.clone()).collect(),
                depends_on: vec![],
                required_capabilities: Vec::new(),
                phase_required_capabilities: None,
                allowed_paths: policy.allowed_paths.clone(),
                resource_keys: policy.resource_policy.exclusive_keys.clone(),
            }],
        });
        validate_plan(&plan, &criteria, &policy)?;
        let ids: BTreeMap<String, String> = plan
            .items
            .iter()
            .map(|i| (i.key.clone(), new_id()))
            .collect();
        let run = RunRow {
            repository_base_json: content.repository_base_json.clone(),
            id: new_id(),
            project_id: project.id.clone(),
            requirement_id: requirement.id.clone(),
            requirement_version: version,
            policy_version: project.policy_version,
            run_no: previous
                .as_ref()
                .map_or(Some(1), |r| r.run_no.checked_add(1))
                .ok_or_else(internal)?,
            base_sha: input.base_sha,
            delivery_item_id: ids[&plan.delivery_key].clone(),
            state: "ACTIVE".into(),
            revision: 1,
            created_at_ms: context.now,
            ended_at_ms: None,
            has_execution: false,
            base_verified: proof.is_some(),
            policy_digest: policy_record.digest,
        };
        let resources: Vec<String> = policy
            .resource_policy
            .exclusive_keys
            .iter()
            .map(|key| canonical_resource(&project.id, key))
            .collect::<ControlResult<_>>()?;
        let mut items = Vec::with_capacity(plan.items.len());
        for item in plan.items {
            items.push(WorkItem {
                id: ids[&item.key].clone(),
                project_id: project.id.clone(),
                run_id: run.id.clone(),
                role: if item.key == plan.delivery_key {
                    WorkRole::Anchor
                } else {
                    WorkRole::Change
                },
                plan_key: item.key,
                title: item.title,
                instructions: item.instructions,
                criterion_ids: item.criterion_ids,
                dependency_ids: item.depends_on.iter().map(|key| ids[key].clone()).collect(),
                allowed_paths: item.allowed_paths,
                required_capabilities: item.required_capabilities,
                phase_required_capabilities: item.phase_required_capabilities,
                resource_keys: resources.clone(),
                phase: WorkPhase::Develop,
                state: WorkState::Queued,
                blocked_reason: None,
                paused_from: None,
                priority: u8::try_from(content.priority).map_err(|_| internal())?,
                attempt_counts: BTreeMap::from([
                    ("DEVELOP".into(), 0),
                    ("VALIDATE".into(), 0),
                    ("REVIEW".into(), 0),
                ]),
                candidate_sha: None,
                candidate_epoch: "0".into(),
                revision: "1".into(),
                available_at: dt(context.now)?,
                active_execution_id: None,
            });
        }
        tx.insert_run(&run, &actor.principal_id, input.rerun_from.as_deref())
            .await?;
        if let Some(proof) = proof.as_ref() {
            tx.record_run_base_proof(
                &run.project_id,
                &run.id,
                &proof.base_sha,
                &proof.target_sha,
                context.now,
            )
            .await?;
        }
        for item in &items {
            tx.insert_plan_item(item, context.now).await?;
        }
        for item in &items {
            for predecessor in &item.dependency_ids {
                tx.insert_plan_dependency(&project.id, &run.id, &item.id, predecessor)
                    .await?;
            }
        }
        requirement.revision = requirement.revision.checked_add(1).ok_or_else(internal)?;
        requirement.updated_at_ms = context.now;
        if !tx.replace_requirement_head(&requirement, expected).await? {
            return Err(conflict(expected));
        }
        let snapshot =
            requirement_result(&requirement, &content, &content, Some(&run), Some(&run))?;
        let result = ActivationResult {
            requirement: snapshot.requirement,
            run: run_dto(&run)?,
            work_items: items,
        };
        let event=context.event(&project.id,"RUN",&run.id,"REQUIREMENT_ACTIVATED",json!({"requirement_id":requirement.id,"version":version.to_string(),"policy_version":project.policy_version.to_string(),"base_sha_verification":if run.base_verified{"VERIFIED"}else{"UNVERIFIED"},"observed_target_sha":proof.as_ref().map(|p|&p.target_sha),"work_item_count":result.work_items.len()}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Real atomic claim for the currently implemented DEVELOP phase.
    /// No execution authorization is emitted without a fresh trusted Git observation.
    pub async fn work_item_claim(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        let project = input.project_id.clone();
        let mut result = self.claim_lease(actor, input).await?;
        let spec = match &result.result {
            ClaimResult::Claimed { assignment, .. } if assignment.run.repository_base.is_some() => {
                Some(assignment.workspace_spec.clone())
            }
            _ => None,
        };
        if let Some(s) = spec {
            let git = self.git.as_ref().ok_or_else(internal)?;
            // Never create a late orphan after cancellation/reconciliation and
            // retirement. Acquire the persistent write authority before Git's
            // repo/host locks and check the actual fence both before and after
            // preparing. Any cancelled/expired/failed preparation stays PENDING
            // for the same independently authorized retirement path. A replay
            // must not remove a tree another legitimate caller already received.
            let mut tx = self.store.begin_write().await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut *tx,
                actor,
                &project,
                &result,
            )
            .await?;
            let path = git.prepare_workspace(&project, &s).await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut *tx,
                actor,
                &project,
                &result,
            )
            .await?;
            if let ClaimResult::Claimed { assignment, .. } = &result.result {
                tx.workspace_phase(&project, &assignment.execution.id, "ACTIVE", Some(&path))
                    .await?;
            }
            tx.commit().await?;
            if let ClaimResult::Claimed { assignment, .. } = &mut result.result {
                assignment.workspace_spec.worktree_path = Some(path);
            }
        }
        Ok(result)
    }
    async fn claim_lease(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        let project_id = &input.project_id;
        let mut pre = self.store.begin_read().await?;
        let profile = claim_profile(&mut *pre, actor, project_id).await?;
        key(&input.idempotency_key)?;
        let pre_context = WriteContext::new(
            actor,
            Some(project_id),
            "co_partner_work_item_claim",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = pre_context.replay(&mut *pre).await? {
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut *pre,
                actor,
                project_id,
                &result,
            )
            .await?;
            pre.commit().await?;
            return self.reverify_claim_replay(actor, project_id, result).await;
        }
        let project = pre.project(project_id).await?.ok_or_else(not_found)?;
        if !project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        validate_claim_input(&input, &profile)?;
        if let Some(id) = &input.work_item_id {
            if pre.work_row(project_id, id).await?.is_none() {
                return Err(not_found());
            }
        }
        let roles = pre.roles(project_id, &actor.principal_id).await?;
        pre.commit().await?;
        let mut observed = None;
        let mut proof = None;
        let mut review_authority = None;
        let mut observed_candidate_proof = None;
        let mut scan_continues = false;
        let scan_key=digest(canonical(&json!({"project":project_id,"actor":actor.principal_id,"phase":input.phase,"capabilities":input.capabilities}))?.as_bytes());
        if let Some(git) = &self.git {
            let mut after = if input.work_item_id.is_none() {
                self.scan_positions
                    .lock()
                    .map_err(|_| internal())?
                    .get(&scan_key)
                    .cloned()
            } else {
                None
            };
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(25);
            let phase_filter = input.phase.map(phase_name);
            'scan: loop {
                if tokio::time::Instant::now() >= deadline {
                    scan_continues = true;
                    break;
                }
                let mut page_tx = self.store.begin_read().await?;
                let profile = claim_profile(&mut *page_tx, actor, project_id).await?;
                let current_project = page_tx.project(project_id).await?.ok_or_else(not_found)?;
                let current = policy_dto(
                    &page_tx
                        .policy(project_id, current_project.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let candidates = page_tx
                    .claim_candidates(
                        project_id,
                        input.work_item_id.as_deref(),
                        phase_filter,
                        Utc::now().timestamp_millis(),
                        after.as_ref(),
                    )
                    .await?;
                let page_count = candidates.len();
                let tail = candidates.last().map(claim_position);
                let mut qualified = Vec::new();
                for candidate in candidates {
                    if !roles
                        .iter()
                        .any(|r| Some(r.as_str()) == phase_role(&candidate.phase))
                    {
                        continue;
                    }
                    let run = page_tx
                        .run_by_id(project_id, &candidate.run_id)
                        .await?
                        .ok_or_else(internal)?;
                    let project = scoped_project(project.clone(), &run.repository_base_json)?;
                    if run.repository_base_json.is_some()
                        && self
                            .git
                            .as_ref()
                            .is_none_or(|g| !g.allows_binding(project_id, &project.repository_url))
                    {
                        continue;
                    }
                    let frozen = policy_dto(
                        &page_tx
                            .policy(project_id, run.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    let Some(resources) = claim_security(
                        self.resource_manager.as_deref(),
                        &candidate,
                        &profile,
                        &frozen,
                        &current,
                        &input,
                    )?
                    else {
                        continue;
                    };
                    let attempts = page_tx.attempt_facts(project_id, &candidate.id).await?;
                    if candidate.phase == "DEVELOP"
                        && attempts.iter().any(|(p, _, _)| p == "DEVELOP")
                        && !(candidate.candidate_epoch > 0
                            && candidate.block_reason.as_deref() == Some("FIX_REQUIRED")
                            || candidate.block_reason.as_deref() == Some("RETRY_AUTHORIZED"))
                    {
                        continue;
                    }
                    let source = if candidate.phase == "DEVELOP" && candidate.candidate_epoch == 0 {
                        None
                    } else if candidate.candidate_epoch > 0 {
                        let Some(source) = page_tx
                            .candidate_source(project_id, &candidate.id, candidate.candidate_epoch)
                            .await?
                        else {
                            continue;
                        };
                        if candidate.candidate_sha.as_ref() != Some(&source.sha) {
                            continue;
                        }
                        Some(source)
                    } else {
                        continue;
                    };
                    if candidate.phase == "REVIEW"
                        && (page_tx
                            .contributor_ids(project_id, &run.id, &candidate.id)
                            .await?
                            .contains(&actor.principal_id))
                    {
                        continue;
                    }
                    let deps = page_tx
                        .dependency_outputs(project_id, &run.id, &candidate.id)
                        .await?;
                    if deps
                        .iter()
                        .any(|(_, sha, state)| state != "DONE" || sha.is_none())
                    {
                        continue;
                    }
                    let deps: Vec<String> =
                        deps.into_iter().filter_map(|(_, sha, _)| sha).collect();
                    let mut busy = false;
                    for resource in resources {
                        if page_tx.resource_occupied(&resource).await? {
                            busy = true;
                            break;
                        }
                    }
                    if !busy {
                        qualified.push((candidate, run, source, deps, frozen, project));
                    }
                }
                page_tx.commit().await?;
                for (candidate, run, source, deps, frozen, project) in qualified {
                    let position = claim_position(&candidate);
                    let check = tokio::time::timeout_at(deadline, async {
                        let base = git
                            .verify_base(
                                &project.repository_url,
                                &project.target_ref,
                                &run.base_sha,
                            )
                            .await?;
                        validate_base_proof(&run.base_sha, &base)?;
                        let candidate_proof = if let Some(s) = &source {
                            let verified = git
                                .verify_candidate(
                                    &project.repository_url,
                                    &project.target_ref,
                                    &run.base_sha,
                                    &s.work_ref,
                                    &s.sha,
                                    &deps,
                                )
                                .await?;
                            if verified.base_sha != run.base_sha
                                || verified.candidate_sha != s.sha
                                || verified.work_ref != s.work_ref
                                || verified.dependency_shas != deps
                            {
                                return Err(error(
                                    ErrorCode::EvidenceUnverified,
                                    "Candidate proof mismatch.",
                                ));
                            }
                            Some(verified)
                        } else {
                            None
                        };
                        let authority = if candidate.phase == "REVIEW" {
                            Some(
                                self.refresh_authority(actor, &project, &candidate, &frozen)
                                    .await?,
                            )
                        } else {
                            None
                        };
                        if candidate.phase == "REVIEW" {
                            let mut check = self.store.begin_read().await?;
                            if check
                                .reviewer_already_approved(
                                    project_id,
                                    &candidate.id,
                                    candidate.candidate_epoch,
                                    &actor.principal_id,
                                )
                                .await?
                            {
                                check.commit().await?;
                                return Ok::<_, ControlError>(None);
                            }
                            check.commit().await?;
                        }
                        Ok::<_, ControlError>(Some((base, authority, candidate_proof)))
                    })
                    .await;
                    match check {
                        Ok(Ok(Some((p, authority, candidate_proof)))) => {
                            observed = Some((candidate, run, source, deps));
                            proof = Some(p);
                            review_authority = authority;
                            observed_candidate_proof = candidate_proof;
                            break 'scan;
                        }
                        Ok(Ok(None)) => {
                            after = Some(position);
                            continue;
                        }
                        Ok(Err(e)) if input.work_item_id.is_some() => return Err(e),
                        Ok(Err(_)) => {
                            after = Some(position);
                            continue;
                        }
                        Err(_) => {
                            scan_continues = true;
                            after = Some(position);
                            break 'scan;
                        }
                    }
                }
                after = tail;
                if page_count < 100 {
                    break;
                }
            }
            if input.work_item_id.is_none() {
                let mut scans = self.scan_positions.lock().map_err(|_| internal())?;
                if scan_continues {
                    if let Some(position) = after {
                        if scans.len() >= 256 {
                            scans.clear();
                        }
                        scans.insert(scan_key.clone(), position);
                    }
                } else {
                    scans.remove(&scan_key);
                }
            }
        }
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut *tx, actor, project_id).await?;
        let context = WriteContext::new(
            actor,
            Some(project_id),
            "co_partner_work_item_claim",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut *tx,
                actor,
                project_id,
                &result,
            )
            .await?;
            tx.commit().await?;
            return self.reverify_claim_replay(actor, project_id, result).await;
        }
        let current_project = tx.project(project_id).await?.ok_or_else(not_found)?;
        if !current_project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        validate_claim_input(&input, &profile)?;
        let roles = tx.roles(project_id, &actor.principal_id).await?;
        let (Some((observed_item, observed_run, observed_source, observed_deps)), Some(proof)) =
            (observed, proof)
        else {
            return finish_no_work(
                tx,
                &context,
                project_id,
                if self.git.is_none() {
                    "BASE_UNVERIFIED"
                } else if scan_continues {
                    "SCAN_CONTINUE"
                } else {
                    "NO_ELIGIBLE_WORK"
                },
            )
            .await;
        };
        if !roles
            .iter()
            .any(|r| Some(r.as_str()) == phase_role(&observed_item.phase))
        {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        }
        let selected_id = observed_item.id.clone();
        if current_project.repository_url != project.repository_url
            || current_project.target_ref != project.target_ref
        {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Repository changed during verification.",
            ));
        }
        let current_project = scoped_project(current_project, &observed_run.repository_base_json)?;
        let mut candidates = tx
            .claim_candidates(
                project_id,
                Some(&selected_id),
                Some(&observed_item.phase),
                context.now,
                None,
            )
            .await?;
        let Some(mut item) = candidates.pop() else {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        };
        let mut run = tx
            .run_by_id(project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        if run.id != observed_run.id
            || run.base_sha != observed_run.base_sha
            || run.state != "ACTIVE"
            || item.candidate_epoch != observed_item.candidate_epoch
            || item.candidate_sha != observed_item.candidate_sha
            || item.phase != observed_item.phase
        {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        }
        if item.phase == "REVIEW"
            && (tx
                .contributor_ids(project_id, &run.id, &item.id)
                .await?
                .contains(&actor.principal_id))
        {
            return Err(error(
                ErrorCode::ReviewIndependenceRequired,
                "Reviewer cannot be a contributor or already approving reviewer.",
            ));
        }
        let current_source = if item.candidate_epoch > 0 {
            tx.candidate_source(project_id, &item.id, item.candidate_epoch)
                .await?
        } else {
            None
        };
        if current_source != observed_source {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Candidate changed during verification.",
            ));
        }
        let frozen = tx
            .policy(project_id, run.policy_version)
            .await?
            .ok_or_else(internal)?;
        let current = tx
            .policy(project_id, current_project.policy_version)
            .await?
            .ok_or_else(internal)?;
        let frozen_policy = policy_dto(&frozen)?;
        let current_policy = policy_dto(&current)?.policy;
        if let Some(candidate) = observed_candidate_proof.as_ref() {
            validate_candidate_paths(&item, &current_policy, candidate)?;
        }
        if item.phase == "REVIEW" {
            let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
            let rows = tx
                .candidate_evidence(project_id, &item.id, item.candidate_epoch, sha)
                .await?;
            let Some(authority) = review_authority.as_ref() else {
                return finish_no_work(tx, &context, project_id, "EVIDENCE_REQUIRED").await;
            };
            let heads = tx
                .provider_heads(project_id, &item.id, item.candidate_epoch, sha)
                .await?;
            if evidence_gate(&rows, &frozen_policy.policy, authority, &heads).is_err() {
                return finish_no_work(tx, &context, project_id, "EVIDENCE_REQUIRED").await;
            }
            if tx
                .reviewer_already_approved(
                    project_id,
                    &item.id,
                    item.candidate_epoch,
                    &actor.principal_id,
                )
                .await?
            {
                return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
            }
        }

        let Some(resources) = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen_policy.policy,
            &current_policy,
            &input,
        )?
        else {
            return finish_no_work(tx, &context, project_id, "SECURITY_POLICY").await;
        };
        let max_parallel = frozen_policy
            .policy
            .max_parallel_executions
            .min(current_policy.max_parallel_executions);
        if tx.live_count(project_id).await? >= i64::from(max_parallel) {
            return finish_no_work(tx, &context, project_id, "PARALLEL_LIMIT").await;
        }
        for resource in &resources {
            if tx.resource_occupied(resource).await? {
                return finish_no_work(tx, &context, project_id, "RESOURCE_BUSY").await;
            }
        }
        let facts = tx.attempt_facts(project_id, &item.id).await?;
        let mut counts = BTreeMap::from([
            ("DEVELOP".into(), 0_u64),
            ("VALIDATE".into(), 0),
            ("REVIEW".into(), 0),
        ]);
        let mut failures = 0_i64;
        for (phase, state, count) in facts {
            *counts.entry(phase).or_default() += u64::try_from(count).map_err(|_| internal())?;
            if matches!(state.as_str(), "FAILED" | "ABORTED" | "EXPIRED" | "REVOKED") {
                failures += count;
            }
        }
        let previous = i64::try_from(counts[&item.phase]).map_err(|_| internal())?;
        if previous
            >= i64::from(
                frozen_policy
                    .policy
                    .max_attempts_per_phase
                    .min(current_policy.max_attempts_per_phase),
            )
            || failures
                >= i64::from(
                    frozen_policy
                        .policy
                        .max_failed_attempts_per_item
                        .min(current_policy.max_failed_attempts_per_item),
                )
        {
            let mut blocked = item.clone();
            blocked.state = "BLOCKED".into();
            blocked.block_reason = Some("ATTEMPT_LIMIT_REACHED".into());
            blocked.revision += 1;
            if !tx
                .set_work_control(&blocked, item.revision, context.now, None)
                .await?
            {
                return Err(conflict(item.revision));
            }
            tx.insert_event(&context.event(
                project_id,
                "WORK_ITEM",
                &item.id,
                "ATTEMPT_LIMIT_REACHED",
                json!({"phase":item.phase}),
            ))
            .await?;
            return finish_no_work(tx, &context, project_id, "ATTEMPT_LIMIT_REACHED").await;
        }
        if item.phase == "DEVELOP"
            && previous > 0
            && !(item.candidate_epoch > 0 && item.block_reason.as_deref() == Some("FIX_REQUIRED")
                || item.block_reason.as_deref() == Some("RETRY_AUTHORIZED"))
        {
            // Subsequent attempts require the execution/reconciliation workflow.
            return finish_no_work(tx, &context, project_id, "RETRY_REQUIRES_RECONCILIATION").await;
        }
        let dependency_rows = tx.dependency_outputs(project_id, &run.id, &item.id).await?;
        let mut dependencies = Vec::new();
        for (id, sha, state) in dependency_rows {
            let Some(sha) = sha else {
                return finish_no_work(tx, &context, project_id, "DEPENDENCY_UNMET").await;
            };
            if state != "DONE" {
                return finish_no_work(tx, &context, project_id, "DEPENDENCY_UNMET").await;
            }
            dependencies.push(DependencyOutput {
                work_item_id: id,
                sha,
            });
        }
        if dependencies
            .iter()
            .map(|d| d.sha.clone())
            .collect::<Vec<_>>()
            != observed_deps
        {
            return Err(error(
                ErrorCode::DependencyUnmet,
                "Dependency outputs changed during verification.",
            ));
        }
        let minimum = frozen_policy
            .policy
            .lease
            .min_seconds
            .max(current_policy.lease.min_seconds);
        let maximum = frozen_policy
            .policy
            .lease
            .max_seconds
            .min(current_policy.lease.max_seconds);
        let seconds = input.lease_seconds.unwrap_or(
            frozen_policy
                .policy
                .lease
                .default_seconds
                .min(maximum)
                .max(minimum),
        );
        if minimum > maximum || seconds < minimum || seconds > maximum {
            return Err(invalid("lease_seconds"));
        }
        let hard = frozen_policy
            .policy
            .lease
            .hard_deadline_seconds
            .min(current_policy.lease.hard_deadline_seconds);
        if hard < seconds {
            return Err(invalid("lease_seconds"));
        }
        let lease_ms = i64::from(seconds) * 1000;
        let deadline = context
            .now
            .checked_add(i64::from(hard) * 1000)
            .ok_or_else(internal)?;
        let expected = item.revision;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.state = "RUNNING".into();
        let execution_id = new_id();
        let execution = ExecutionRow {
            id: execution_id.clone(),
            project_id: project_id.clone(),
            work_item_id: item.id.clone(),
            phase: item.phase.clone(),
            attempt_no: previous + 1,
            fence: item.fence_seq,
            principal_id: actor.principal_id.clone(),
            engine: Some(profile.engine),
            model_label: profile.model_label,
            state: "LEASED".into(),
            lease_duration_ms: lease_ms,
            leased_at_ms: context.now,
            lease_expires_at_ms: context.now.checked_add(lease_ms).ok_or_else(internal)?,
            hard_deadline_ms: deadline,
            heartbeat_seq: 0,
            last_heartbeat_at_ms: None,
            candidate_epoch: item.candidate_epoch,
            candidate_sha: item.candidate_sha.clone(),
            work_ref: format!(
                "refs/heads/co-partner/{}/{}/{}",
                run.id, item.id, execution_id
            ),
            external_ref: None,
            outcome_code: None,
            summary: None,
            ended_at_ms: None,
            reconciliation_state: "NOT_REQUIRED".into(),
        };
        // Re-read and bind the exact current Run/Item/Policy inside the serialized write.
        tx.record_run_base_proof(
            project_id,
            &run.id,
            &proof.base_sha,
            &proof.target_sha,
            context.now,
        )
        .await?;
        run.base_verified = true;
        run.has_execution = true;
        if !tx.claim_work(&item, expected, context.now).await? {
            return Err(conflict(expected));
        }
        tx.insert_execution(&execution).await?;
        if run.repository_base_json.is_some() {
            tx.workspace_phase(project_id, &execution.id, "PENDING", None)
                .await?;
        }
        for resource in &resources {
            tx.reserve_resource(&new_id(), project_id, &execution.id, resource, context.now)
                .await?;
        }
        *counts.entry(item.phase.clone()).or_default() += 1;
        let requirement = tx
            .requirement(project_id, &run.requirement_id)
            .await?
            .ok_or_else(internal)?;
        let version = tx
            .version(project_id, &run.requirement_id, run.requirement_version)
            .await?
            .ok_or_else(internal)?;
        let requirement_version =
            requirement_result(&requirement, &version, &version, Some(&run), Some(&run))?.version;
        let work = work_dto(
            &item,
            dependencies
                .iter()
                .map(|d| d.work_item_id.clone())
                .collect(),
            counts,
            Some(execution.id.clone()),
        )?;
        let lease_expires_at = dt(execution.lease_expires_at_ms)?;
        let open = tx.open_findings(project_id, &item.id).await?;
        let unresolved_findings = open
            .iter()
            .map(|r| {
                finding_dto(r).and_then(|dto| serde_json::to_value(dto).map_err(|_| internal()))
            })
            .collect::<ControlResult<Vec<_>>>()?;
        let assignment = Assignment {
            project: project_dto(&current_project)?,
            policy: frozen_policy,
            requirement_version,
            run: run_dto(&run)?,
            work_item: work.clone(),
            dependency_outputs: dependencies,
            unresolved_findings,
            resolved_decisions: tx
                .resolved_decisions(project_id, &item.id)
                .await?
                .iter()
                .map(|r| serde_json::to_value(decision_dto(r)?).map_err(|_| internal()))
                .collect::<ControlResult<_>>()?,
            execution: execution_dto(&execution)?,
            workspace_spec: WorkspaceSpec {
                worktree_path: None,
                repository_url: current_project.repository_url,
                target_ref: current_project.target_ref,
                checkout_sha: item
                    .candidate_sha
                    .clone()
                    .unwrap_or_else(|| run.base_sha.clone()),
                candidate_source_ref: current_source.map(|s| s.work_ref),
                base_sha: run.base_sha,
                work_ref: execution.work_ref.clone(),
                allowed_paths: work.allowed_paths,
            },
            effective_resource_keys: resources.clone(),
            lease_expires_at,
        };
        let result = ClaimResult::Claimed {
            claimed: true,
            assignment: Box::new(assignment),
        };
        let event=context.event(project_id,"EXECUTION",&execution.id,"ITEM_CLAIMED",json!({"work_item_id":item.id,"fence":execution.fence.to_string(),"observed_target_sha":proof.target_sha,"resource_count":resources.len()}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    async fn refresh_authority(
        &self,
        actor: &AuthContext,
        project: &ProjectRow,
        item: &WorkRow,
        policy: &Policy,
    ) -> ControlResult<Vec<co_partner_infrastructure::EvidenceProof>> {
        let manager = self.evidence_manager.as_ref().ok_or_else(|| {
            error(
                ErrorCode::EvidenceUnverified,
                "Trusted provider latest-state manager required.",
            )
        })?;
        let sha = item
            .candidate_sha
            .as_ref()
            .ok_or_else(|| invalid("candidate_sha"))?;
        let mut scopes = Vec::new();
        for check in &policy.validation.required {
            for source in &check.allowed_sources {
                scopes.push(co_partner_infrastructure::EvidenceScope {
                    repository_url: project.repository_url.clone(),
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    candidate_sha: sha.clone(),
                    candidate_epoch: item.candidate_epoch,
                    kind: enum_text(check.kind)?,
                    source: source.clone(),
                    check_key: check.check_key.clone(),
                });
            }
        }
        if scopes.len() > 1000 {
            return Err(limit("validation.required"));
        }
        let mut read = self.store.begin_read().await?;
        let source = read
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        read.commit().await?;
        if source.sha != *sha {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Candidate source changed.",
            ));
        }
        let fresh = co_partner_infrastructure::CandidateFreshness {
            created_at_ms: source.created_at_ms,
            work_ref: source.work_ref,
        };
        let observations = manager.latest_fresh(&scopes, &fresh).await?;
        let mut seen = BTreeSet::new();
        for proof in &observations {
            let scope = co_partner_infrastructure::EvidenceScope::from(&proof.expectation);
            if !scopes.contains(&scope)
                || !seen.insert(scope)
                || proof.provider_revision <= 0
                || proof.provider_subject.is_empty()
                || proof.provider_subject.len() > 4096
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Latest provider response does not match requested checks.",
                ));
            }
        }
        // Persist observed latest facts independently before the requested transition.
        // A rejected gate still retains a newly observed FAIL or conflict across restart.
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &project.id, &[]).await?;
        let current = tx
            .work_row(&project.id, &item.id)
            .await?
            .ok_or_else(not_found)?;
        if current.candidate_epoch != item.candidate_epoch
            || current.candidate_sha != item.candidate_sha
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Candidate changed during provider refresh.",
            ));
        }
        let now = Utc::now().timestamp_millis();
        for proof in &observations {
            let e = &proof.expectation;
            let head = ProviderHeadRow {
                project_id: project.id.clone(),
                work_item_id: item.id.clone(),
                candidate_epoch: item.candidate_epoch,
                candidate_sha: e.candidate_sha.clone(),
                kind: e.kind.clone(),
                source: e.source.clone(),
                check_key: e.check_key.clone(),
                provider_subject: format!(
                    "trusted-provider-sha256:{}",
                    digest(proof.provider_subject.as_bytes())
                ),
                provider_revision: proof.provider_revision,
                conclusion: e.conclusion.clone(),
                sha256: e.sha256.clone(),
                verified_at_ms: now,
            };
            if tx.observe_provider_head(&head).await? {
                tx.insert_event(&EventRow{project_id:Some(project.id.clone()),aggregate_type:"WORK_ITEM".into(),aggregate_id:item.id.clone(),event_type:"PROVIDER_HEAD_OBSERVED".into(),actor_id:actor.principal_id.clone(),request_id:actor.request_id.clone(),payload:json!({"provider_subject":head.provider_subject,"revision":head.provider_revision.to_string(),"conclusion":head.conclusion}),occurred_at_ms:now}).await?;
            }
        }
        tx.commit().await?;
        Ok(observations)
    }
    async fn reverify_claim_replay(
        &self,
        actor: &AuthContext,
        project: &str,
        response: ApiSuccess<ClaimResult>,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        if let ClaimResult::Claimed { assignment, .. } = &response.result {
            let manager = self.git.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted Git is required to resume an assignment.",
                )
            })?;
            let spec = &assignment.workspace_spec;
            let proof = manager
                .verify_base(&spec.repository_url, &spec.target_ref, &spec.base_sha)
                .await?;
            validate_base_proof(&spec.base_sha, &proof)?;
            if let Some(source) = &spec.candidate_source_ref {
                let deps: Vec<_> = assignment
                    .dependency_outputs
                    .iter()
                    .map(|d| d.sha.clone())
                    .collect();
                let verified = manager
                    .verify_candidate(
                        &spec.repository_url,
                        &spec.target_ref,
                        &spec.base_sha,
                        source,
                        &spec.checkout_sha,
                        &deps,
                    )
                    .await?;
                if verified.candidate_sha != spec.checkout_sha
                    || verified.base_sha != spec.base_sha
                    || verified.work_ref != *source
                    || verified.dependency_shas != deps
                {
                    return Err(error(
                        ErrorCode::EvidenceUnverified,
                        "Candidate proof no longer matches replay.",
                    ));
                }
            }

            let authority = if assignment.execution.phase == WorkPhase::Review {
                let mut read = self.store.begin_read().await?;
                let p = read.project(project).await?.ok_or_else(not_found)?;
                let item = read
                    .work_row(project, &assignment.work_item.id)
                    .await?
                    .ok_or_else(not_found)?;
                let run = read
                    .run_by_id(project, &item.run_id)
                    .await?
                    .ok_or_else(internal)?;
                let frozen = policy_dto(
                    &read
                        .policy(project, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                read.commit().await?;
                Some(self.refresh_authority(actor, &p, &item, &frozen).await?)
            } else {
                None
            };
            let mut tx = self.store.begin_read().await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut *tx,
                actor,
                project,
                &response,
            )
            .await?;
            if let Some(authority) = authority.as_ref() {
                let item = tx
                    .work_row(project, &assignment.work_item.id)
                    .await?
                    .ok_or_else(not_found)?;
                let run = tx
                    .run_by_id(project, &item.run_id)
                    .await?
                    .ok_or_else(internal)?;
                let frozen = policy_dto(
                    &tx.policy(project, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let rows = tx
                    .candidate_evidence(
                        project,
                        &item.id,
                        item.candidate_epoch,
                        item.candidate_sha.as_deref().ok_or_else(internal)?,
                    )
                    .await?;
                let heads = tx
                    .provider_heads(
                        project,
                        &item.id,
                        item.candidate_epoch,
                        item.candidate_sha.as_deref().ok_or_else(internal)?,
                    )
                    .await?;
                evidence_gate(&rows, &frozen, authority, &heads)?;
            }

            tx.commit().await?;
        }
        Ok(response)
    }

    /// Renew an existing exact-owner lease; expired/revoked leases never resurrect.
    pub async fn execution_heartbeat(
        &self,
        actor: &AuthContext,
        input: ExecutionHeartbeat,
    ) -> ControlResult<ApiSuccess<Execution>> {
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut *tx, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_heartbeat",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        if execution.principal_id != actor.principal_id {
            return Err(not_found());
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING")
            || execution.reconciliation_state == "PENDING"
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution lease is no longer valid.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now || execution.hard_deadline_ms <= context.now
        {
            expire_live_execution(&mut *tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::LeaseExpired,
                "The execution lease expired; reconciliation is required.",
            ));
        }
        let fence = positive_integer(&input.fence, "fence")?;
        let item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        if fence != execution.fence || fence != item.fence_seq {
            return Err(error(
                ErrorCode::StaleFence,
                "Fence no longer matches the active execution.",
            ));
        }
        if item.state != "RUNNING" {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Work item is not running.",
            ));
        }
        let roles = tx.roles(&input.project_id, &actor.principal_id).await?;
        let role = match execution.phase.as_str() {
            "DEVELOP" => "DEVELOPER",
            "VALIDATE" => "VALIDATOR",
            "REVIEW" => "REVIEWER",
            _ => return Err(internal()),
        };
        let run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let frozen = policy_dto(
            &tx.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen,
            &current,
            &check_input,
        )?;
        let reservations = tx.active_resources(&project.id, &execution.id).await?;
        let security_ok = roles.iter().any(|r| r == role)
            && matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            && required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| reservations.contains(k)))
            && execution.engine.as_ref() == Some(&profile.engine);
        if !security_ok {
            revoke_executions(
                &mut *tx,
                &context,
                vec![LiveExecutionRow {
                    id: execution.id.clone(),
                    project_id: execution.project_id.clone(),
                    work_item_id: execution.work_item_id.clone(),
                    phase: execution.phase.clone(),
                }],
            )
            .await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current security authorization changed; reconciliation is required.",
            ));
        }
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let seq = positive_integer(&input.heartbeat_seq, "heartbeat_seq")?;
        if seq <= execution.heartbeat_seq {
            return Err(error(
                ErrorCode::HeartbeatSequenceConflict,
                "Heartbeat sequence must increase strictly.",
            ));
        }
        if let Some(summary) = &input.progress_summary {
            bounded_nonempty(summary, 4096, "progress_summary")?;
        }
        let previous = execution.heartbeat_seq;
        let duration = execution
            .lease_duration_ms
            .min(i64::from(current.lease.max_seconds) * 1000);
        execution.heartbeat_seq = seq;
        execution.last_heartbeat_at_ms = Some(context.now);
        execution.state = "RUNNING".into();
        execution.lease_expires_at_ms = execution.lease_expires_at_ms.max(
            context
                .now
                .checked_add(duration)
                .ok_or_else(internal)?
                .min(execution.hard_deadline_ms),
        );
        if !tx.renew_execution(&execution, previous).await? {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution changed before heartbeat.",
            ));
        }
        let result = execution_dto(&execution)?;
        let event=context.event(&project.id,"EXECUTION",&execution.id,"LEASE_RENEWED",json!({"fence":input.fence,"heartbeat_seq":input.heartbeat_seq,"lease_expires_at":result.lease_expires_at}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Settle a first DEVELOP attempt using an independently read local Git candidate.
    /// Future VALIDATE/REVIEW or uncertain external effects must use their own evidence gates.
    pub async fn execution_report(
        &self,
        actor: &AuthContext,
        input: ExecutionReport,
    ) -> ControlResult<ApiSuccess<ExecutionReportResult>> {
        let mut pre = self.store.begin_read().await?;
        claim_profile(&mut *pre, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let pre_context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_report",
            &input.idempotency_key,
            &input,
        )?;
        let execution = pre
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut *pre, actor, &execution).await?;
        if let Some(result) = pre_context.replay(&mut *pre).await? {
            pre.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if positive_integer(&input.fence, "fence")? != execution.fence {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
        }
        let item = pre
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let run = pre
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let dep_rows = pre
            .dependency_outputs(&project.id, &run.id, &item.id)
            .await?;
        let mut dependencies: Vec<String> = dep_rows
            .iter()
            .map(|(_, sha, state)| {
                if state == "DONE" {
                    sha.clone().ok_or_else(internal)
                } else {
                    Err(error(
                        ErrorCode::DependencyUnmet,
                        "Dependency output is not approved.",
                    ))
                }
            })
            .collect::<ControlResult<_>>()?;
        if execution.phase == "DEVELOP" && item.candidate_epoch > 0 {
            dependencies.push(item.candidate_sha.clone().ok_or_else(internal)?);
        }
        let candidate_source = if execution.phase == "VALIDATE" {
            pre.candidate_source(&project.id, &item.id, item.candidate_epoch)
                .await?
        } else {
            None
        };
        let validation_policy =
            if execution.phase == "VALIDATE" && input.outcome == ReportOutcome::Succeeded {
                Some(
                    policy_dto(
                        &pre.policy(&project.id, run.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy,
                )
            } else {
                None
            };
        pre.commit().await?;
        let authority = if let Some(policy) = validation_policy.as_ref() {
            Some(
                self.refresh_authority(actor, &project, &item, policy)
                    .await?,
            )
        } else {
            None
        };
        bounded_nonempty(&input.summary, 4096, "summary")?;
        if let Some(reference) = &input.external_ref {
            bounded_nonempty(reference, 512, "external_ref")?;
            if !reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
                || reference.contains("://")
            {
                return Err(invalid("external_ref"));
            }
        }
        if (execution.phase != "VALIDATE" && !input.evidence_ids.is_empty())
            || (input.outcome == ReportOutcome::NeedsInput) != input.decision_request.is_some()
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence/decision reporting requires the corresponding verified workflow.",
            ));
        }
        if let Some(ref d) = input.decision_request {
            bounded_nonempty(&d.question, 8192, "decision_request.question")?;
            if d.options.len() > 32
                || d.options.is_empty() && !d.allow_free_text
                || input.external_ref.is_some()
                || input.failure_code.is_some()
                || !input.evidence_ids.is_empty()
            {
                return Err(invalid("decision_request"));
            }
            let mut ids = BTreeSet::new();
            for o in &d.options {
                bounded_nonempty(&o.id, 128, "option.id")?;
                bounded_nonempty(&o.label, 1024, "option.label")?;
                if !ids.insert(&o.id) {
                    return Err(invalid("option.id"));
                }
            }
        }
        let proof = if input.outcome == ReportOutcome::Succeeded {
            if !matches!(execution.phase.as_str(), "DEVELOP" | "VALIDATE")
                || input.failure_code.is_some()
                || input.external_ref.is_some()
            {
                return Err(error(ErrorCode::InvalidTransition,"Success for this phase or an external effect requires another verified workflow."));
            }
            let (candidate, source_ref) = if execution.phase == "DEVELOP" {
                (
                    input
                        .candidate_sha
                        .as_deref()
                        .ok_or_else(|| invalid("candidate_sha"))?,
                    execution.work_ref.as_str(),
                )
            } else {
                let source = candidate_source.as_ref().ok_or_else(|| {
                    error(
                        ErrorCode::EvidenceUnverified,
                        "Validation candidate source missing.",
                    )
                })?;
                if input
                    .candidate_sha
                    .as_ref()
                    .is_some_and(|sha| sha != &source.sha)
                    || execution.candidate_sha.as_ref() != Some(&source.sha)
                {
                    return Err(error(
                        ErrorCode::CandidateMismatch,
                        "Validation candidate mismatch.",
                    ));
                }
                (source.sha.as_str(), source.work_ref.as_str())
            };
            let git = self.git.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted Git manager is required.",
                )
            })?;
            let proof = git
                .verify_candidate(
                    &project.repository_url,
                    &project.target_ref,
                    &run.base_sha,
                    source_ref,
                    candidate,
                    &dependencies,
                )
                .await?;
            if proof.base_sha != run.base_sha
                || proof.candidate_sha != candidate
                || proof.work_ref != source_ref
                || proof.dependency_shas != dependencies
                || !matches!(candidate.len(), 40 | 64)
                || candidate.len() != run.base_sha.len()
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted candidate proof did not match the execution.",
                ));
            }
            Some(proof)
        } else {
            if input.candidate_sha.is_some() {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "The requested outcome requires another verified workflow.",
                ));
            }
            if input.outcome == ReportOutcome::Failed && input.failure_code.is_none() {
                return Err(invalid("failure_code"));
            }
            None
        };
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut *tx, actor, &input.project_id).await?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_report",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut *tx, actor, &execution).await?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now || execution.hard_deadline_ms <= context.now
        {
            expire_live_execution(&mut *tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::LeaseExpired,
                "Execution expired; reconciliation is required.",
            ));
        }
        let mut item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let actual_run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let actual_project = scoped_project(
            tx.project(&input.project_id).await?.ok_or_else(not_found)?,
            &run.repository_base_json,
        )?;
        if positive_integer(&input.fence, "fence")? != execution.fence
            || item.fence_seq != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
        }
        if item.state != "RUNNING"
            || !matches!(actual_run.state.as_str(), "ACTIVE" | "PAUSED")
            || actual_run.id != run.id
            || actual_run.base_sha != run.base_sha
            || actual_project.repository_url != project.repository_url
            || actual_project.target_ref != project.target_ref
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution or repository changed during verification.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(&project.id, actual_run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, actual_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen,
            &current,
            &check_input,
        )?;
        let reservations = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| reservations.contains(k)))
        {
            revoke_executions(
                &mut *tx,
                &context,
                vec![LiveExecutionRow {
                    id: execution.id.clone(),
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    phase: execution.phase.clone(),
                }],
            )
            .await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current authorization changed.",
            ));
        }
        let expected = item.revision;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        execution.ended_at_ms = Some(context.now);
        execution.summary = Some(safe_execution_summary(&input.summary));
        let event_type;
        let mut decision = None;
        if let Some(proof) = proof {
            validate_candidate_paths(&item, &current, &proof)?;
            let actual_deps = tx
                .dependency_outputs(&project.id, &actual_run.id, &item.id)
                .await?;
            let mut actual_dependencies: Vec<String> = actual_deps
                .iter()
                .map(|(_, sha, state)| {
                    if state == "DONE" {
                        sha.clone().ok_or_else(internal)
                    } else {
                        Err(error(
                            ErrorCode::DependencyUnmet,
                            "Dependency output changed.",
                        ))
                    }
                })
                .collect::<ControlResult<_>>()?;
            if execution.phase == "DEVELOP" && item.candidate_epoch > 0 {
                actual_dependencies.push(item.candidate_sha.clone().ok_or_else(internal)?);
            }
            if actual_dependencies != proof.dependency_shas
                || !matches!(execution.phase.as_str(), "DEVELOP" | "VALIDATE")
                || (execution.phase == "DEVELOP" && execution.work_ref != proof.work_ref)
                || tx
                    .pending_external_operations(&project.id, &execution.id)
                    .await?
                    > 0
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Candidate or external effect no longer matches verified execution.",
                ));
            }
            if execution.phase == "DEVELOP" {
                let epoch = item.candidate_epoch.checked_add(1).ok_or_else(internal)?;
                tx.insert_candidate(&CandidateRow {
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    epoch,
                    sha: proof.candidate_sha.clone(),
                    development_execution_id: execution.id.clone(),
                    created_by: actor.principal_id.clone(),
                    created_at_ms: context.now,
                })
                .await?;
                item.candidate_epoch = epoch;
                item.candidate_sha = Some(proof.candidate_sha.clone());
                item.phase = "VALIDATE".into();
                item.state = "QUEUED".into();
                item.block_reason = None;
                item.available_at_ms = context.now;
                execution.state = "SUCCEEDED".into();
                execution.candidate_epoch = epoch;
                execution.candidate_sha = Some(proof.candidate_sha);
                execution.outcome_code = Some("VERIFIED_CANDIDATE".into());
                event_type = "CANDIDATE_CREATED";
            } else {
                let source = tx
                    .candidate_source(&project.id, &item.id, item.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?;
                if source.work_ref != proof.work_ref
                    || source.sha != proof.candidate_sha
                    || item.candidate_sha.as_ref() != Some(&source.sha)
                    || execution.candidate_sha.as_ref() != Some(&source.sha)
                {
                    return Err(error(
                        ErrorCode::CandidateMismatch,
                        "Validation candidate changed.",
                    ));
                }
                let rows = tx
                    .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &source.sha)
                    .await?;
                if input.evidence_ids.iter().any(|id| {
                    !rows
                        .iter()
                        .any(|r| &r.id == id && r.verification == "VERIFIED")
                }) {
                    return Err(error(
                        ErrorCode::EvidenceUnverified,
                        "Referenced evidence is not verified for this candidate.",
                    ));
                }
                let heads = tx
                    .provider_heads(&project.id, &item.id, item.candidate_epoch, &source.sha)
                    .await?;
                evidence_gate(
                    &rows,
                    &frozen,
                    authority.as_ref().ok_or_else(internal)?,
                    &heads,
                )?;
                item.phase = "REVIEW".into();
                item.state = "QUEUED".into();
                item.block_reason = None;
                item.available_at_ms = context.now;
                execution.state = "SUCCEEDED".into();
                execution.outcome_code = Some("VALIDATION_GATE_PASSED".into());
                event_type = "VALIDATION_RECORDED";
            }
            // Only project-private leases are currently granted, with no pending
            // external side effects and explicit executor completion.
            tx.release_execution_resources(
                &project.id,
                &execution.id,
                context.now,
                "VERIFIED_DEVELOP_COMPLETED",
            )
            .await?;
        } else if let Some(request) = input.decision_request {
            if tx
                .pending_external_operations(&project.id, &execution.id)
                .await?
                > 0
                || tx.count_open_item_decisions(&project.id, &item.id).await? > 0
            {
                return Err(error(
                    ErrorCode::ReconciliationRequired,
                    "Existing external effect or decision prevents settlement.",
                ));
            }
            let row = DecisionRow {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: run.id.clone(),
                work_item_id: item.id.clone(),
                execution_id: execution.id.clone(),
                question: request.question,
                options_json: canonical(&request.options)?,
                allow_free_text: request.allow_free_text,
                state: "OPEN".into(),
                response_json: None,
                requested_by: actor.principal_id.clone(),
                resolved_by: None,
                revision: 1,
                created_at_ms: context.now,
                resolved_at_ms: None,
            };
            tx.insert_decision(&row).await?;
            decision = Some(serde_json::to_value(decision_dto(&row)?).map_err(|_| internal())?);
            execution.state = "NEEDS_INPUT".into();
            execution.outcome_code = Some("DECISION_REQUESTED".into());
            item.state = "NEEDS_INPUT".into();
            item.block_reason = Some("DECISION_REQUIRED".into());
            tx.release_execution_resources(
                &project.id,
                &execution.id,
                context.now,
                "DECISION_REQUIRED",
            )
            .await?;
            event_type = "EXECUTION_DECISION_REQUESTED";
        } else {
            execution.state = match input.outcome {
                ReportOutcome::Failed => "FAILED",
                ReportOutcome::Blocked => "BLOCKED",
                ReportOutcome::Aborted => "ABORTED",
                _ => return Err(internal()),
            }
            .into();
            execution.external_ref = input
                .external_ref
                .as_ref()
                .map(|r| format!("unverified-sha256:{}", digest(r.as_bytes())));
            execution.outcome_code = Some(
                match input.failure_code {
                    Some(FailureCode::Transient) => "TRANSIENT_RECONCILIATION_REQUIRED",
                    Some(FailureCode::CodeDefect) => "CODE_DEFECT_RECONCILIATION_REQUIRED",
                    Some(FailureCode::Fatal) => "FATAL_RECONCILIATION_REQUIRED",
                    None => "RECONCILIATION_REQUIRED",
                }
                .into(),
            );
            execution.reconciliation_state = "PENDING".into();
            item.state = "BLOCKED".into();
            item.block_reason = Some("RECONCILIATION_REQUIRED".into());
            event_type = "EXECUTION_REPORTED_PENDING_RECONCILIATION";
        }
        if !tx.end_execution(&execution).await?
            || !tx
                .update_reported_work(&item, expected, context.now)
                .await?
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution changed before settlement.",
            ));
        }
        let counts = attempt_counts(tx.attempt_facts(&project.id, &item.id).await?)?;
        let work = work_dto(
            &item,
            dep_rows.into_iter().map(|(id, _, _)| id).collect(),
            counts,
            None,
        )?;
        let result = ExecutionReportResult {
            execution: execution_dto(&execution)?,
            work_item: work,
            decision,
        };
        let event=context.event(&project.id,"EXECUTION",&execution.id,event_type,json!({"work_item_id":item.id,"phase":item.phase,"state":item.state,"candidate_sha":item.candidate_sha,"outcome":input.outcome,"failure_code":input.failure_code,"summary":audit_reason(&input.summary)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Report evidence as REPORTED only; a client cannot grant itself a verified result.
    pub async fn evidence_add(
        &self,
        actor: &AuthContext,
        input: EvidenceAdd,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut *tx, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_add",
            &input.idempotency_key,
            &input,
        )?;
        let execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut *tx, actor, &execution).await?;
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now {
            expire_live_execution(&mut *tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(ErrorCode::LeaseExpired, "Execution expired."));
        }
        let item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        if positive_integer(&input.fence, "fence")? != execution.fence
            || item.fence_seq != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
        }
        let run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED") || item.state != "RUNNING" {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current run is not valid.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let resources = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !claim_security(
                self.resource_manager.as_deref(),
                &item,
                &profile,
                &frozen,
                &current,
                &check_input,
            )?
            .as_ref()
            .is_some_and(|keys| keys.iter().all(|k| resources.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current authorization changed.",
            ));
        }
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if execution.phase == "DEVELOP" && input.kind != EvidenceKind::Log {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Only logs can precede development candidate settlement.",
            ));
        }
        if execution.candidate_epoch > 0 && execution.candidate_sha != item.candidate_sha {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Execution candidate is no longer current.",
            ));
        }
        if input
            .candidate_sha
            .as_ref()
            .is_some_and(|sha| Some(sha) != execution.candidate_sha.as_ref())
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Evidence candidate mismatch.",
            ));
        }
        if input.kind != EvidenceKind::Log
            && (execution.candidate_sha.is_none() || input.check_key.is_none())
        {
            return Err(invalid("check_key"));
        }
        if input.kind == EvidenceKind::Log {
            if input.source != "local-log" || input.check_key.is_some() {
                return Err(invalid("source"));
            }
        } else {
            let allowed = frozen.validation.required.iter().any(|c| {
                Some(&c.check_key) == input.check_key.as_ref()
                    && c.kind == input.kind
                    && c.allowed_sources.contains(&input.source)
            });
            if !allowed {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Evidence source is not in the frozen validation policy.",
                ));
            }
        }
        if input.sha256.as_ref().is_some_and(|sha| {
            sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Err(invalid("sha256"));
        }
        let metadata = input.metadata.as_ref().map(canonical).transpose()?;
        if metadata.as_ref().is_some_and(|s| s.len() > 16384)
            || input.metadata.as_ref().is_some_and(|v| !v.is_object())
        {
            return Err(limit("metadata"));
        }
        let mut safe = json!({});
        if let Some(meta) = metadata {
            safe["reported_metadata_sha256"] = Value::String(digest(meta.as_bytes()));
        }
        if let Some(uri) = &input.uri {
            bounded_nonempty(uri, 4096, "uri")?;
            safe["reported_uri_sha256"] = Value::String(digest(uri.as_bytes()));
        }
        let external_ref = input
            .external_ref
            .as_ref()
            .map(|r| format!("unverified-sha256:{}", digest(r.as_bytes())));
        let row = EvidenceRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id,
            execution_id: Some(execution.id),
            candidate_epoch: execution.candidate_epoch,
            candidate_sha: execution.candidate_sha,
            kind: enum_text(input.kind)?,
            source: input.source,
            check_key: input.check_key,
            external_ref,
            uri: None,
            sha256: input.sha256,
            conclusion: enum_text(input.conclusion)?,
            metadata_json: canonical(&safe)?,
            verification: "REPORTED".into(),
            source_check_ref: None,
            provider_subject: None,
            provider_revision: None,
            verified_by: None,
            verified_at_ms: None,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        tx.insert_evidence(&row).await?;
        let result = evidence_dto(&row)?;
        let event=context.event(&project.id,"EVIDENCE",&row.id,"EVIDENCE_REPORTED",json!({"work_item_id":row.work_item_id,"kind":row.kind,"candidate_sha":row.candidate_sha,"verification":"REPORTED"}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    /// Independent authorized verifier resolves an operator-owned provider record.
    pub async fn evidence_verify(
        &self,
        actor: &AuthContext,
        input: EvidenceVerify,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        let mut pre = self.store.begin_read().await?;
        authorize(&mut *pre, actor, &input.project_id, &["VERIFIER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_verify",
            &input.idempotency_key,
            &input,
        )?;
        let row = pre
            .evidence_row(&input.project_id, &input.evidence_id)
            .await?
            .ok_or_else(not_found)?;
        if row.candidate_epoch > 0 {
            let item = pre
                .work_row(&input.project_id, &row.work_item_id)
                .await?
                .ok_or_else(not_found)?;
            if pre
                .contributor_ids(&input.project_id, &item.run_id, &item.id)
                .await?
                .contains(&actor.principal_id)
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Candidate contributors cannot independently verify their own work.",
                ));
            }
        }
        if row.created_by == actor.principal_id {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent evidence verification is required.",
            ));
        }
        if let Some(result) = context.replay(&mut *pre).await? {
            pre.commit().await?;
            return Ok(result);
        }
        if row.verification != "REPORTED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence verification is already settled.",
            ));
        }
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound_item = pre
            .work_row(&project.id, &row.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let bound_run = pre
            .run_by_id(&project.id, &bound_item.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound_run.repository_base_json)?;
        let source = if input.verification == EvidenceVerification::Verified {
            Some(
                pre.candidate_source(&project.id, &row.work_item_id, row.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?,
            )
        } else {
            None
        };
        pre.commit().await?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        bounded_nonempty(&input.source_check_ref, 512, "source_check_ref")?;
        let proof = match input.verification {
            EvidenceVerification::Verified => {
                let expected = co_partner_infrastructure::EvidenceExpectation {
                    repository_url: project.repository_url.clone(),
                    project_id: project.id.clone(),
                    work_item_id: row.work_item_id.clone(),
                    candidate_sha: row
                        .candidate_sha
                        .clone()
                        .ok_or_else(|| invalid("candidate_sha"))?,
                    candidate_epoch: row.candidate_epoch,
                    kind: row.kind.clone(),
                    source: row.source.clone(),
                    check_key: row.check_key.clone().ok_or_else(|| invalid("check_key"))?,
                    conclusion: row.conclusion.clone(),
                    sha256: row.sha256.clone(),
                };
                let manager = self.evidence_manager.as_ref().ok_or_else(|| {
                    error(
                        ErrorCode::EvidenceUnverified,
                        "Independent trusted evidence manager required.",
                    )
                })?;
                let source = source.as_ref().ok_or_else(internal)?;
                let fresh = co_partner_infrastructure::CandidateFreshness {
                    created_at_ms: source.created_at_ms,
                    work_ref: source.work_ref.clone(),
                };
                let proof = manager
                    .verify_fresh(&input.source_check_ref, &expected, &fresh)
                    .await?;
                if proof.expectation != expected
                    || proof.provider_revision <= 0
                    || proof.provider_subject.is_empty()
                    || proof.provider_subject.len() > 4096
                    || proof.source_check_ref.is_empty()
                    || proof.source_check_ref.len() > 4096
                {
                    return Err(error(
                        ErrorCode::EvidenceUnverified,
                        "Provider proof did not match the exact report.",
                    ));
                }
                Some(proof)
            }
            EvidenceVerification::Rejected => None,
            EvidenceVerification::Reported => return Err(invalid("verification")),
        };
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["VERIFIER"]).await?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_verify",
            &input.idempotency_key,
            &input,
        )?;
        let mut current = tx
            .evidence_row(&input.project_id, &input.evidence_id)
            .await?
            .ok_or_else(not_found)?;
        if current.created_by == actor.principal_id {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent evidence verification is required.",
            ));
        }
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if current != row || current.verification != "REPORTED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence changed during verification.",
            ));
        }
        if let Some(proof) = proof {
            current.provider_subject = Some(format!(
                "trusted-provider-sha256:{}",
                digest(proof.provider_subject.as_bytes())
            ));
            current.provider_revision = Some(proof.provider_revision);
            current.source_check_ref = Some(format!(
                "trusted-proof-sha256:{}",
                digest(proof.source_check_ref.as_bytes())
            ));
            current.verification = "VERIFIED".into();
        } else {
            current.verification = "REJECTED".into();
            current.source_check_ref = Some(format!(
                "independent-rejection-sha256:{}",
                digest(input.source_check_ref.as_bytes())
            ));
        }
        current.verified_by = Some(actor.principal_id.clone());
        current.verified_at_ms = Some(context.now);
        if !tx.update_evidence_verification(&current).await? {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence changed during verification.",
            ));
        }
        let result = evidence_dto(&current)?;
        let event=context.event(&project.id,"EVIDENCE",&current.id,"EVIDENCE_VERIFICATION_SETTLED",json!({"verification":current.verification,"provider_revision":current.provider_revision,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Independent external evidence observation outside any executor lease.
    pub async fn evidence_attest(
        &self,
        actor: &AuthContext,
        input: EvidenceAttest,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        bounded_nonempty(&input.source_check_ref, 512, "source_check_ref")?;
        let manual = input.source == "MANUAL_ATTEST";
        let roles = if manual { ["OWNER"] } else { ["VERIFIER"] };
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_attest",
            &input.idempotency_key,
            &input,
        )?;
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &roles).await?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let item = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        if item.run_id != run.id
            || item.candidate_epoch.to_string() != input.candidate_epoch
            || item.candidate_sha != input.candidate_sha
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Attestation must match the exact current candidate.",
            ));
        }
        let mut reconciliation_binding = None;
        if let Some(id) = &input.execution_id {
            let e = tx
                .execution_row(&project.id, id)
                .await?
                .ok_or_else(not_found)?;
            if e.work_item_id != item.id
                || e.candidate_epoch != item.candidate_epoch
                || e.candidate_sha != item.candidate_sha
            {
                return Err(error(
                    ErrorCode::CandidateMismatch,
                    "Attestation execution mismatch.",
                ));
            }
            if manual && input.kind == EvidenceKind::Reconciliation {
                if e.principal_id == actor.principal_id {
                    return Err(error(
                        ErrorCode::Forbidden,
                        "Independent cessation evidence is required.",
                    ));
                }
                let ended = e.ended_at_ms.ok_or_else(|| {
                    error(
                        ErrorCode::InvalidTransition,
                        "Cannot attest a still-running execution.",
                    )
                })?;
                if e.reconciliation_state != "PENDING"
                    || matches!(e.state.as_str(), "LEASED" | "RUNNING")
                    || ended > context.now
                {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Only a current ended pending execution can be attested.",
                    ));
                }
                reconciliation_binding = Some((e.id.clone(), e.fence, ended));
            }
            if !manual && e.principal_id == actor.principal_id {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Independent verification required.",
                ));
            }
        }
        if !manual
            && tx
                .contributor_ids(&project.id, &run.id, &item.id)
                .await?
                .contains(&actor.principal_id)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Candidate contributors cannot independently attest their own work.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let source = if !manual {
            Some(
                tx.candidate_source(&project.id, &item.id, item.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?,
            )
        } else {
            None
        };
        tx.commit().await?;
        if input.sha256.as_ref().is_some_and(|sha| {
            sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Err(invalid("sha256"));
        }
        if input.external_ref.as_ref().is_some_and(|r| r.len() > 4096)
            || input.uri.as_ref().is_some_and(|r| r.len() > 4096)
        {
            return Err(limit("external_ref"));
        }
        if manual
            && input.kind == EvidenceKind::Reconciliation
            && (input.execution_id.is_none()
                || !matches!(
                    input.source_check_ref.as_str(),
                    "STOPPED" | "NO_EFFECT" | "EFFECT_OBSERVED" | "UNKNOWN"
                ))
        {
            return Err(invalid("source_check_ref"));
        }
        let proof = if manual {
            if !matches!(
                input.kind,
                EvidenceKind::Reconciliation | EvidenceKind::Delivery
            ) || input.check_key.is_some()
            {
                return Err(invalid("kind"));
            }
            None
        } else {
            if !matches!(
                input.kind,
                EvidenceKind::Test
                    | EvidenceKind::Ci
                    | EvidenceKind::Artifact
                    | EvidenceKind::Build
            ) {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "No trusted external reconciliation/delivery provider configured.",
                ));
            }
            if !frozen
                .validation
                .required
                .iter()
                .chain(&current.validation.required)
                .any(|r| {
                    r.kind == input.kind
                        && Some(&r.check_key) == input.check_key.as_ref()
                        && r.allowed_sources.contains(&input.source)
                })
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Provider check not in project policy.",
                ));
            }
            let expected = co_partner_infrastructure::EvidenceExpectation {
                repository_url: project.repository_url.clone(),
                project_id: project.id.clone(),
                work_item_id: item.id.clone(),
                candidate_sha: item
                    .candidate_sha
                    .clone()
                    .ok_or_else(|| invalid("candidate_sha"))?,
                candidate_epoch: item.candidate_epoch,
                kind: enum_text(input.kind)?,
                source: input.source.clone(),
                check_key: input
                    .check_key
                    .clone()
                    .ok_or_else(|| invalid("check_key"))?,
                conclusion: enum_text(input.conclusion)?,
                sha256: input.sha256.clone(),
            };
            let manager = self.evidence_manager.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted evidence manager required.",
                )
            })?;
            let source = source.as_ref().ok_or_else(internal)?;
            let fresh = co_partner_infrastructure::CandidateFreshness {
                created_at_ms: source.created_at_ms,
                work_ref: source.work_ref.clone(),
            };
            let proof = manager
                .verify_fresh(&input.source_check_ref, &expected, &fresh)
                .await?;
            if proof.expectation != expected
                || proof.provider_revision <= 0
                || proof.provider_subject.is_empty()
                || proof.provider_subject.len() > 4096
                || proof.source_check_ref.is_empty()
                || proof.source_check_ref.len() > 4096
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted evidence proof mismatch.",
                ));
            }
            self.refresh_authority(actor, &project, &item, &frozen)
                .await?;
            if current != frozen {
                self.refresh_authority(actor, &project, &item, &current)
                    .await?;
            }
            Some(proof)
        };
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &roles).await?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_attest",
            &input.idempotency_key,
            &input,
        )?;
        if scoped_project(
            tx.project(&project.id).await?.ok_or_else(not_found)?,
            &run.repository_base_json,
        )? != project
            || tx.run_by_id(&project.id, &run.id).await?.as_ref() != Some(&run)
            || tx.work_row(&project.id, &item.id).await?.as_ref() != Some(&item)
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "State changed during attestation.",
            ));
        }
        if let Some((id, fence, ended)) = &reconciliation_binding {
            let e = tx
                .execution_row(&project.id, id)
                .await?
                .ok_or_else(not_found)?;
            if e.fence != *fence
                || e.principal_id == actor.principal_id
                || e.ended_at_ms != Some(*ended)
                || e.reconciliation_state != "PENDING"
            {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Execution changed before attestation.",
                ));
            }
        }
        let mut row = EvidenceRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id.clone(),
            execution_id: input.execution_id,
            candidate_epoch: item.candidate_epoch,
            candidate_sha: item.candidate_sha.clone(),
            kind: enum_text(input.kind)?,
            source: input.source,
            check_key: input.check_key,
            external_ref: input
                .external_ref
                .as_ref()
                .map(|v| format!("unverified-sha256:{}", digest(v.as_bytes()))),
            uri: None,
            sha256: input.sha256,
            conclusion: enum_text(input.conclusion)?,
            metadata_json: canonical(
                &json!({"manual_attestation":manual,"reason":audit_reason(&input.reason),"reported_uri_sha256":input.uri.as_ref().map(|v|digest(v.as_bytes())),"manual_reconciliation_outcome":if manual && input.kind==EvidenceKind::Reconciliation{Some(input.source_check_ref.as_str())}else{None},"reconciliation_binding":reconciliation_binding}),
            )?,
            verification: "REPORTED".into(),
            source_check_ref: None,
            provider_subject: None,
            provider_revision: None,
            verified_by: None,
            verified_at_ms: None,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        if let Some(proof) = proof {
            row.verification = "VERIFIED".into();
            row.source_check_ref = Some(format!(
                "trusted-proof-sha256:{}",
                digest(proof.source_check_ref.as_bytes())
            ));
            row.provider_subject = Some(format!(
                "trusted-provider-sha256:{}",
                digest(proof.provider_subject.as_bytes())
            ));
            row.provider_revision = Some(proof.provider_revision);
            row.verified_by = Some(actor.principal_id.clone());
            row.verified_at_ms = Some(context.now);
        }
        tx.insert_evidence(&row).await?;
        // A late authoritative observation must not strand an already approved manual anchor.
        // Cancel only an unexecuted MANUAL_ACCEPT intent when the current evidence quorum is obsolete.
        if !manual
            && run.state == "ACTIVE"
            && item.role == "ANCHOR"
            && item.phase == "DELIVER"
            && item.state == "APPROVED"
        {
            let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
            let heads = tx
                .provider_heads(&project.id, &item.id, item.candidate_epoch, sha)
                .await?;
            let count = tx
                .approved_reviewers(&project.id, &item.id, item.candidate_epoch, sha)
                .await?
                .len();
            if heads.iter().any(|h| h.conclusion != "PASS")
                || count
                    < (frozen
                        .review
                        .min_distinct_approvals
                        .max(current.review.min_distinct_approvals) as usize)
            {
                let open = tx.open_delivery(&project.id, &run.id).await?;
                let can_reopen = open
                    .as_ref()
                    .is_none_or(|d| matches!(d.state.as_str(), "AUTHORIZED" | "UNKNOWN"));
                if can_reopen {
                    if let Some(mut d) = open {
                        let rev = d.revision;
                        let manual = d.mode == "MANUAL_ACCEPT";
                        d.state = if manual { "CANCELLED" } else { "UNKNOWN" }.into();
                        d.revision += 1;
                        d.updated_at_ms = context.now;
                        d.ended_at_ms = manual.then_some(context.now);
                        d.reason = canonical(
                            &json!({"category":"EVIDENCE_REFRESH","summary":"authorization invalidated"}),
                        )?;
                        if !tx.settle_delivery(&d, rev).await? {
                            return Err(delivery_gate_error("Authorization changed."));
                        }
                    }
                    if !tx
                        .reopen_approved_review(&project.id, &item.id, item.revision, context.now)
                        .await?
                    {
                        return Err(delivery_gate_error("Anchor changed before reopening."));
                    }
                    tx.insert_event(&context.event(
                        &project.id,
                        "WORK_ITEM",
                        &item.id,
                        "REVIEW_REOPENED_FOR_EVIDENCE",
                        json!({"candidate_epoch":item.candidate_epoch}),
                    ))
                    .await?;
                }
            }
        }
        let result = evidence_dto(&row)?;
        let event=context.event(&project.id,"EVIDENCE",&row.id,"EVIDENCE_ATTESTED",json!({"verification":row.verification,"kind":row.kind,"provider_revision":row.provider_revision,"manual":manual}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Independent REVIEW settlement; immutable verdict, criterion evidence and findings.
    /// Explicitly interactive review: no executor or impersonated identity may enter.
    pub async fn check_human_reviewer(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<()> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, project, &["REVIEWER"]).await?;
        if !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.enabled && p.kind == "HUMAN")
            || !tx
                .executor_profile(&actor.principal_id)
                .await?
                .is_some_and(|p| p.enabled && p.engine == HUMAN_REVIEW)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "An independently enrolled human reviewer is required.",
            ));
        }
        tx.commit().await
    }

    pub async fn review_submit(
        &self,
        actor: &AuthContext,
        input: ReviewSubmit,
    ) -> ControlResult<ApiSuccess<ReviewResult>> {
        let mut pre = self.store.begin_read().await?;
        claim_profile(&mut *pre, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_review_submit",
            &input.idempotency_key,
            &input,
        )?;
        let execution = pre
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut *pre, actor, &execution).await?;
        if execution.phase != "REVIEW" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Review submission requires REVIEW execution.",
            ));
        }
        if let Some(result) = context.replay(&mut *pre).await? {
            pre.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING")
            || positive_integer(&input.fence, "fence")? != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Review lease is not current."));
        }
        let item = pre
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let run = pre
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let frozen = policy_dto(
            &pre.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        if pre
            .contributor_ids(&project.id, &run.id, &item.id)
            .await?
            .contains(&actor.principal_id)
        {
            return Err(error(
                ErrorCode::ReviewIndependenceRequired,
                "Developer contribution prevents independent review.",
            ));
        }
        let source = pre
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        if source.sha != input.target_sha || execution.candidate_sha.as_ref() != Some(&source.sha) {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Review target does not match the leased candidate.",
            ));
        }
        let dep_rows = pre
            .dependency_outputs(&project.id, &run.id, &item.id)
            .await?;
        let deps: Vec<String> = dep_rows
            .iter()
            .map(|(_, sha, state)| {
                if state == "DONE" {
                    sha.clone().ok_or_else(internal)
                } else {
                    Err(error(
                        ErrorCode::DependencyUnmet,
                        "Dependency output is not approved.",
                    ))
                }
            })
            .collect::<ControlResult<_>>()?;
        pre.commit().await?;
        bounded_nonempty(&input.summary, 4096, "summary")?;
        if input.findings.len() > 100
            || input.resolved_finding_ids.len() > 100
            || input.criterion_results.len() > 100
            || input.evidence_ids.len() > 100
        {
            return Err(limit("review"));
        }
        if input.verdict == ReviewVerdict::RequestChanges && input.findings.is_empty() {
            return Err(invalid("findings"));
        }
        let authority = self
            .refresh_authority(actor, &project, &item, &frozen)
            .await?;
        let git = self.git.as_ref().ok_or_else(|| {
            error(
                ErrorCode::EvidenceUnverified,
                "Trusted Git manager required.",
            )
        })?;
        let proof = git
            .verify_candidate(
                &project.repository_url,
                &project.target_ref,
                &run.base_sha,
                &source.work_ref,
                &source.sha,
                &deps,
            )
            .await?;
        if proof.base_sha != run.base_sha
            || proof.work_ref != source.work_ref
            || proof.candidate_sha != source.sha
            || proof.dependency_shas != deps
        {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Trusted review candidate proof mismatch.",
            ));
        }
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut *tx, actor, &project.id).await?;
        let context = WriteContext::new(
            actor,
            Some(&project.id),
            "co_partner_review_submit",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&project.id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut *tx, actor, &execution).await?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") || execution.phase != "REVIEW"
        {
            return Err(error(ErrorCode::ExecutionRevoked, "Review lease ended."));
        }
        if execution.lease_expires_at_ms <= context.now {
            expire_live_execution(&mut *tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(ErrorCode::LeaseExpired, "Review lease expired."));
        }
        let mut item = tx
            .work_row(&project.id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let actual_run = tx
            .run_by_id(&project.id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        if item.state != "RUNNING"
            || item.phase != "REVIEW"
            || item.fence_seq != execution.fence
            || positive_integer(&input.fence, "fence")? != execution.fence
            || !matches!(actual_run.state.as_str(), "ACTIVE" | "PAUSED")
        {
            return Err(error(ErrorCode::StaleFence, "Review lease changed."));
        }
        let actual_source = tx
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        if actual_source != source
            || execution.candidate_sha.as_ref() != Some(&source.sha)
            || actual_run.id != run.id
            || actual_run.base_sha != run.base_sha
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Review candidate changed.",
            ));
        }
        let contributors = tx.contributor_ids(&project.id, &run.id, &item.id).await?;
        if contributors.contains(&actor.principal_id)
            || tx
                .reviewer_already_approved(
                    &project.id,
                    &item.id,
                    item.candidate_epoch,
                    &actor.principal_id,
                )
                .await?
        {
            return Err(error(
                ErrorCode::ReviewIndependenceRequired,
                "Independent distinct reviewer is required.",
            ));
        }
        let actual_project = tx.project(&project.id).await?.ok_or_else(not_found)?;
        let current = policy_dto(
            &tx.policy(&project.id, actual_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let resources = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !claim_security(
                self.resource_manager.as_deref(),
                &item,
                &profile,
                &frozen,
                &current,
                &check_input,
            )?
            .as_ref()
            .is_some_and(|keys| keys.iter().all(|k| resources.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current reviewer authorization changed.",
            ));
        }
        validate_candidate_paths(&item, &current, &proof)?;
        let evidence = tx
            .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &source.sha)
            .await?;
        let heads = tx
            .provider_heads(&project.id, &item.id, item.candidate_epoch, &source.sha)
            .await?;
        if input.verdict == ReviewVerdict::Approve {
            evidence_gate(&evidence, &frozen, &authority, &heads)?;
        }
        let content = tx
            .version(&project.id, &run.requirement_id, run.requirement_version)
            .await?
            .ok_or_else(internal)?;
        let proposed_criteria: BTreeSet<_> = input
            .criterion_results
            .iter()
            .map(|r| r.criterion_id.clone())
            .collect();
        let expected_criteria: BTreeSet<String> = if item.role == "ANCHOR" {
            let criteria: Vec<AcceptanceCriterion> =
                serde_json::from_str(&content.acceptance_json).map_err(|_| internal())?;
            criteria.into_iter().map(|c| c.id).collect()
        } else {
            serde_json::from_str::<Vec<String>>(&item.criterion_ids_json)
                .map_err(|_| internal())?
                .into_iter()
                .collect()
        };
        if proposed_criteria.len() != input.criterion_results.len()
            || !proposed_criteria.is_subset(&expected_criteria)
            || input.verdict == ReviewVerdict::Approve && proposed_criteria != expected_criteria
        {
            return Err(invalid("criterion_results"));
        }
        let mut cited: BTreeSet<String> = input.evidence_ids.iter().cloned().collect();
        for criterion in &input.criterion_results {
            if criterion.evidence_ids.len() > 100
                || criterion.conclusion == EvidenceConclusion::Info
            {
                return Err(invalid("criterion_results"));
            }
            if input.verdict == ReviewVerdict::Approve
                && (criterion.conclusion != EvidenceConclusion::Pass
                    || criterion.evidence_ids.is_empty())
            {
                return Err(error(
                    ErrorCode::EvidenceRequired,
                    "Every approved criterion requires an independently verified current result.",
                ));
            }
            cited.extend(criterion.evidence_ids.iter().cloned());
        }
        if input.verdict == ReviewVerdict::Approve {
            cited.extend(
                evidence
                    .iter()
                    .filter(|r| r.verification == "VERIFIED" && head_matches(r, &heads))
                    .map(|r| r.id.clone()),
            );
        }
        if cited.len() > 1000 {
            return Err(limit("evidence_ids"));
        }
        for id in &cited {
            let row = evidence
                .iter()
                .find(|e| &e.id == id && e.verification == "VERIFIED")
                .ok_or_else(|| {
                    error(
                        ErrorCode::EvidenceUnverified,
                        "Review evidence is not verified for this exact candidate.",
                    )
                })?;
            if input.verdict == ReviewVerdict::Approve && !head_matches(row, &heads) {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Review cites a non-current provider result.",
                ));
            }
        }
        let mut findings = tx.open_findings(&project.id, &item.id).await?;
        let mut fingerprints = BTreeSet::new();
        for finding in &input.findings {
            validate_finding(finding)?;
            if !fingerprints.insert(finding.fingerprint.clone()) {
                return Err(invalid("findings.fingerprint"));
            }
        }
        let resolved: BTreeSet<_> = input.resolved_finding_ids.iter().cloned().collect();
        if resolved.len() != input.resolved_finding_ids.len() {
            return Err(invalid("resolved_finding_ids"));
        }
        for id in &resolved {
            let f = findings
                .iter()
                .find(|f| &f.id == id)
                .ok_or_else(not_found)?;
            if f.origin_epoch >= item.candidate_epoch || fingerprints.contains(&f.fingerprint) {
                return Err(error(ErrorCode::InvalidTransition,"Finding resolution requires a distinct repaired candidate and no duplicate report."));
            }
        }
        let review = ReviewRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id.clone(),
            execution_id: execution.id.clone(),
            candidate_epoch: item.candidate_epoch,
            target_sha: source.sha.clone(),
            reviewer_id: actor.principal_id.clone(),
            verdict: enum_text(input.verdict)?,
            summary: safe_execution_summary(&input.summary),
            criterion_results_json: canonical(&input.criterion_results)?,
            created_at_ms: context.now,
        };
        tx.insert_review(&review).await?;
        let mut reported_ids = Vec::new();
        for f in input.findings {
            if let Some(existing) = findings.iter_mut().find(|r| r.fingerprint == f.fingerprint) {
                let severity = enum_text(f.severity)?;
                if severity_rank(&severity) < severity_rank(&existing.severity) {
                    existing.severity = severity;
                    tx.update_finding_severity(&project.id, &existing.id, &existing.severity)
                        .await?;
                }
                tx.link_review_finding(&project.id, &item.id, &review.id, &existing.id, "REPORTED")
                    .await?;
                reported_ids.push(existing.id.clone());
            } else {
                let row = FindingRow {
                    id: new_id(),
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    origin_review_id: review.id.clone(),
                    origin_epoch: item.candidate_epoch,
                    severity: enum_text(f.severity)?,
                    fingerprint: f.fingerprint,
                    location: f.location,
                    description: f.description,
                    reproduction: f.reproduction,
                    status: "OPEN".into(),
                    resolution_review_id: None,
                    resolution_sha: None,
                    created_at_ms: context.now,
                    resolved_at_ms: None,
                };
                tx.insert_finding(&row).await?;
                tx.link_review_finding(&project.id, &item.id, &review.id, &row.id, "REPORTED")
                    .await?;
                reported_ids.push(row.id.clone());
                findings.push(row);
            }
        }
        for row in findings.iter_mut().filter(|r| resolved.contains(&r.id)) {
            row.status = "RESOLVED".into();
            row.resolution_review_id = Some(review.id.clone());
            row.resolution_sha = Some(source.sha.clone());
            row.resolved_at_ms = Some(context.now);
            if !tx.resolve_finding(row).await? {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Finding changed before resolution.",
                ));
            }
            tx.link_review_finding(&project.id, &item.id, &review.id, &row.id, "RESOLVED")
                .await?;
        }
        for id in &cited {
            tx.link_review_evidence(&project.id, &item.id, &review.id, id)
                .await?;
        }
        if tx
            .pending_external_operations(&project.id, &execution.id)
            .await?
            > 0
        {
            return Err(error(
                ErrorCode::ReconciliationRequired,
                "Review external operation is unresolved.",
            ));
        }
        let expected = item.revision;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        item.available_at_ms = context.now;
        let mut ended = None;
        if input.verdict == ReviewVerdict::Approve {
            if findings.iter().any(|r| {
                r.status == "OPEN"
                    && frozen
                        .review
                        .blocking_severities
                        .iter()
                        .any(|s| enum_text(*s).ok().as_ref() == Some(&r.severity))
            }) {
                return Err(error(
                    ErrorCode::FindingUnresolved,
                    "Blocking findings remain open.",
                ));
            }
            let reviewers = tx
                .approved_reviewers(&project.id, &item.id, item.candidate_epoch, &source.sha)
                .await?;
            let mut count = 0;
            for reviewer in reviewers {
                if !contributors.contains(&reviewer)
                    && reviewer_eligible(
                        self.resource_manager.as_deref(),
                        &mut *tx,
                        &project.id,
                        &item,
                        &frozen,
                        &current,
                        &reviewer,
                    )
                    .await?
                {
                    count += 1;
                }
            }
            if count >= frozen.review.min_distinct_approvals {
                if item.role == "ANCHOR" {
                    item.phase = "DELIVER".into();
                    item.state = "APPROVED".into();
                } else {
                    item.state = "DONE".into();
                    ended = Some(context.now);
                }
            } else {
                item.state = "QUEUED".into();
            }
            item.block_reason = None;
        } else {
            item.phase = "DEVELOP".into();
            item.state = "QUEUED".into();
            item.block_reason = Some("FIX_REQUIRED".into());
        }
        execution.state = "SUCCEEDED".into();
        execution.outcome_code = Some(review.verdict.clone());
        execution.summary = Some(review.summary.clone());
        execution.ended_at_ms = Some(context.now);
        if !tx.end_execution(&execution).await?
            || !tx
                .settle_review_work(&item, expected, context.now, ended)
                .await?
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Review changed before commit.",
            ));
        }
        tx.release_execution_resources(&project.id, &execution.id, context.now, "REVIEW_SETTLED")
            .await?;
        let counts = attempt_counts(tx.attempt_facts(&project.id, &item.id).await?)?;
        let result = ReviewResult {
            review: Review {
                id: review.id.clone(),
                project_id: project.id.clone(),
                execution_id: execution.id.clone(),
                work_item_id: item.id.clone(),
                candidate_epoch: item.candidate_epoch.to_string(),
                target_sha: source.sha,
                reviewer_id: actor.principal_id.clone(),
                verdict: input.verdict,
                summary: review.summary,
                criterion_results: input.criterion_results,
                finding_ids: reported_ids,
                resolved_finding_ids: resolved.into_iter().collect(),
                created_at: dt(context.now)?,
            },
            findings: findings
                .iter()
                .map(finding_dto)
                .collect::<ControlResult<_>>()?,
            work_item: work_dto(
                &item,
                dep_rows.into_iter().map(|(id, _, _)| id).collect(),
                counts,
                None,
            )?,
        };
        let event=context.event(&project.id,"REVIEW",&review.id,"REVIEW_SUBMITTED",json!({"work_item_id":item.id,"verdict":review.verdict,"candidate_epoch":item.candidate_epoch.to_string(),"state":item.state,"phase":item.phase}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Manual owner acceptance is an authorization record, not a merge or release.
    pub async fn delivery_prepare(
        &self,
        actor: &AuthContext,
        input: DeliveryPrepare,
    ) -> ControlResult<ApiSuccess<Delivery>> {
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let mut read = self.store.begin_read().await?;
        authorize(&mut *read, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut *read, actor, &input.project_id, &input.run_id).await?;
        if let Some(r) = context.replay(&mut *read).await? {
            read.commit().await?;
            return Ok(r);
        }
        let run = read
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        if run.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(ErrorCode::RevisionConflict, "Run revision changed."));
        }
        let open = read.open_delivery(&input.project_id, &run.id).await?;
        if let Some(d) = open {
            read.commit().await?;
            if d.state == "UNKNOWN"
                && d.mode != "MANUAL_ACCEPT"
                && d.observed_sha.is_some()
                && d.external_ref.is_some()
            {
                return self.reauthorize_observed_delivery(actor, input, d).await;
            }
            return Err(delivery_gate_error(
                "An unresolved authorization already exists.",
            ));
        }
        read.commit().await?;
        let proof = self
            .delivery_proof(
                actor,
                &input.project_id,
                &run.id,
                &input.candidate_sha,
                &input.expected_target_sha,
                input.mode,
            )
            .await?;
        let mut no_effect_token = None;
        if input.mode != DeliveryMode::ManualAccept {
            let manager = self.delivery_manager.as_ref().ok_or_else(|| {
                delivery_gate_error("Trusted external delivery provider required.")
            })?;
            if !manager.supports_mode(input.mode) {
                return Err(delivery_gate_error(
                    "Trusted authority does not support requested mode.",
                ));
            }
            manager
                .verify_target(
                    &proof.project.repository_url,
                    &proof.project.target_ref,
                    &input.expected_target_sha,
                    &input.candidate_sha,
                )
                .await?;
            if input.mode == DeliveryMode::VerifiedMerge {
                no_effect_token = manager
                    .capture_no_effect_token(
                        &proof.project.repository_url,
                        &proof.project.target_ref,
                        &input.expected_target_sha,
                        &input.candidate_sha,
                    )
                    .await?;
            }
        }
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut *tx, actor, &input.project_id, &input.run_id).await?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        delivery_gate(self.resource_manager.as_deref(), &mut *tx, &proof).await?;
        if proof.run.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(ErrorCode::RevisionConflict, "Run revision changed."));
        }
        if tx
            .open_delivery(&input.project_id, &run.id)
            .await?
            .is_some()
        {
            return Err(delivery_gate_error(
                "An unresolved authorization already exists.",
            ));
        }
        let row = DeliveryRow {
            id: new_id(),
            project_id: input.project_id.clone(),
            run_id: run.id.clone(),
            work_item_id: proof.item.id.clone(),
            candidate_epoch: proof.item.candidate_epoch,
            candidate_sha: input.candidate_sha,
            target_ref: proof.project.target_ref.clone(),
            expected_target_sha: input.expected_target_sha,
            mode: enum_text(input.mode)?,
            state: "AUTHORIZED".into(),
            authorized_by: actor.principal_id.clone(),
            confirmed_by: None,
            external_ref: None,
            observed_sha: None,
            reason: canonical(&audit_reason(&input.reason))?,
            revision: 1,
            created_at_ms: context.now,
            updated_at_ms: context.now,
            ended_at_ms: None,
        };
        tx.insert_delivery(&row).await?;
        if input.mode != DeliveryMode::ManualAccept {
            let artifacts = if input.mode == DeliveryMode::VerifiedRelease {
                approved_artifacts(&mut *tx, &row, &proof).await?
            } else {
                vec![]
            };
            let summary = canonical(
                &json!({"expected_artifact_sha256":artifacts,"authorized_at_ms":row.created_at_ms,"no_effect_token":no_effect_token}),
            )?;
            let hash=digest(canonical(&json!({"project_id":row.project_id,"run_id":row.run_id,"candidate_epoch":row.candidate_epoch,"candidate_sha":row.candidate_sha,"target_ref":row.target_ref,"expected_target_sha":row.expected_target_sha,"mode":row.mode,"authorization":summary}))?.as_bytes());
            tx.insert_delivery_operation(&row, &hash, &summary).await?;
        }
        let result = delivery_dto(&row)?;
        let event=context.event(&row.project_id,"DELIVERY",&row.id,"DELIVERY_AUTHORIZED",json!({"mode":row.mode,"candidate_sha":row.candidate_sha,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    /// Explicit new OWNER authorization of an already observed exact external result.
    /// The original historical operation remains immutable; no external action is replayed.
    async fn reauthorize_observed_delivery(
        &self,
        actor: &AuthContext,
        input: DeliveryPrepare,
        initial: DeliveryRow,
    ) -> ControlResult<ApiSuccess<Delivery>> {
        let ctx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        if enum_text(input.mode)? != initial.mode
            || input.candidate_sha != initial.candidate_sha
            || input.expected_target_sha != initial.expected_target_sha
        {
            return Err(delivery_gate_error(
                "Reauthorization must name original exact intent.",
            ));
        }
        let observed = initial.observed_sha.as_ref().ok_or_else(internal)?;
        let manager = self
            .delivery_manager
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted delivery provider required."))?;
        let mut read = self.store.begin_read().await?;
        authorize(&mut *read, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut *read, actor, &input.project_id, &input.run_id).await?;
        let project = read
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound = read
            .run_by_id(&project.id, &initial.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound.repository_base_json)?;
        let op = read
            .delivery_operation(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(internal)?;
        read.commit().await?;
        if op.0 != "SUCCEEDED" || op.2 != initial.external_ref {
            return Err(delivery_gate_error("No verified historical delivery fact."));
        }
        let summary: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let artifacts: Vec<String> =
            serde_json::from_value(summary["expected_artifact_sha256"].clone())
                .map_err(|_| internal())?;
        let fact = if input.mode == DeliveryMode::VerifiedMerge {
            manager
                .observe_merge(
                    &project.repository_url,
                    &initial.target_ref,
                    &initial.expected_target_sha,
                    &initial.candidate_sha,
                )
                .await?
        } else {
            let release_id = initial
                .external_ref
                .as_deref()
                .and_then(|v| v.strip_prefix("github-release:"))
                .ok_or_else(internal)?;
            manager
                .observe_release(
                    &project.repository_url,
                    &initial.target_ref,
                    &initial.expected_target_sha,
                    &initial.candidate_sha,
                    &co_partner_infrastructure::ReleaseExpectation {
                        release_id: release_id.into(),
                        authorized_at_ms: summary["authorized_at_ms"]
                            .as_i64()
                            .ok_or_else(internal)?,
                        artifact_sha256: artifacts.clone(),
                    },
                )
                .await?
        };
        if fact.repository_url != project.repository_url
            || fact.target_ref != initial.target_ref
            || fact.expected_target_sha != initial.expected_target_sha
            || fact.candidate_sha != initial.candidate_sha
            || fact.observed_sha != *observed
            || Some(&fact.provider_ref) != initial.external_ref.as_ref()
            || fact.artifact_digests != artifacts
        {
            return Err(delivery_gate_error(
                "Current external result differs from recorded fact.",
            ));
        }
        let proof = self
            .delivery_proof(
                actor,
                &input.project_id,
                &input.run_id,
                &input.candidate_sha,
                observed,
                input.mode,
            )
            .await?;
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut *tx, actor, &input.project_id, &input.run_id).await?;
        if let Some(result) = ctx.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial
            || proof.run.revision
                != positive_integer(&input.expected_revision, "expected_revision")?
            || proof.item.candidate_epoch != row.candidate_epoch
        {
            return Err(delivery_gate_error("Delivery or run changed."));
        }
        delivery_gate(self.resource_manager.as_deref(), &mut *tx, &proof).await?;
        if input.mode == DeliveryMode::VerifiedRelease
            && approved_artifacts(&mut *tx, &row, &proof).await? != artifacts
        {
            return Err(delivery_gate_error("Approved artifacts changed."));
        }
        let expected = row.revision;
        row.revision += 1;
        row.authorized_by = actor.principal_id.clone();
        row.state = "AUTHORIZED".into();
        row.updated_at_ms = ctx.now;
        row.reason = canonical(&audit_reason(&input.reason))?;
        if !tx.reauthorize_delivery(&row, expected).await? {
            return Err(delivery_gate_error("Delivery changed."));
        }
        let result = delivery_dto(&row)?;
        let event=ctx.event(&row.project_id,"DELIVERY",&row.id,"OBSERVED_DELIVERY_REAUTHORIZED",json!({"observed_sha":row.observed_sha,"previous_authorized_by":initial.authorized_by,"reason":audit_reason(&input.reason)}));
        let response = ctx.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn delivery_confirm(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        {
            let mut read = self.store.begin_read().await?;
            authorize(&mut *read, actor, &input.project_id, &["OWNER"]).await?;
            if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
                check_delivery_capabilities(&mut *read, actor, &input.project_id, &d.run_id)
                    .await?;
            }
            if let Some(result) = context.replay(&mut *read).await? {
                read.commit().await?;
                return Ok(result);
            }
            let row = read
                .delivery(&input.project_id, &input.delivery_id)
                .await?
                .ok_or_else(not_found)?;
            read.commit().await?;
            if row.mode != "MANUAL_ACCEPT" {
                return self.confirm_external_delivery(actor, input, row).await;
            }
        }
        if input.outcome == DeliveryOutcome::Unknown {
            return Err(delivery_gate_error("MANUAL_ACCEPT cannot produce unknown external side effects; use FAILED or ACCEPTED."));
        }
        if input.external_ref.is_some() {
            return Err(delivery_gate_error(
                "Unverified external references are not accepted for manual delivery.",
            ));
        }
        let mut read = self.store.begin_read().await?;
        authorize(&mut *read, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut *read, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(r) = context.replay(&mut *read).await? {
            read.commit().await?;
            return Ok(r);
        }
        let initial = read
            .delivery(&input.project_id, &input.delivery_id)
            .await?
            .ok_or_else(not_found)?;
        if initial.mode != "MANUAL_ACCEPT" || initial.state != "AUTHORIZED" {
            return Err(delivery_gate_error(
                "Current manual authorization required.",
            ));
        }
        if initial.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(
                ErrorCode::RevisionConflict,
                "Delivery revision changed.",
            ));
        }
        read.commit().await?;
        let proof = if input.outcome == DeliveryOutcome::Accepted {
            if input.observed_sha.as_ref() != Some(&initial.candidate_sha) {
                return Err(error(
                    ErrorCode::CandidateMismatch,
                    "Manual acceptance must explicitly name the authorized candidate.",
                ));
            }
            Some(
                self.delivery_proof(
                    actor,
                    &input.project_id,
                    &initial.run_id,
                    &initial.candidate_sha,
                    &initial.expected_target_sha,
                    DeliveryMode::ManualAccept,
                )
                .await?,
            )
        } else {
            if input.observed_sha.is_some() || !input.evidence_ids.is_empty() {
                return Err(invalid("evidence_ids"));
            }
            None
        };
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = tx.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut *tx, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        let mut row = tx
            .delivery(&input.project_id, &input.delivery_id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial {
            return Err(delivery_gate_error("Delivery changed during verification."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        let expected = row.revision;
        row.revision = expected.checked_add(1).ok_or_else(internal)?;
        row.state = enum_text(input.outcome)?;
        row.confirmed_by = Some(actor.principal_id.clone());
        row.observed_sha = input.observed_sha;
        row.reason = canonical(&audit_reason(&input.reason))?;
        row.updated_at_ms = context.now;
        row.ended_at_ms = if input.outcome == DeliveryOutcome::Unknown {
            None
        } else {
            Some(context.now)
        };
        if let Some(proof) = proof {
            delivery_gate(self.resource_manager.as_deref(), &mut *tx, &proof).await?;
            if !tx
                .roles(&row.project_id, &row.authorized_by)
                .await?
                .iter()
                .any(|r| r == "OWNER")
                || !tx
                    .principal(&row.authorized_by)
                    .await?
                    .is_some_and(|p| p.enabled)
            {
                return Err(delivery_gate_error(
                    "Original authorization no longer valid.",
                ));
            }
            let evidence = tx
                .candidate_evidence(
                    &row.project_id,
                    &row.work_item_id,
                    row.candidate_epoch,
                    &row.candidate_sha,
                )
                .await?;
            let heads = tx
                .provider_heads(
                    &row.project_id,
                    &row.work_item_id,
                    row.candidate_epoch,
                    &row.candidate_sha,
                )
                .await?;
            let ids: BTreeSet<_> = input.evidence_ids.iter().cloned().collect();
            if ids.len() != input.evidence_ids.len() || ids.len() > 1000 {
                return Err(invalid("evidence_ids"));
            }
            for id in &ids {
                if !evidence
                    .iter()
                    .any(|e| &e.id == id && e.verification == "VERIFIED" && head_matches(e, &heads))
                {
                    return Err(delivery_gate_error(
                        "Delivery evidence is not current and independently verified.",
                    ));
                }
            }
            // Persist the evidence actually used, regardless of whether the owner lists it.
            for e in evidence
                .iter()
                .filter(|e| e.verification == "VERIFIED" && head_matches(e, &heads))
            {
                tx.link_delivery_evidence(&row, &e.id).await?;
            }
            if !tx
                .finish_delivery_run(&proof.run, &proof.item, context.now)
                .await?
            {
                return Err(delivery_gate_error("Run changed before completion."));
            }
            run = tx
                .run_by_id(&row.project_id, &row.run_id)
                .await?
                .ok_or_else(internal)?;
        }
        if !tx.settle_delivery(&row, expected).await? {
            return Err(delivery_gate_error("Delivery changed before commit."));
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event=context.event(&row.project_id,"DELIVERY",&row.id,"DELIVERY_CONFIRMED",json!({"state":row.state,"mode":row.mode,"observed_sha":row.observed_sha,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    async fn reconcile_external_no_effect(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
        initial: DeliveryRow,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        let ctx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        if input.observed_sha.is_some()
            || input.external_ref.is_some()
            || !input.evidence_ids.is_empty()
            || initial.mode != "VERIFIED_MERGE"
            || initial.observed_sha.is_some()
            || initial.external_ref.is_some()
        {
            return Err(delivery_gate_error(
                "No-effect reconciliation must not contradict observed external facts.",
            ));
        }
        let mut read = self.store.begin_read().await?;
        authorize(&mut *read, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut *read, actor, &input.project_id, &d.run_id).await?;
        }
        let project = read
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound = read
            .run_by_id(&project.id, &initial.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound.repository_base_json)?;
        let op = read
            .delivery_operation(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(internal)?;
        read.commit().await?;
        if !matches!(op.0.as_str(), "INTENDED" | "UNKNOWN") || op.2.is_some() {
            return Err(delivery_gate_error("Actual effect already observed."));
        }
        let summary: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let token = summary["no_effect_token"].as_str().ok_or_else(|| {
            delivery_gate_error(
                "No trusted append-only no-effect baseline available; hold remains.",
            )
        })?;
        self.delivery_manager
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted reconciliation provider required."))?
            .verify_no_effect(
                &project.repository_url,
                &initial.target_ref,
                &initial.expected_target_sha,
                &initial.candidate_sha,
                token,
            )
            .await?;
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = tx.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut *tx, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(result) = ctx.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial
            || tx
                .delivery_operation(&row.project_id, &row.id)
                .await?
                .as_ref()
                != Some(&op)
        {
            return Err(delivery_gate_error("Delivery or external intent changed."));
        }
        let expected = row.revision;
        row.revision += 1;
        row.state = "FAILED".into();
        row.confirmed_by = Some(actor.principal_id.clone());
        row.updated_at_ms = ctx.now;
        row.ended_at_ms = Some(ctx.now);
        row.reason = canonical(&audit_reason(&input.reason))?;
        let summary = canonical(
            &json!({"authorization":summary,"fact":"NO_TARGET_EFFECT","observed_at_ms":ctx.now}),
        )?;
        if !tx
            .record_delivery_operation(&row, "FAILED", None, &summary)
            .await?
            || !tx.settle_delivery(&row, expected).await?
        {
            return Err(delivery_gate_error("External reconciliation changed."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        if run.state == "CANCELLING"
            && tx
                .pending_run_reconciliation(&row.project_id, &row.run_id)
                .await?
                .is_empty()
        {
            let revision = run.revision;
            run.revision += 1;
            run.state = "CANCELLED".into();
            run.ended_at_ms = Some(ctx.now);
            if !tx.set_run_control(&run, revision, ctx.now).await? {
                return Err(delivery_gate_error("Run changed."));
            }
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event = ctx.event(
            &row.project_id,
            "DELIVERY",
            &row.id,
            "EXTERNAL_NO_EFFECT_CONFIRMED",
            json!({"state":row.state,"reason":audit_reason(&input.reason)}),
        );
        let response = ctx.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    /// Observe an external result, persist the factual receipt even when current
    /// authorization/evidence is no longer sufficient to accept the run.
    async fn confirm_external_delivery(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
        initial: DeliveryRow,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        let ctx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        let revision = positive_integer(&input.expected_revision, "expected_revision")?;
        if !matches!(initial.state.as_str(), "AUTHORIZED" | "UNKNOWN")
            || initial.revision != revision
        {
            return Err(delivery_gate_error(
                "External delivery intent is not current.",
            ));
        }
        if input.outcome == DeliveryOutcome::Failed {
            return self
                .reconcile_external_no_effect(actor, input, initial)
                .await;
        }
        let mut pre = self.store.begin_read().await?;
        authorize(&mut *pre, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut *pre, actor, &input.project_id, &initial.run_id).await?;
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound = pre
            .run_by_id(&project.id, &initial.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound.repository_base_json)?;
        let op = pre
            .delivery_operation(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(internal)?;
        pre.commit().await?;
        let previous: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let artifacts: Vec<String> =
            serde_json::from_value(previous["expected_artifact_sha256"].clone())
                .map_err(|_| internal())?;
        let authorized_at = previous["authorized_at_ms"].as_i64().ok_or_else(internal)?;
        let mode: DeliveryMode =
            serde_json::from_value(json!(initial.mode)).map_err(|_| internal())?;
        let mut observed = None;
        let mut proof = None;
        if input.outcome == DeliveryOutcome::Accepted {
            let manager = self.delivery_manager.as_ref().ok_or_else(|| {
                delivery_gate_error("Trusted external delivery manager required.")
            })?;
            let fact = if mode == DeliveryMode::VerifiedMerge {
                if input.external_ref.is_some() {
                    return Err(invalid("external_ref"));
                }
                manager
                    .observe_merge(
                        &project.repository_url,
                        &initial.target_ref,
                        &initial.expected_target_sha,
                        &initial.candidate_sha,
                    )
                    .await?
            } else {
                let release_id = input
                    .external_ref
                    .as_deref()
                    .and_then(|v| v.strip_prefix("github-release:"))
                    .ok_or_else(|| invalid("external_ref"))?;
                manager
                    .observe_release(
                        &project.repository_url,
                        &initial.target_ref,
                        &initial.expected_target_sha,
                        &initial.candidate_sha,
                        &co_partner_infrastructure::ReleaseExpectation {
                            release_id: release_id.into(),
                            authorized_at_ms: authorized_at,
                            artifact_sha256: artifacts.clone(),
                        },
                    )
                    .await?
            };
            if fact.repository_url != project.repository_url
                || fact.target_ref != initial.target_ref
                || fact.expected_target_sha != initial.expected_target_sha
                || fact.candidate_sha != initial.candidate_sha
                || fact.artifact_digests != artifacts
                || !(matches!(fact.observed_sha.len(), 40 | 64)
                    && fact
                        .observed_sha
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
            {
                return Err(delivery_gate_error("Trusted delivery proof mismatch."));
            }
            // Independent durable observation before potentially slow current CI/Git checks.
            // A crash/timeout/revocation after this commit cannot erase an actual external effect.
            let mut fact_tx = self.store.begin_write().await?;
            let mut fact_row = fact_tx
                .delivery(&initial.project_id, &initial.id)
                .await?
                .ok_or_else(not_found)?;
            if fact_row.candidate_epoch != initial.candidate_epoch
                || fact_row.candidate_sha != initial.candidate_sha
                || fact_row.mode != initial.mode
                || fact_row.target_ref != initial.target_ref
                || fact_row.expected_target_sha != initial.expected_target_sha
            {
                return Err(delivery_gate_error("Observed effect scope changed."));
            }
            let current_op = fact_tx
                .delivery_operation(&initial.project_id, &initial.id)
                .await?
                .ok_or_else(internal)?;
            if current_op.0 == "SUCCEEDED" {
                if current_op.2.as_ref() != Some(&fact.provider_ref) {
                    return Err(delivery_gate_error(
                        "Conflicting historical external effect.",
                    ));
                }
            } else {
                fact_row.updated_at_ms = Utc::now().timestamp_millis();
                let summary = canonical(
                    &json!({"expected_artifact_sha256":artifacts,"authorized_at_ms":authorized_at,"observed_sha":fact.observed_sha,"provider_ref":fact.provider_ref,"fact":"OBSERVED","observed_at_ms":fact_row.updated_at_ms}),
                )?;
                if !fact_tx
                    .record_delivery_operation(
                        &fact_row,
                        "SUCCEEDED",
                        Some(&fact.provider_ref),
                        &summary,
                    )
                    .await?
                {
                    return Err(delivery_gate_error("External operation identity changed."));
                }
                fact_tx
                    .insert_event(&ctx.event(
                        &initial.project_id,
                        "DELIVERY",
                        &initial.id,
                        "EXTERNAL_FACT_RECORDED",
                        json!({"provider_ref":fact.provider_ref,"observed_sha":fact.observed_sha}),
                    ))
                    .await?;
            }
            fact_tx.commit().await?;
            // An invalid caller assertion must not override independently observed fact.
            if input.observed_sha.as_ref() == Some(&fact.observed_sha)
                && initial.state == "AUTHORIZED"
            {
                proof = self
                    .delivery_proof(
                        actor,
                        &initial.project_id,
                        &initial.run_id,
                        &initial.candidate_sha,
                        &fact.observed_sha,
                        mode,
                    )
                    .await
                    .ok();
            }
            if proof.is_some() {
                let check = if mode == DeliveryMode::VerifiedMerge {
                    manager
                        .observe_merge(
                            &project.repository_url,
                            &initial.target_ref,
                            &initial.expected_target_sha,
                            &initial.candidate_sha,
                        )
                        .await
                } else {
                    let release_id = input
                        .external_ref
                        .as_deref()
                        .and_then(|v| v.strip_prefix("github-release:"))
                        .ok_or_else(|| invalid("external_ref"))?;
                    manager
                        .observe_release(
                            &project.repository_url,
                            &initial.target_ref,
                            &initial.expected_target_sha,
                            &initial.candidate_sha,
                            &co_partner_infrastructure::ReleaseExpectation {
                                release_id: release_id.into(),
                                authorized_at_ms: authorized_at,
                                artifact_sha256: artifacts.clone(),
                            },
                        )
                        .await
                };
                if check.as_ref().ok() != Some(&fact) {
                    proof = None;
                }
            }
            observed = Some(fact);
        } else if input.observed_sha.is_some()
            || input.external_ref.is_some()
            || !input.evidence_ids.is_empty()
        {
            return Err(invalid("observed_sha"));
        }
        let mut tx = self.store.begin_write().await?;
        let still_authorized = authorize(&mut *tx, actor, &input.project_id, &["OWNER"])
            .await
            .is_ok()
            && check_delivery_capabilities(&mut *tx, actor, &input.project_id, &initial.run_id)
                .await
                .is_ok();
        if !still_authorized && observed.is_none() {
            return Err(error(
                ErrorCode::Forbidden,
                "Owner authorization no longer current.",
            ));
        }
        if let Some(result) = ctx.replay(&mut *tx).await? {
            if !still_authorized {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Owner authorization no longer current.",
                ));
            }
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        let unchanged = row == initial;
        if !unchanged
            && (row.mode != initial.mode
                || row.candidate_sha != initial.candidate_sha
                || row.candidate_epoch != initial.candidate_epoch
                || row.expected_target_sha != initial.expected_target_sha
                || row.target_ref != initial.target_ref
                || !matches!(row.state.as_str(), "AUTHORIZED" | "UNKNOWN"))
        {
            return Err(delivery_gate_error(
                "Delivery scope changed during observation.",
            ));
        }
        let settle_revision = row.revision;
        let mut can_accept = false;
        if let Some(p) = proof.as_ref() {
            can_accept = still_authorized
                && p.item.candidate_epoch == row.candidate_epoch
                && p.item.id == row.work_item_id
                && unchanged
                && delivery_gate(self.resource_manager.as_deref(), &mut *tx, p)
                    .await
                    .is_ok()
                && tx
                    .roles(&row.project_id, &row.authorized_by)
                    .await?
                    .iter()
                    .any(|r| r == "OWNER")
                && tx
                    .principal(&row.authorized_by)
                    .await?
                    .is_some_and(|p| p.enabled);
        }
        let evidence = tx
            .candidate_evidence(
                &row.project_id,
                &row.work_item_id,
                row.candidate_epoch,
                &row.candidate_sha,
            )
            .await?;
        let heads = tx
            .provider_heads(
                &row.project_id,
                &row.work_item_id,
                row.candidate_epoch,
                &row.candidate_sha,
            )
            .await?;
        let ids: BTreeSet<_> = input.evidence_ids.iter().collect();
        if ids.len() != input.evidence_ids.len()
            || ids.len() > 1000
            || ids.iter().any(|id| {
                !evidence.iter().any(|e| {
                    &e.id == *id && e.verification == "VERIFIED" && head_matches(e, &heads)
                })
            })
        {
            can_accept = false;
        }
        if mode == DeliveryMode::VerifiedRelease
            && if let Some(p) = proof.as_ref() {
                approved_artifacts(&mut *tx, &row, p).await.ok().as_ref() != Some(&artifacts)
            } else {
                true
            }
        {
            can_accept = false;
        }
        row.revision += 1;
        row.updated_at_ms = ctx.now;
        row.state = if can_accept { "ACCEPTED" } else { "UNKNOWN" }.into();
        if let Some(fact) = observed {
            row.observed_sha = Some(fact.observed_sha);
            row.external_ref = Some(fact.provider_ref);
        } else {
            let current_op = tx
                .delivery_operation(&row.project_id, &row.id)
                .await?
                .ok_or_else(internal)?;
            if current_op.0 == "SUCCEEDED" {
                let summary: Value = serde_json::from_str(&current_op.1).map_err(|_| internal())?;
                row.observed_sha = summary["observed_sha"].as_str().map(str::to_owned);
                row.external_ref = current_op.2;
            } else if !tx
                .record_delivery_operation(&row, "UNKNOWN", None, &current_op.1)
                .await?
            {
                return Err(delivery_gate_error("External operation changed."));
            }
        }
        let current_run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        let cancelled_effect = still_authorized
            && current_run.state == "CANCELLING"
            && row.observed_sha.is_some()
            && row.external_ref.is_some();
        if cancelled_effect {
            can_accept = false;
            row.state = "CANCELLED".into();
        }
        row.reason = canonical(&audit_reason(&input.reason))?;
        row.confirmed_by = (can_accept || cancelled_effect).then(|| actor.principal_id.clone());
        row.ended_at_ms = (can_accept || cancelled_effect).then_some(ctx.now);
        if can_accept {
            let p = proof.as_ref().ok_or_else(internal)?;
            for e in evidence
                .iter()
                .filter(|e| e.verification == "VERIFIED" && head_matches(e, &heads))
            {
                tx.link_delivery_evidence(&row, &e.id).await?;
            }
            if !tx.finish_delivery_run(&p.run, &p.item, ctx.now).await? {
                return Err(delivery_gate_error("Run changed."));
            }
        }
        if !tx.settle_delivery(&row, settle_revision).await? {
            return Err(delivery_gate_error("Delivery changed."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        if cancelled_effect
            && tx
                .pending_run_reconciliation(&row.project_id, &row.run_id)
                .await?
                .is_empty()
        {
            let rev = run.revision;
            run.revision += 1;
            run.state = "CANCELLED".into();
            run.ended_at_ms = Some(ctx.now);
            if !tx.set_run_control(&run, rev, ctx.now).await? {
                return Err(delivery_gate_error(
                    "Run changed before cancellation completion.",
                ));
            }
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event=ctx.event(&row.project_id,"DELIVERY",&row.id,if cancelled_effect{"EXTERNAL_EFFECT_AFTER_CANCELLATION"}else{"EXTERNAL_DELIVERY_OBSERVED"},json!({"state":row.state,"observed_sha":row.observed_sha,"provider_ref":row.external_ref,"accepted":can_accept,"cancelled_effect":cancelled_effect}));
        let response = ctx.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        if !still_authorized {
            return Err(error(
                ErrorCode::Forbidden,
                "Owner authorization no longer current.",
            ));
        }
        Ok(response)
    }

    async fn delivery_proof(
        &self,
        actor: &AuthContext,
        project_id: &str,
        run_id: &str,
        sha: &str,
        target: &str,
        mode: DeliveryMode,
    ) -> ControlResult<DeliveryProof> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, project_id, &["OWNER"]).await?;
        let project = tx.project(project_id).await?.ok_or_else(not_found)?;
        let run = tx
            .run_by_id(project_id, run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let item = tx
            .work_row(project_id, &run.delivery_item_id)
            .await?
            .ok_or_else(internal)?;
        if !project.enabled
            || run.state != "ACTIVE"
            || !run.base_verified
            || item.state != "APPROVED"
            || item.phase != "DELIVER"
            || item.role != "ANCHOR"
            || item.candidate_sha.as_deref() != Some(sha)
        {
            return Err(delivery_gate_error(
                "Run and exact anchor candidate are not eligible.",
            ));
        }
        let source = tx
            .candidate_source(project_id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        let frozen = policy_dto(
            &tx.policy(project_id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(project_id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let deps = tx
            .dependency_outputs(project_id, run_id, &item.id)
            .await?
            .into_iter()
            .map(|(_, sha, state)| {
                if state == "DONE" {
                    sha.ok_or_else(internal)
                } else {
                    Err(delivery_gate_error("Unfinished dependency."))
                }
            })
            .collect::<ControlResult<Vec<_>>>()?;
        tx.commit().await?;
        if !frozen.delivery.allowed_modes.contains(&mode)
            || !current.delivery.allowed_modes.contains(&mode)
        {
            return Err(delivery_gate_error(
                "Mode not allowed by frozen/current policy.",
            ));
        }
        let git = self
            .git
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted Git required."))?;
        let git_proof = git
            .verify_candidate(
                &project.repository_url,
                &project.target_ref,
                &run.base_sha,
                &source.work_ref,
                sha,
                &deps,
            )
            .await?;
        if git_proof.base_sha != run.base_sha
            || git_proof.candidate_sha != sha
            || git_proof.work_ref != source.work_ref
            || git_proof.dependency_shas != deps
        {
            return Err(delivery_gate_error("Candidate proof mismatch."));
        }
        validate_candidate_paths(&item, &current, &git_proof)?;
        let authority = self
            .refresh_authority(actor, &project, &item, &frozen)
            .await?;
        let current_authority = if current == frozen {
            authority.clone()
        } else {
            self.refresh_authority(actor, &project, &item, &current)
                .await?
        };
        // Observe exact target last, after evidence and immutable source verification.
        let actual = git
            .verify_base(&project.repository_url, &project.target_ref, &run.base_sha)
            .await?;
        validate_base_proof(&run.base_sha, &actual)?;
        if actual.target_sha != target {
            return Err(delivery_gate_error("Trusted target reference changed."));
        }
        Ok(DeliveryProof {
            project,
            run,
            item,
            source,
            frozen,
            current,
            authority,
            current_authority,
            deps,
        })
    }

    pub async fn requirement_pause(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.set_run_paused(actor, input, true).await
    }
    pub async fn requirement_resume(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.set_run_paused(actor, input, false).await
    }
    async fn set_run_paused(
        &self,
        actor: &AuthContext,
        input: RunControl,
        pause: bool,
    ) -> ControlResult<ApiSuccess<Run>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "DISPATCHER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            if pause {
                "co_partner_requirement_pause"
            } else {
                "co_partner_requirement_resume"
            },
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if run.revision != expected {
            return Err(conflict(run.revision));
        }
        if pause && run.state != "ACTIVE" || !pause && run.state != "PAUSED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Run cannot transition.",
            ));
        }
        if !pause
            && !tx
                .project(&input.project_id)
                .await?
                .ok_or_else(not_found)?
                .enabled
        {
            return Err(error(ErrorCode::InvalidTransition, "Project disabled."));
        }
        run.state = if pause { "PAUSED" } else { "ACTIVE" }.into();
        run.revision += 1;
        if !tx.set_run_control(&run, expected, context.now).await? {
            return Err(conflict(expected));
        }
        let result = run_dto(&run)?;
        let event = context.event(
            &run.project_id,
            "RUN",
            &run.id,
            if pause { "RUN_PAUSED" } else { "RUN_RESUMED" },
            json!({"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn requirement_cancel(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<RunCancelResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_cancel",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if run.revision != expected {
            return Err(conflict(run.revision));
        }
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED") {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Run cannot be cancelled.",
            ));
        }
        let items = tx.run_items(&run.project_id, &run.id).await?;
        let ids: BTreeSet<_> = items.iter().map(|w| w.id.clone()).collect();
        let live = tx
            .live_executions(None, Some(&run.project_id))
            .await?
            .into_iter()
            .filter(|e| ids.contains(&e.work_item_id))
            .collect();
        revoke_executions(&mut *tx, &context, live).await?;
        for mut w in tx.run_items(&run.project_id, &run.id).await? {
            if !matches!(w.state.as_str(), "DONE" | "CANCELLED") {
                cancel_work(&mut *tx, &context, &mut w).await?;
            }
        }
        if let Some(mut d) = tx.open_delivery(&run.project_id, &run.id).await? {
            if d.state == "AUTHORIZED" {
                let rev = d.revision;
                let manual = d.mode == "MANUAL_ACCEPT";
                d.state = if manual { "CANCELLED" } else { "UNKNOWN" }.into();
                d.revision += 1;
                d.ended_at_ms = manual.then_some(context.now);
                d.updated_at_ms = context.now;
                if !tx.settle_delivery(&d, rev).await? {
                    return Err(conflict(rev));
                }
            }
        }
        let pending = tx
            .pending_run_reconciliation(&run.project_id, &run.id)
            .await?;
        run.state = if pending.is_empty() {
            "CANCELLED"
        } else {
            "CANCELLING"
        }
        .into();
        run.revision += 1;
        run.ended_at_ms = if pending.is_empty() {
            Some(context.now)
        } else {
            None
        };
        if !tx.set_run_control(&run, expected, context.now).await? {
            return Err(conflict(expected));
        }
        let result = RunCancelResult {
            run: run_dto(&run)?,
            outstanding_reconciliation_ids: pending,
        };
        let event = context.event(
            &run.project_id,
            "RUN",
            &run.id,
            "RUN_CANCEL_REQUESTED",
            json!({"state":run.state,"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn work_item_pause(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "pause").await
    }
    pub async fn work_item_resume(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "resume").await
    }
    pub async fn work_item_cancel(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "cancel").await
    }
    async fn control_work(
        &self,
        actor: &AuthContext,
        input: WorkControl,
        action: &str,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        let mut tx = self.store.begin_write().await?;
        let roles = if action == "cancel" {
            vec!["OWNER"]
        } else {
            vec!["OWNER", "DISPATCHER"]
        };
        authorize(&mut *tx, actor, &input.project_id, &roles).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let tool = match action {
            "pause" => "co_partner_work_item_pause",
            "resume" => "co_partner_work_item_resume",
            "cancel" => "co_partner_work_item_cancel",
            _ => return Err(internal()),
        };
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            tool,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut w = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if w.revision != expected {
            return Err(conflict(w.revision));
        }
        let run = tx
            .run_by_id(&w.project_id, &w.run_id)
            .await?
            .ok_or_else(internal)?;
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            || matches!(w.state.as_str(), "DONE" | "CANCELLED")
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Work item cannot transition.",
            ));
        }
        let live: Vec<_> = tx
            .live_executions(None, Some(&w.project_id))
            .await?
            .into_iter()
            .filter(|e| e.work_item_id == w.id)
            .collect();
        if action != "cancel" && !live.is_empty() {
            return Err(error(
                ErrorCode::ActiveExecution,
                "Active lease cannot be paused or resumed.",
            ));
        }
        match action {
            "pause" => {
                if !tx
                    .pending_item_reconciliation(&w.project_id, &w.id)
                    .await?
                    .is_empty()
                {
                    return Err(error(
                        ErrorCode::ReconciliationRequired,
                        "Pending reconciliation cannot be paused; pause the run instead.",
                    ));
                }

                if !matches!(w.state.as_str(), "QUEUED" | "RETRY_WAIT" | "BLOCKED") {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Work item cannot be paused.",
                    ));
                }
                w.paused_from = Some(w.state.clone());
                w.state = "PAUSED".into();
                w.revision += 1;
                if !tx.set_work_control(&w, expected, context.now, None).await? {
                    return Err(conflict(expected));
                }
            }
            "resume" => {
                if !matches!(w.state.as_str(), "PAUSED" | "RETRY_WAIT" | "BLOCKED") {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Work item cannot resume.",
                    ));
                }
                if !tx
                    .pending_item_reconciliation(&w.project_id, &w.id)
                    .await?
                    .is_empty()
                    || tx.count_open_item_decisions(&w.project_id, &w.id).await? > 0
                {
                    return Err(error(
                        ErrorCode::ReconciliationRequired,
                        "Open reconciliation or decision prevents resume.",
                    ));
                }
                let deps = tx
                    .dependency_outputs(&w.project_id, &w.run_id, &w.id)
                    .await?;
                if deps
                    .iter()
                    .any(|(_, sha, state)| state != "DONE" || sha.is_none())
                {
                    return Err(error(
                        ErrorCode::DependencyUnmet,
                        "Dependency is not complete.",
                    ));
                }
                if !tx
                    .project(&w.project_id)
                    .await?
                    .ok_or_else(not_found)?
                    .enabled
                {
                    return Err(error(ErrorCode::InvalidTransition, "Project disabled."));
                }
                let prior = w.paused_from.take().unwrap_or(w.state.clone());
                if prior == "BLOCKED" {
                    if w.block_reason.as_deref() == Some("RETRY_POLICY_CONFLICT") {
                        let frozen = policy_dto(
                            &tx.policy(&w.project_id, run.policy_version)
                                .await?
                                .ok_or_else(internal)?,
                        )?
                        .policy;
                        let project = tx.project(&w.project_id).await?.ok_or_else(not_found)?;
                        let current = policy_dto(
                            &tx.policy(&w.project_id, project.policy_version)
                                .await?
                                .ok_or_else(internal)?,
                        )?
                        .policy;
                        let ex = tx
                            .latest_execution(&w.project_id, &w.id)
                            .await?
                            .ok_or_else(internal)?;
                        if ex.reconciliation_state != "RESOLVED" {
                            return Err(error(
                                ErrorCode::ReconciliationRequired,
                                "Latest attempt is not reconciled.",
                            ));
                        }
                        let delay =
                            retry_delay(&frozen.retry, &current.retry, ex.attempt_no, &ex.id)
                                .ok_or_else(|| {
                                    error(
                                        ErrorCode::InvalidTransition,
                                        "Retry policy windows remain incompatible.",
                                    )
                                })?;
                        w.state = "RETRY_WAIT".into();
                        w.available_at_ms = context.now + delay;
                        w.block_reason = Some("RETRY_AUTHORIZED".into());
                    } else if w.state == "PAUSED" {
                        w.state = "BLOCKED".into();
                    } else {
                        return Err(error(
                            ErrorCode::InvalidTransition,
                            "Blocked reason must be resolved by its dedicated workflow.",
                        ));
                    }
                } else {
                    w.state = if prior == "RETRY_WAIT" && w.available_at_ms > context.now {
                        "RETRY_WAIT"
                    } else {
                        "QUEUED"
                    }
                    .into();
                }
                w.revision += 1;
                if !tx.set_work_control(&w, expected, context.now, None).await? {
                    return Err(conflict(expected));
                }
            }
            "cancel" => {
                revoke_executions(&mut *tx, &context, live).await?;
                w = tx
                    .work_row(&w.project_id, &w.id)
                    .await?
                    .ok_or_else(internal)?;
                cancel_work(&mut *tx, &context, &mut w).await?;
                if w.role == "ANCHOR" {
                    if let Some(mut d) = tx.open_delivery(&run.project_id, &run.id).await? {
                        if d.state == "AUTHORIZED" {
                            let rev = d.revision;
                            let manual = d.mode == "MANUAL_ACCEPT";
                            d.state = if manual { "CANCELLED" } else { "UNKNOWN" }.into();
                            d.revision += 1;
                            d.ended_at_ms = manual.then_some(context.now);
                            d.updated_at_ms = context.now;
                            if !tx.settle_delivery(&d, rev).await? {
                                return Err(conflict(rev));
                            }
                        }
                    }
                }
            }
            _ => return Err(internal()),
        }
        let result = assemble_work(&mut *tx, &w).await?;
        let event = context.event(
            &w.project_id,
            "WORK_ITEM",
            &w.id,
            "WORK_CONTROL_CHANGED",
            json!({"action":action,"state":w.state,"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Resolve a stopped local execution only on explicit bounded owner evidence.
    /// Unknown or observed external effects remain blocked until a trusted adapter settles them.
    pub async fn execution_reconcile(
        &self,
        actor: &AuthContext,
        input: ExecutionReconcile,
    ) -> ControlResult<ApiSuccess<ReconcileResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "VERIFIER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_reconcile",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut ex = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        if ex.principal_id == actor.principal_id {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent cessation reconciliation is required.",
            ));
        }
        if ex.reconciliation_state != "PENDING" || matches!(ex.state.as_str(), "LEASED" | "RUNNING")
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Only an ended pending execution can reconcile.",
            ));
        }
        let mut w = tx
            .work_row(&ex.project_id, &ex.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let mut run = tx
            .run_by_id(&ex.project_id, &w.run_id)
            .await?
            .ok_or_else(internal)?;
        let ids: BTreeSet<_> = input.evidence_ids.iter().collect();
        if ids.len() != input.evidence_ids.len() || ids.len() > 100 {
            return Err(invalid("evidence_ids"));
        }
        let safe = matches!(
            input.outcome,
            ReconcileOutcome::Stopped | ReconcileOutcome::NoEffect
        );
        if safe {
            authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
            if ex.external_ref.is_some() {
                return Err(error(ErrorCode::ReconciliationRequired,"Reported external reference requires independently trusted provider reconciliation."));
            }
            let ended = ex.ended_at_ms.ok_or_else(internal)?;
            if tx
                .pending_external_operations(&ex.project_id, &ex.id)
                .await?
                > 0
            {
                return Err(error(
                    ErrorCode::ReconciliationRequired,
                    "Unresolved external operation requires a trusted provider.",
                ));
            }
            let expected = enum_text(input.outcome)?;
            if ids.is_empty() {
                return Err(error(
                    ErrorCode::EvidenceRequired,
                    "Explicit owner reconciliation evidence required.",
                ));
            }
            for id in &ids {
                let e = tx
                    .evidence_row(&ex.project_id, id)
                    .await?
                    .ok_or_else(not_found)?;
                let metadata: Value =
                    serde_json::from_str(&e.metadata_json).map_err(|_| internal())?;
                if e.execution_id.as_ref() != Some(&ex.id)
                    || e.created_by == ex.principal_id
                    || e.work_item_id != w.id
                    || e.candidate_epoch != ex.candidate_epoch
                    || e.candidate_sha != ex.candidate_sha
                    || e.kind != "RECONCILIATION"
                    || e.source != "MANUAL_ATTEST"
                    || e.conclusion != "PASS"
                    || metadata["manual_reconciliation_outcome"].as_str() != Some(expected.as_str())
                    || e.created_at_ms < ended
                    || metadata["reconciliation_binding"] != json!([ex.id, ex.fence, ended])
                    || !tx
                        .principal(&e.created_by)
                        .await?
                        .is_some_and(|p| p.enabled)
                    || !tx
                        .roles(&ex.project_id, &e.created_by)
                        .await?
                        .iter()
                        .any(|r| r == "OWNER")
                {
                    return Err(error(ErrorCode::EvidenceUnverified,"Explicit authorized evidence does not establish the named reconciliation outcome."));
                }
            }
            if !tx
                .mark_execution_reconciled(
                    &ex.project_id,
                    &ex.id,
                    &expected,
                    &actor.principal_id,
                    context.now,
                )
                .await?
            {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Execution reconciliation changed.",
                ));
            }
            ex.reconciliation_state = "RESOLVED".into();
            tx.release_execution_resources(
                &ex.project_id,
                &ex.id,
                context.now,
                "INDEPENDENT_MANUAL_RECONCILIATION",
            )
            .await?;
            if w.state == "BLOCKED"
                && w.block_reason.as_deref() == Some("RECONCILIATION_REQUIRED")
                && matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
                && tx
                    .pending_item_reconciliation(&ex.project_id, &w.id)
                    .await?
                    .is_empty()
            {
                let expect = w.revision;
                w.revision += 1;
                if ex.outcome_code.as_deref() == Some("FATAL_RECONCILIATION_REQUIRED") {
                    w.block_reason = Some("FATAL_FAILURE".into());
                } else {
                    let frozen = policy_dto(
                        &tx.policy(&ex.project_id, run.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    let project = tx.project(&ex.project_id).await?.ok_or_else(not_found)?;
                    let current = policy_dto(
                        &tx.policy(&ex.project_id, project.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    let delay = retry_delay(&frozen.retry, &current.retry, ex.attempt_no, &ex.id);
                    w.state = if delay.is_some() {
                        "RETRY_WAIT"
                    } else {
                        "BLOCKED"
                    }
                    .into();
                    w.available_at_ms = context.now + delay.unwrap_or(0);
                    w.block_reason = Some(
                        if delay.is_some() {
                            "RETRY_AUTHORIZED"
                        } else {
                            "RETRY_POLICY_CONFLICT"
                        }
                        .into(),
                    );
                    if ex.outcome_code.as_deref() == Some("CODE_DEFECT_RECONCILIATION_REQUIRED") {
                        w.phase = "DEVELOP".into();
                        if w.candidate_epoch > 0 && delay.is_some() {
                            w.block_reason = Some("FIX_REQUIRED".into());
                        }
                    }
                    if attempt_budget_exhausted(&mut *tx, &w, &frozen, &current).await? {
                        w.state = "BLOCKED".into();
                        w.available_at_ms = context.now;
                        w.block_reason = Some("ATTEMPT_LIMIT_REACHED".into());
                    }
                }
                if !tx.set_work_control(&w, expect, context.now, None).await? {
                    return Err(conflict(expect));
                }
            }
            if run.state == "CANCELLING"
                && tx
                    .pending_run_reconciliation(&run.project_id, &run.id)
                    .await?
                    .is_empty()
            {
                let expect = run.revision;
                run.revision += 1;
                run.state = "CANCELLED".into();
                run.ended_at_ms = Some(context.now);
                if !tx.set_run_control(&run, expect, context.now).await? {
                    return Err(conflict(expect));
                }
            }
        } else if !ids.is_empty() {
            // A caller may report uncertainty but cannot resolve external effects with arbitrary identifiers.
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "External effect evidence needs a configured trusted provider.",
            ));
        }
        let result = ReconcileResult {
            reconciliation_state: ex.reconciliation_state.clone(),
            execution: execution_dto(&ex)?,
            work_item: assemble_work(&mut *tx, &w).await?,
            run: run_dto(&run)?,
        };
        let event=context.event(&ex.project_id,"EXECUTION",&ex.id,"EXECUTION_RECONCILIATION_RECORDED",json!({"outcome":input.outcome,"status":ex.reconciliation_state,"evidence_ids":input.evidence_ids,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    pub async fn decision_resolve(
        &self,
        actor: &AuthContext,
        input: DecisionResolve,
    ) -> ControlResult<ApiSuccess<DecisionResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_decision_resolve",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut d = tx
            .decision(&input.project_id, &input.decision_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if d.revision != expected {
            return Err(conflict(d.revision));
        }
        if d.state != "OPEN" {
            return Err(error(ErrorCode::InvalidTransition, "Decision is not open."));
        }
        let mut w = tx
            .work_row(&d.project_id, &d.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let run = tx
            .run_by_id(&d.project_id, &d.run_id)
            .await?
            .ok_or_else(internal)?;
        if w.state != "NEEDS_INPUT"
            || !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            || !tx
                .pending_item_reconciliation(&d.project_id, &w.id)
                .await?
                .is_empty()
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Decision cannot resume current work.",
            ));
        }
        let options: Vec<DecisionOption> =
            serde_json::from_str(&d.options_json).map_err(|_| internal())?;
        let answer = match (&input.option_id, &input.free_text) {
            (Some(id), None) if options.iter().any(|o| &o.id == id) => json!({"option_id":id}),
            (None, Some(value)) if d.allow_free_text => {
                bounded_nonempty(value, 8192, "free_text")?;
                json!({"free_text":value})
            }
            _ => return Err(invalid("decision_response")),
        };
        d.state = "RESOLVED".into();
        d.response_json = Some(canonical(&answer)?);
        d.resolved_by = Some(actor.principal_id.clone());
        d.revision += 1;
        d.resolved_at_ms = Some(context.now);
        if !tx.resolve_decision(&d, expected).await? {
            return Err(conflict(expected));
        }
        let rev = w.revision;
        w.revision += 1;
        w.state = "QUEUED".into();
        w.block_reason = Some("RETRY_AUTHORIZED".into());
        w.available_at_ms = context.now;
        if !tx.set_work_control(&w, rev, context.now, None).await? {
            return Err(conflict(rev));
        }
        let result = DecisionResult {
            decision: decision_dto(&d)?,
            work_item: Some(assemble_work(&mut *tx, &w).await?),
        };
        let event=context.event(&d.project_id,"DECISION",&d.id,"DECISION_RESOLVED",json!({"reason":audit_reason(&input.reason),"response_digest":digest(canonical(&answer)?.as_bytes())}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn decision_list(
        &self,
        actor: &AuthContext,
        input: DecisionList,
    ) -> ControlResult<ListPage<Decision>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let state = input.status.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "decision_list",
            &(
                &input.project_id,
                &input.run_id,
                &input.work_item_id,
                &state,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .decisions_page(&input, state.as_deref(), &cursor.position, cursor.limit + 1)
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            decision_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn executor_list(
        &self,
        actor: &AuthContext,
        input: ExecutorList,
    ) -> ControlResult<ListPage<PrincipalProfile>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "DISPATCHER"]).await?;
        let role = match input.phase {
            Some(WorkPhase::Develop) => Some("DEVELOPER"),
            Some(WorkPhase::Validate) => Some("VALIDATOR"),
            Some(WorkPhase::Review) => Some("REVIEWER"),
            Some(WorkPhase::Deliver) => return Err(invalid("phase")),
            None => None,
        };
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "executor_list",
            &(&input.project_id, &input.phase, &input.enabled),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .executor_page(&input, role, &cursor.position, cursor.limit + 1)
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.principal_id.clone(),
            },
            |r| {
                Ok(PrincipalProfile {
                    principal_id: r.principal_id.clone(),
                    kind: "EXECUTOR".into(),
                    display_name: r.display_name.clone(),
                    engine: Some(r.engine.clone()),
                    model_label: r.model_label.clone(),
                    capabilities: serde_json::from_str(&r.capabilities_json)
                        .map_err(|_| internal())?,
                    enabled: r.enabled,
                    revision: r.revision.to_string(),
                })
            },
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn requirement_list(
        &self,
        actor: &AuthContext,
        input: RequirementList,
    ) -> ControlResult<ListPage<Requirement>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        if input.priority.is_some_and(|p| p > 100) {
            return Err(invalid("priority"));
        }
        let updated = input
            .updated_since
            .as_ref()
            .map(|v| {
                DateTime::parse_from_rfc3339(v)
                    .map(|d| d.timestamp_millis())
                    .map_err(|_| invalid("updated_since"))
            })
            .transpose()?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "requirement_list",
            &(
                &input.project_id,
                &input.status,
                &input.external_ref,
                &input.priority,
                updated,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .requirements_page(&input, updated, &cursor.position, cursor.limit + 1)
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let mut items = Vec::new();
        for r in page.items {
            let head = tx
                .version(&r.project_id, &r.id, r.head_version)
                .await?
                .ok_or_else(internal)?;
            let run = tx
                .latest_run(&r.project_id, &r.id, Some(r.head_version))
                .await?;
            let dto = requirement_result(&r, &head, &head, run.as_ref(), run.as_ref())?.requirement;
            if input.status.is_none_or(|v| v == dto.derived_status) {
                items.push(dto);
            }
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn requirement_history(
        &self,
        actor: &AuthContext,
        input: RequirementHistory,
    ) -> ControlResult<HistoryPage> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        tx.requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "requirement_history",
            &(&input.project_id, &input.requirement_id, &input.kind),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let page = match input.kind {
            HistoryKind::Versions => {
                let rows = tx
                    .versions_page(
                        &input.project_id,
                        &input.requirement_id,
                        &cursor.position,
                        cursor.limit + 1,
                    )
                    .await?;
                let p = cursor.finish(
                    rows,
                    |r| PagePosition {
                        time: r.version,
                        id: String::new(),
                    },
                    version_dto,
                )?;
                HistoryPage::Versions {
                    items: p.items,
                    next_cursor: p.next_cursor,
                }
            }
            HistoryKind::Runs => {
                let rows = tx
                    .runs_page(
                        &input.project_id,
                        &input.requirement_id,
                        &cursor.position,
                        cursor.limit + 1,
                    )
                    .await?;
                let p = cursor.finish(
                    rows,
                    |r| PagePosition {
                        time: r.run_no,
                        id: r.id.clone(),
                    },
                    run_dto,
                )?;
                HistoryPage::Runs {
                    items: p.items,
                    next_cursor: p.next_cursor,
                }
            }
        };
        tx.commit().await?;
        Ok(page)
    }
    pub async fn work_item_list(
        &self,
        actor: &AuthContext,
        input: WorkItemList,
    ) -> ControlResult<ListPage<WorkItem>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let phase = input.phase.map(enum_text).transpose()?;
        let state = input.state.map(enum_text).transpose()?;
        if let Some(caps) = &input.capabilities {
            distinct_labels(caps, "capabilities")?;
        }
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "work_item_list",
            &(
                &input.project_id,
                &input.run_id,
                &input.requirement_id,
                &phase,
                &state,
                &input.eligible_only,
                &input.capabilities,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .work_page(
                &input,
                phase.as_deref(),
                state.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let profile = tx.executor_profile(&actor.principal_id).await?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let policy = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let roles = tx.roles(&project.id, &actor.principal_id).await?;
        let mut items = Vec::new();
        for r in page.items {
            let required = required_for_phase(&r)?;
            if input
                .capabilities
                .as_ref()
                .is_some_and(|c| required.iter().any(|v| !c.contains(v)))
            {
                continue;
            }
            if input.eligible_only == Some(true) {
                if !project.enabled
                    || !matches!(r.state.as_str(), "QUEUED" | "RETRY_WAIT")
                    || r.available_at_ms > Utc::now().timestamp_millis()
                    || !roles
                        .iter()
                        .any(|role| Some(role.as_str()) == phase_role(&r.phase))
                {
                    continue;
                }
                let Some(prof) = profile.as_ref().filter(|p| p.enabled) else {
                    continue;
                };
                let run = tx
                    .run_by_id(&r.project_id, &r.run_id)
                    .await?
                    .ok_or_else(internal)?;
                if run.state != "ACTIVE"
                    || tx
                        .dependency_outputs(&r.project_id, &r.run_id, &r.id)
                        .await?
                        .iter()
                        .any(|(_, sha, status)| sha.is_none() || status != "DONE")
                {
                    continue;
                }
                let frozen = policy_dto(
                    &tx.policy(&r.project_id, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let filter = WorkItemClaim {
                    project_id: r.project_id.clone(),
                    idempotency_key: String::new(),
                    work_item_id: Some(r.id.clone()),
                    phase: input.phase,
                    capabilities: input.capabilities.clone(),
                    lease_seconds: None,
                };
                if claim_security(
                    self.resource_manager.as_deref(),
                    &r,
                    prof,
                    &frozen,
                    &policy,
                    &filter,
                )?
                .is_none()
                {
                    continue;
                }
                if r.phase == "REVIEW"
                    && tx
                        .contributor_ids(&r.project_id, &r.run_id, &r.id)
                        .await?
                        .contains(&actor.principal_id)
                {
                    continue;
                }
            }
            items.push(assemble_work(&mut *tx, &r).await?);
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn work_item_get(
        &self,
        actor: &AuthContext,
        input: WorkItemGet,
    ) -> ControlResult<WorkItemDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let w = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let details = WorkItemDetails {
            work_item: assemble_work(&mut *tx, &w).await?,
            latest_execution: tx
                .latest_execution(&w.project_id, &w.id)
                .await?
                .as_ref()
                .map(execution_dto)
                .transpose()?,
            dependency_outputs: tx
                .dependency_outputs(&w.project_id, &w.run_id, &w.id)
                .await?
                .into_iter()
                .filter_map(|(id, sha, status)| {
                    if status == "DONE" {
                        sha.map(|sha| DependencyOutput {
                            work_item_id: id,
                            sha,
                        })
                    } else {
                        None
                    }
                })
                .collect(),
            findings: tx
                .open_findings(&w.project_id, &w.id)
                .await?
                .iter()
                .map(finding_dto)
                .collect::<ControlResult<_>>()?,
        };
        tx.commit().await?;
        Ok(details)
    }
    pub async fn execution_get(
        &self,
        actor: &AuthContext,
        input: ExecutionGet,
    ) -> ControlResult<ExecutionDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let ex = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        let summary = tx
            .execution_evidence_summary(&ex.project_id, &ex.id)
            .await?
            .into_iter()
            .map(|(k, v)| Ok((k, u64::try_from(v).map_err(|_| internal())?)))
            .collect::<ControlResult<_>>()?;
        let details = ExecutionDetails {
            execution: execution_dto(&ex)?,
            reconciliation_state: ex.reconciliation_state,
            evidence_summary: summary,
        };
        tx.commit().await?;
        Ok(details)
    }
    pub async fn review_list(
        &self,
        actor: &AuthContext,
        input: ReviewList,
    ) -> ControlResult<ListPage<Review>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "review_list",
            &(&input.project_id, &input.work_item_id, &input.target_sha),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .reviews_page(&input, &cursor.position, cursor.limit + 1)
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let mut items = Vec::new();
        for r in page.items {
            items.push(Review {
                id: r.id.clone(),
                project_id: r.project_id.clone(),
                execution_id: r.execution_id,
                work_item_id: r.work_item_id,
                candidate_epoch: r.candidate_epoch.to_string(),
                target_sha: r.target_sha,
                reviewer_id: r.reviewer_id,
                verdict: serde_json::from_value(Value::String(r.verdict))
                    .map_err(|_| internal())?,
                summary: r.summary,
                criterion_results: serde_json::from_str(&r.criterion_results_json)
                    .map_err(|_| internal())?,
                finding_ids: tx
                    .review_finding_ids(&r.project_id, &r.id, "REPORTED")
                    .await?,
                resolved_finding_ids: tx
                    .review_finding_ids(&r.project_id, &r.id, "RESOLVED")
                    .await?,
                created_at: dt(r.created_at_ms)?,
            });
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn finding_list(
        &self,
        actor: &AuthContext,
        input: FindingList,
    ) -> ControlResult<ListPage<Finding>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let state = input.status.map(enum_text).transpose()?;
        let severity = input.severity.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "finding_list",
            &(&input.project_id, &input.work_item_id, &state, &severity),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .findings_page(
                &input,
                state.as_deref(),
                severity.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            finding_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn audit_list(
        &self,
        actor: &AuthContext,
        input: AuditList,
    ) -> ControlResult<ListPage<AuditEvent>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let after = input
            .after_seq
            .as_ref()
            .map(|v| {
                let n = v.parse::<i64>().map_err(|_| invalid("after_seq"))?;
                if n < 0 || n.to_string() != *v {
                    return Err(invalid("after_seq"));
                }
                Ok(n)
            })
            .transpose()?
            .unwrap_or(0);
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "audit_list",
            &(
                &input.project_id,
                &input.aggregate_type,
                &input.aggregate_id,
                after,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .audit_page(&input, after.max(cursor.position.time), cursor.limit + 1)
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.seq,
                id: String::new(),
            },
            |r| {
                Ok(AuditEvent {
                    seq: r.seq.to_string(),
                    project_id: r.project_id.clone(),
                    aggregate_type: r.aggregate_type.clone(),
                    aggregate_id: r.aggregate_id.clone(),
                    event_type: r.event_type.clone(),
                    actor_id: r.actor_id.clone(),
                    request_id: r.request_id.clone(),
                    occurred_at: dt(r.occurred_at_ms)?,
                    payload: serde_json::from_str(&r.payload_json).map_err(|_| internal())?,
                })
            },
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn project_list(
        &self,
        actor: &AuthContext,
        input: ProjectList,
    ) -> ControlResult<ListPage<Project>> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut *tx, actor).await?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "project_list",
            &input.enabled,
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .projects_page(
                &actor.principal_id,
                input.enabled,
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            project_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn delivery_get(
        &self,
        actor: &AuthContext,
        input: DeliveryGet,
    ) -> ControlResult<ListPage<Delivery>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        tx.run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "delivery_get",
            &(&input.project_id, &input.run_id),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .deliveries_page(
                &input.project_id,
                &input.run_id,
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            delivery_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn evidence_list(
        &self,
        actor: &AuthContext,
        input: EvidenceList,
    ) -> ControlResult<ListPage<Evidence>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let kind = input.kind.map(enum_text).transpose()?;
        let verification = input.verification.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "evidence_list",
            &(
                &input.project_id,
                &input.work_item_id,
                &input.execution_id,
                &input.candidate_sha,
                &kind,
                &verification,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .evidence_page(
                &input,
                kind.as_deref(),
                verification.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            evidence_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn execution_list(
        &self,
        actor: &AuthContext,
        input: ExecutionList,
    ) -> ControlResult<ListPage<Execution>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let state = input.state.map(enum_text).transpose()?;
        let phase = input.phase.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut *tx,
            actor,
            "execution_list",
            &(
                &input.project_id,
                &input.work_item_id,
                &input.run_id,
                &state,
                &phase,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .executions_page(
                &input,
                state.as_deref(),
                phase.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.leased_at_ms,
                id: r.id.clone(),
            },
            execution_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }

    /// Retrieve current or explicitly requested immutable content and its matching run.
    pub async fn requirement_get(
        &self,
        actor: &AuthContext,
        input: RequirementGet,
    ) -> ControlResult<RequirementResult> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let head = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let head_run = tx
            .latest_run(&row.project_id, &row.id, Some(row.head_version))
            .await?;
        let version_requested = input
            .version
            .as_deref()
            .map(|v| positive_integer(v, "version"))
            .transpose()?;
        let explicit_run = if let Some(run_id) = input.run_id {
            Some(
                tx.run(&row.project_id, &row.id, &run_id)
                    .await?
                    .ok_or_else(not_found)?,
            )
        } else {
            None
        };
        let selected = match (&explicit_run, version_requested) {
            (Some(run), Some(version)) if run.requirement_version != version => {
                return Err(invalid("version/run_id"))
            }
            (Some(run), _) => run.requirement_version,
            (None, Some(version)) => version,
            (None, None) => row.head_version,
        };
        let version = if selected == row.head_version {
            head.clone()
        } else {
            tx.version(&row.project_id, &row.id, selected)
                .await?
                .ok_or_else(not_found)?
        };
        let selected_run = if explicit_run.is_some() {
            explicit_run
        } else if selected == row.head_version {
            head_run.clone()
        } else {
            tx.latest_run(&row.project_id, &row.id, Some(selected))
                .await?
        };
        let result = requirement_result(
            &row,
            &head,
            &version,
            head_run.as_ref(),
            selected_run.as_ref(),
        )?;
        tx.commit().await?;
        Ok(result)
    }
}

fn error(code: ErrorCode, message: &str) -> ControlError {
    ControlError {
        code,
        message: message.into(),
        retryable: false,
        details: BTreeMap::new(),
    }
}
fn internal() -> ControlError {
    error(
        ErrorCode::InternalError,
        "A persistent record could not be interpreted.",
    )
}
fn not_found() -> ControlError {
    error(
        ErrorCode::NotFound,
        "The requested resource is unavailable.",
    )
}
fn invalid(field: &str) -> ControlError {
    let mut e = error(ErrorCode::InvalidArgument, "Input is invalid.");
    e.details.insert("field".into(), field.into());
    e
}
fn conflict(revision: i64) -> ControlError {
    let mut e = error(
        ErrorCode::RevisionConflict,
        "Record changed; refresh before retrying.",
    );
    e.details
        .insert("current_revision".into(), revision.to_string());
    e
}
fn limit(field: &str) -> ControlError {
    let mut e = error(
        ErrorCode::LimitExceeded,
        "Input exceeds a documented limit.",
    );
    e.details.insert("field".into(), field.into());
    e
}
fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn canonical_uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}
fn positive_integer(value: &str, field: &str) -> ControlResult<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == value)
        .ok_or_else(|| invalid(field))
}
fn key(value: &str) -> ControlResult<()> {
    if (16..=128).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(invalid("idempotency_key"))
    }
}
// Arbitrary free-form text can contain credentials without a recognizable prefix.
// Emit only a known operational category and summary, never arbitrary input substrings.
// The normalized digest binds the exact explanation for subsequent operator comparison.
fn role_name(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Owner => "OWNER",
        ProjectRole::Editor => "EDITOR",
        ProjectRole::Dispatcher => "DISPATCHER",
        ProjectRole::Developer => "DEVELOPER",
        ProjectRole::Validator => "VALIDATOR",
        ProjectRole::Reviewer => "REVIEWER",
        ProjectRole::Verifier => "VERIFIER",
        ProjectRole::Reader => "READER",
    }
}
fn role_dto(role: &str) -> ControlResult<ProjectRole> {
    serde_json::from_value(Value::String(role.into())).map_err(|_| internal())
}
async fn assemble_work(tx: &mut dyn ControlTransaction, w: &WorkRow) -> ControlResult<WorkItem> {
    let deps = tx
        .dependency_outputs(&w.project_id, &w.run_id, &w.id)
        .await?
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let counts = attempt_counts(tx.attempt_facts(&w.project_id, &w.id).await?)?;
    let active = tx
        .live_executions(None, Some(&w.project_id))
        .await?
        .into_iter()
        .find(|e| e.work_item_id == w.id)
        .map(|e| e.id);
    work_dto(w, deps, counts, active)
}
async fn cancel_work(
    tx: &mut dyn ControlTransaction,
    context: &WriteContext<'_>,
    w: &mut WorkRow,
) -> ControlResult<()> {
    let expected = w.revision;
    w.state = "CANCELLED".into();
    w.paused_from = None;
    w.block_reason = Some("CANCELLED_BY_OWNER".into());
    w.revision += 1;
    w.fence_seq += 1;
    if !tx
        .set_work_control(w, expected, context.now, Some(context.now))
        .await?
    {
        return Err(conflict(expected));
    }
    tx.cancel_item_decisions(&w.project_id, &w.id, context.now)
        .await?;
    tx.insert_event(&context.event(
        &w.project_id,
        "WORK_ITEM",
        &w.id,
        "WORK_ITEM_CANCELLED",
        json!({"state":w.state}),
    ))
    .await?;
    Ok(())
}
async fn revoke_executions(
    tx: &mut dyn ControlTransaction,
    context: &WriteContext<'_>,
    executions: Vec<LiveExecutionRow>,
) -> ControlResult<()> {
    for execution in executions {
        if !tx
            .mark_execution_revoked(&execution.project_id, &execution.id, context.now)
            .await?
            || !tx
                .mark_item_reconciliation_blocked(
                    &execution.project_id,
                    &execution.work_item_id,
                    context.now,
                )
                .await?
        {
            return Err(internal());
        }
        tx.insert_event(&context.event(&execution.project_id,"EXECUTION",&execution.id,"EXECUTION_REVOKED",json!({"work_item_id":execution.work_item_id,"reason":"AUTHORIZATION_REVOKED","reconciliation":"PENDING"}))).await?;
    }
    Ok(())
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CursorPayload {
    binding: String,
    position: PagePosition,
    expires_ms: i64,
}
struct CursorPage {
    secret: Vec<u8>,
    binding: String,
    position: PagePosition,
    limit: i64,
    expires_ms: i64,
}
impl CursorPage {
    async fn new<T: Serialize>(
        tx: &mut dyn ControlTransaction,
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
    fn finish<T, R>(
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

fn audit_reason(reason: &str) -> Value {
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
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn canonical<T: Serialize>(value: &T) -> ControlResult<String> {
    // serde_json Value uses sorted maps (preserve_order is not enabled); arrays retain order.
    serde_json::to_string(&serde_json::to_value(value).map_err(|_| internal())?)
        .map_err(|_| internal())
}
fn request_digest<T: Serialize>(input: &T) -> ControlResult<String> {
    let mut value = serde_json::to_value(input).map_err(|_| internal())?;
    value
        .as_object_mut()
        .ok_or_else(internal)?
        .remove("idempotency_key");
    Ok(digest(canonical(&value)?.as_bytes()))
}
fn dt(ms: i64) -> ControlResult<String> {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
        .ok_or_else(internal)
}
async fn authenticate(tx: &mut dyn ControlTransaction, actor: &AuthContext) -> ControlResult<()> {
    if !canonical_uuid(&actor.principal_id)
        || !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.enabled)
    {
        return Err(error(
            ErrorCode::AuthenticationRequired,
            "An enabled authenticated principal is required.",
        ));
    }
    if let Some(sid) = actor.web_session_id.as_deref() {
        let now = Utc::now().timestamp();
        if !tx
            .web_session_current(sid, &actor.principal_id, actor.global_admin, now)
            .await?
        {
            return Err(error(
                ErrorCode::AuthenticationRequired,
                "The browser session is no longer active.",
            ));
        }
    }
    Ok(())
}
async fn authorize(
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    project: &str,
    permitted: &[&str],
) -> ControlResult<()> {
    authenticate(tx, actor).await?;
    if !canonical_uuid(project) {
        return Err(not_found());
    }
    let roles = tx.roles(project, &actor.principal_id).await?;
    if roles.is_empty() {
        return Err(not_found());
    }
    if !permitted.is_empty() && !roles.iter().any(|role| permitted.contains(&role.as_str())) {
        return Err(error(
            ErrorCode::Forbidden,
            "The project role does not permit this operation.",
        ));
    }
    Ok(())
}

/// Domain-owned command metadata. The receipt and audit event commit with all mutations.
struct WriteContext<'a> {
    actor: &'a AuthContext,
    project: Option<&'a str>,
    tool: &'static str,
    key: &'a str,
    hash: String,
    now: i64,
}
impl<'a> WriteContext<'a> {
    fn new<T: Serialize>(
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
    fn scope(&self) -> &str {
        self.project.unwrap_or("GLOBAL")
    }
    async fn replay<T: DeserializeOwned>(
        &self,
        tx: &mut dyn ControlTransaction,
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
    fn event(&self, project: &str, kind: &str, id: &str, event: &str, payload: Value) -> EventRow {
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
    async fn finish<T: Serialize>(
        &self,
        tx: &mut dyn ControlTransaction,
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

fn bounded_nonempty(value: &str, max: usize, field: &str) -> ControlResult<()> {
    if value.trim().is_empty() || value.contains('\0') {
        Err(invalid(field))
    } else if value.len() > max {
        Err(limit(field))
    } else {
        Ok(())
    }
}
fn normalized_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}
async fn register_project_rows(
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    input: &ProjectRegister,
    id: String,
    now: i64,
) -> ControlResult<ProjectResult> {
    validate_project(input)?;
    validate_policy(&input.policy)?;
    let policy_json = canonical(&input.policy)?;
    let row = ProjectRow {
        id,
        slug: input.slug.clone(),
        name: input.name.clone(),
        repository_url: input.repository_url.clone(),
        target_ref: input.target_ref.clone(),
        enabled: true,
        policy_version: 1,
        revision: 1,
        created_at_ms: now,
        updated_at_ms: now,
    };
    let policy_row = PolicyRow {
        project_id: row.id.clone(),
        version: 1,
        digest: digest(policy_json.as_bytes()),
        policy_json,
        created_by: actor.principal_id.clone(),
        created_at_ms: now,
    };
    let result = ProjectResult {
        project: project_dto(&row)?,
        policy: policy_dto(&policy_row)?,
    };
    tx.insert_project(&row).await?;
    tx.insert_policy(&policy_row).await?;
    tx.insert_owner(&row.id, &input.owner_principal_id, now)
        .await?;
    Ok(result)
}
fn validate_project(input: &ProjectRegister) -> ControlResult<()> {
    bounded_nonempty(&input.name, 1024, "name")?;
    bounded_nonempty(&input.slug, 128, "slug")?;
    if !input
        .slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(invalid("slug"));
    }
    validate_repository_ref(&input.repository_url, &input.target_ref)
}
fn validate_repository_ref(repository_url: &str, target: &str) -> ControlResult<()> {
    let url = url::Url::parse(repository_url).map_err(|_| invalid("repository_url"))?;
    if !matches!(url.scheme(), "https" | "ssh")
        || url.host_str().is_none()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() == "https" && !url.username().is_empty())
    {
        return Err(invalid("repository_url"));
    }

    if !target.starts_with("refs/heads/")
        || target.len() <= 11
        || target.contains("..")
        || target.contains("@{")
        || target.contains('\\')
        || target.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[')
        })
        || target
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return Err(invalid("target_ref"));
    }
    Ok(())
}
fn distinct_labels(values: &[String], field: &str) -> ControlResult<()> {
    if values.is_empty() {
        return Err(invalid(field));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        bounded_nonempty(value, 256, field)?;
        if !seen.insert(value) {
            return Err(invalid(field));
        }
    }
    Ok(())
}
fn validate_policy(p: &Policy) -> ControlResult<()> {
    distinct_labels(&p.allowed_engines, "allowed_engines")?;
    distinct_labels(&p.allowed_capabilities, "allowed_capabilities")?;
    distinct_labels(&p.allowed_paths, "allowed_paths")?;
    if p.allowed_paths.iter().any(|path| !normalized_path(path)) {
        return Err(invalid("allowed_paths"));
    }
    if p.max_parallel_executions == 0
        || p.max_attempts_per_phase == 0
        || p.max_failed_attempts_per_item == 0
        || p.lease.min_seconds < 60
        || p.lease.max_seconds > 900
        || p.lease.min_seconds > p.lease.default_seconds
        || p.lease.default_seconds > p.lease.max_seconds
        || p.lease.hard_deadline_seconds < p.lease.max_seconds
        || p.retry.base_seconds == 0
        || p.retry.base_seconds > p.retry.max_seconds
        || p.retry.max_reconciliation_seconds == 0
        || !p.review.independent
        || p.review.min_distinct_approvals == 0
        || p.review.min_distinct_approvals > p.max_attempts_per_phase
        || !p.review.blocking_severities.contains(&Severity::Blocker)
        || !p.delivery.require_owner_authorization
        || p.delivery.allowed_modes.is_empty()
        || !p.resource_policy.require_isolated_worktree
    {
        return Err(invalid("policy"));
    }
    if p.validation.required.is_empty() {
        return Err(invalid("validation.required"));
    }
    if p.resource_policy.exclusive_keys.len() > 100
        || has_duplicates(&p.resource_policy.exclusive_keys)
        || p.resource_policy
            .exclusive_keys
            .iter()
            .any(|key| !valid_resource_label(key))
    {
        return Err(invalid("resource_policy.exclusive_keys"));
    }
    let mut checks = BTreeSet::new();
    for check in &p.validation.required {
        bounded_nonempty(&check.check_key, 256, "check_key")?;
        if !checks.insert(&check.check_key) {
            return Err(invalid("validation.required"));
        }
        if !matches!(
            check.kind,
            EvidenceKind::Test
                | EvidenceKind::Ci
                | EvidenceKind::Build
                | EvidenceKind::Artifact
                | EvidenceKind::Commit
        ) {
            return Err(invalid("validation.kind"));
        }
        distinct_labels(&check.allowed_sources, "allowed_sources")?;
    }
    Ok(())
}

// For each unchanged text, retain the IDs of the corresponding unchanged criteria.
// The multiset approach permits a genuinely added/removed duplicate text while
// rejecting silent renaming or swapping the IDs of otherwise unchanged entries.
// Policy-owned labels are canonicalized into mandatory resource identities, never
// added from client-supplied names. The future trusted manager must prove that any
// global label identifies the real common resource before a claim is granted.
fn validate_candidate_paths(
    item: &WorkRow,
    current: &Policy,
    proof: &co_partner_infrastructure::CandidateProof,
) -> ControlResult<()> {
    let allowed: Vec<String> =
        serde_json::from_str(&item.allowed_paths_json).map_err(|_| internal())?;
    if proof.dependency_shas.is_empty() && !proof.inherited_paths.is_empty()
        || proof
            .inherited_paths
            .iter()
            .any(|p| !proof.changed_paths.contains(p))
        || proof.changed_paths.iter().any(|p| {
            !normalized_path(p)
                || (!proof.inherited_paths.contains(p)
                    && !allowed.iter().any(|a| path_within(p, a)))
                || !current.allowed_paths.iter().any(|a| path_within(p, a))
        })
    {
        return Err(error(
            ErrorCode::CandidateMismatch,
            "Candidate changes paths outside the authorized scope.",
        ));
    }
    Ok(())
}
fn validate_base_proof(
    expected: &str,
    proof: &co_partner_infrastructure::BaseProof,
) -> ControlResult<()> {
    if expected != proof.base_sha
        || !matches!(expected.len(), 40 | 64)
        || proof.target_sha.len() != expected.len()
        || !proof
            .target_sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || !expected
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(error(
            ErrorCode::EvidenceUnverified,
            "Trusted Git proof does not match the requested object and algorithm.",
        ));
    }
    Ok(())
}
async fn authorize_execution_owner(
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    execution: &ExecutionRow,
) -> ControlResult<()> {
    if execution.principal_id != actor.principal_id {
        return Err(not_found());
    }
    let role = match execution.phase.as_str() {
        "DEVELOP" => "DEVELOPER",
        "VALIDATE" => "VALIDATOR",
        "REVIEW" => "REVIEWER",
        _ => return Err(internal()),
    };
    authorize(tx, actor, &execution.project_id, &[role]).await
}
fn attempt_counts(facts: Vec<(String, String, i64)>) -> ControlResult<BTreeMap<String, u64>> {
    let mut counts = BTreeMap::from([
        ("DEVELOP".into(), 0_u64),
        ("VALIDATE".into(), 0),
        ("REVIEW".into(), 0),
    ]);
    for (phase, _, n) in facts {
        *counts.entry(phase).or_default() += u64::try_from(n).map_err(|_| internal())?;
    }
    Ok(counts)
}
fn enum_text<T: Serialize>(value: T) -> ControlResult<String> {
    serde_json::to_value(value)
        .map_err(|_| internal())?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(internal)
}
fn evidence_dto(row: &EvidenceRow) -> ControlResult<Evidence> {
    Ok(Evidence {
        id: row.id.clone(),
        project_id: row.project_id.clone(),
        item_id: row.work_item_id.clone(),
        execution_id: row.execution_id.clone(),
        candidate_epoch: row.candidate_epoch.to_string(),
        candidate_sha: row.candidate_sha.clone(),
        kind: serde_json::from_value(Value::String(row.kind.clone())).map_err(|_| internal())?,
        source: row.source.clone(),
        check_key: row.check_key.clone(),
        external_ref: row.external_ref.clone(),
        uri: row.uri.clone(),
        sha256: row.sha256.clone(),
        conclusion: serde_json::from_value(Value::String(row.conclusion.clone()))
            .map_err(|_| internal())?,
        metadata: serde_json::from_str(&row.metadata_json).map_err(|_| internal())?,
        verification: serde_json::from_value(Value::String(row.verification.clone()))
            .map_err(|_| internal())?,
        provider_subject: row.provider_subject.clone(),
        provider_revision: row.provider_revision.map(|n| n.to_string()),
        verified_by: row.verified_by.clone(),
        verified_at: row.verified_at_ms.map(dt).transpose()?,
        created_at: dt(row.created_at_ms)?,
    })
}
struct DeliveryProof {
    project: ProjectRow,
    run: RunRow,
    item: WorkRow,
    source: CandidateSource,
    frozen: Policy,
    current: Policy,
    authority: Vec<co_partner_infrastructure::EvidenceProof>,
    current_authority: Vec<co_partner_infrastructure::EvidenceProof>,
    deps: Vec<String>,
}
async fn invalidate_manual_authorizations(
    tx: &mut dyn ControlTransaction,
    ctx: &WriteContext<'_>,
    project: Option<&str>,
    principal: Option<&str>,
) -> ControlResult<()> {
    for (p, d) in tx
        .invalidate_manual_authorizations(project, principal, ctx.now)
        .await?
    {
        tx.insert_event(&ctx.event(
            &p,
            "DELIVERY",
            &d,
            "DELIVERY_AUTHORIZATION_REVOKED",
            json!({"reason":"SECURITY_POLICY_CHANGED"}),
        ))
        .await?;
    }
    Ok(())
}
async fn attempt_budget_exhausted(
    tx: &mut dyn ControlTransaction,
    item: &WorkRow,
    frozen: &Policy,
    current: &Policy,
) -> ControlResult<bool> {
    let facts = tx.attempt_facts(&item.project_id, &item.id).await?;
    let mut phase = 0i64;
    let mut failures = 0i64;
    for (p, state, n) in facts {
        if p == item.phase {
            phase = phase.checked_add(n).ok_or_else(internal)?;
        }
        if matches!(state.as_str(), "FAILED" | "ABORTED" | "EXPIRED" | "REVOKED") {
            failures = failures.checked_add(n).ok_or_else(internal)?;
        }
    }
    Ok(phase
        >= i64::from(
            frozen
                .max_attempts_per_phase
                .min(current.max_attempts_per_phase),
        )
        || failures
            >= i64::from(
                frozen
                    .max_failed_attempts_per_item
                    .min(current.max_failed_attempts_per_item),
            ))
}
async fn approved_artifacts(
    tx: &mut dyn ControlTransaction,
    row: &DeliveryRow,
    proof: &DeliveryProof,
) -> ControlResult<Vec<String>> {
    let heads = tx
        .provider_heads(
            &row.project_id,
            &row.work_item_id,
            row.candidate_epoch,
            &row.candidate_sha,
        )
        .await?;
    let evidence = tx
        .candidate_evidence(
            &row.project_id,
            &row.work_item_id,
            row.candidate_epoch,
            &row.candidate_sha,
        )
        .await?;
    let digests: BTreeSet<_> = evidence
        .iter()
        .filter(|e| {
            e.kind == "ARTIFACT"
                && e.verification == "VERIFIED"
                && e.conclusion == "PASS"
                && head_matches(e, &heads)
                && [&proof.frozen, &proof.current].iter().all(|policy| {
                    policy.validation.required.iter().any(|check| {
                        check.kind == EvidenceKind::Artifact
                            && Some(&check.check_key) == e.check_key.as_ref()
                            && check.allowed_sources.contains(&e.source)
                    })
                })
                && [&proof.authority, &proof.current_authority]
                    .iter()
                    .all(|authority| {
                        authority.iter().any(|p| {
                            p.expectation.kind == "ARTIFACT"
                                && p.expectation.source == e.source
                                && Some(&p.expectation.check_key) == e.check_key.as_ref()
                                && p.expectation.sha256 == e.sha256
                                && p.expectation.conclusion == "PASS"
                                && Some(p.provider_revision) == e.provider_revision
                                && Some(format!(
                                    "trusted-provider-sha256:{}",
                                    digest(p.provider_subject.as_bytes())
                                )) == e.provider_subject
                        })
                    })
        })
        .filter_map(|e| e.sha256.clone())
        .collect();
    if digests.is_empty() || digests.len() >= 100 {
        return Err(delivery_gate_error(
            "Release requires independently verified current artifact digests.",
        ));
    }
    Ok(digests.into_iter().collect())
}
async fn reviewer_eligible(
    resources: Option<&TrustedResourceManager>,
    tx: &mut dyn ControlTransaction,
    project: &str,
    item: &WorkRow,
    frozen: &Policy,
    current: &Policy,
    reviewer: &str,
) -> ControlResult<bool> {
    let Some(profile) = tx.executor_profile(reviewer).await?.filter(|p| p.enabled) else {
        return Ok(false);
    };
    if !tx.principal(reviewer).await?.is_some_and(|p| p.enabled)
        || !tx
            .roles(project, reviewer)
            .await?
            .iter()
            .any(|r| r == "REVIEWER")
    {
        return Ok(false);
    }
    let input = WorkItemClaim {
        project_id: project.into(),
        idempotency_key: String::new(),
        work_item_id: Some(item.id.clone()),
        phase: None,
        capabilities: None,
        lease_seconds: None,
    };
    // Revalidate the *review* authorization even after the work item has advanced to delivery.
    let mut review = item.clone();
    review.phase = "REVIEW".into();
    Ok(claim_security(resources, &review, &profile, frozen, current, &input)?.is_some())
}
async fn check_delivery_capabilities(
    t: &mut dyn ControlTransaction,
    actor: &AuthContext,
    project: &str,
    run: &str,
) -> ControlResult<()> {
    let mut needed = BTreeSet::new();
    for item in t.run_items(project, run).await? {
        if let Some(raw) = item.phase_required_capabilities_json {
            let caps: PhaseCapabilities = serde_json::from_str(&raw).map_err(|_| internal())?;
            needed.extend(caps.deliver);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let deny = || error(ErrorCode::Forbidden, "Missing frozen DELIVER capability.");
    let p = t
        .executor_profile(&actor.principal_id)
        .await?
        .filter(|p| p.enabled)
        .ok_or_else(deny)?;
    let actual: BTreeSet<String> =
        serde_json::from_str(&p.capabilities_json).map_err(|_| internal())?;
    let project_row = t.project(project).await?.ok_or_else(not_found)?;
    let run_row = t.run_by_id(project, run).await?.ok_or_else(not_found)?;
    let current = policy_dto(
        &t.policy(project, project_row.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    let frozen = policy_dto(
        &t.policy(project, run_row.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    if needed.is_subset(&actual)
        && frozen.allowed_engines.contains(&p.engine)
        && current.allowed_engines.contains(&p.engine)
        && needed.iter().all(|cap| {
            frozen.allowed_capabilities.contains(cap) && current.allowed_capabilities.contains(cap)
        })
    {
        Ok(())
    } else {
        Err(deny())
    }
}
fn delivery_gate_error(message: &str) -> ControlError {
    error(ErrorCode::DeliveryGateFailed, message)
}
async fn delivery_gate(
    resources: Option<&TrustedResourceManager>,
    tx: &mut dyn ControlTransaction,
    p: &DeliveryProof,
) -> ControlResult<()> {
    let project = tx.project(&p.project.id).await?.ok_or_else(not_found)?;
    let run = tx
        .run_by_id(&p.project.id, &p.run.id)
        .await?
        .ok_or_else(not_found)?;
    let project = scoped_project(project, &run.repository_base_json)?;
    let item = tx
        .work_row(&p.project.id, &p.item.id)
        .await?
        .ok_or_else(not_found)?;
    if project != p.project
        || run != p.run
        || item != p.item
        || tx
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .as_ref()
            != Some(&p.source)
        || tx
            .count_unfinished_dependencies(&project.id, &run.id, &item.id)
            .await?
            > 0
    {
        return Err(delivery_gate_error(
            "Run, project, candidate or dependencies changed.",
        ));
    }
    let deps = tx
        .dependency_outputs(&project.id, &run.id, &item.id)
        .await?
        .into_iter()
        .map(|(_, sha, state)| {
            if state == "DONE" {
                sha.ok_or_else(internal)
            } else {
                Err(delivery_gate_error("Unfinished dependency."))
            }
        })
        .collect::<ControlResult<Vec<_>>>()?;
    if deps != p.deps {
        return Err(delivery_gate_error("Dependency SHA changed."));
    }
    let evidence = tx
        .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?;
    let heads = tx
        .provider_heads(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?;
    evidence_gate(&evidence, &p.frozen, &p.authority, &heads)?;
    evidence_gate(&evidence, &p.current, &p.current_authority, &heads)?;
    let findings = tx.open_findings(&project.id, &item.id).await?;
    if findings.iter().any(|f| {
        p.frozen
            .review
            .blocking_severities
            .iter()
            .chain(&p.current.review.blocking_severities)
            .any(|s| enum_text(*s).ok().as_ref() == Some(&f.severity))
    }) {
        return Err(delivery_gate_error("Blocking finding remains."));
    }
    let contributors = tx.contributor_ids(&project.id, &run.id, &item.id).await?;
    let mut count = 0;
    for reviewer in tx
        .approved_reviewers(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?
    {
        if !contributors.contains(&reviewer)
            && reviewer_eligible(
                resources,
                tx,
                &project.id,
                &item,
                &p.frozen,
                &p.current,
                &reviewer,
            )
            .await?
        {
            count += 1;
        }
    }
    if count
        < p.frozen
            .review
            .min_distinct_approvals
            .max(p.current.review.min_distinct_approvals)
    {
        return Err(delivery_gate_error(
            "Current independent approval quorum is insufficient.",
        ));
    }
    Ok(())
}
fn decision_dto(r: &DecisionRow) -> ControlResult<Decision> {
    Ok(Decision {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        item_id: r.work_item_id.clone(),
        execution_id: r.execution_id.clone(),
        question: r.question.clone(),
        options: serde_json::from_str(&r.options_json).map_err(|_| internal())?,
        allow_free_text: r.allow_free_text,
        status: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        response: r
            .response_json
            .as_ref()
            .map(|v| serde_json::from_str(v).map_err(|_| internal()))
            .transpose()?,
        requested_by: r.requested_by.clone(),
        resolved_by: r.resolved_by.clone(),
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        resolved_at: r.resolved_at_ms.map(dt).transpose()?,
    })
}
fn delivery_dto(r: &DeliveryRow) -> ControlResult<Delivery> {
    Ok(Delivery {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        work_item_id: r.work_item_id.clone(),
        candidate_epoch: r.candidate_epoch.to_string(),
        candidate_sha: r.candidate_sha.clone(),
        target_ref: r.target_ref.clone(),
        expected_target_sha: r.expected_target_sha.clone(),
        mode: serde_json::from_value(Value::String(r.mode.clone())).map_err(|_| internal())?,
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        authorized_by: r.authorized_by.clone(),
        confirmed_by: r.confirmed_by.clone(),
        external_ref: r.external_ref.clone(),
        observed_sha: r.observed_sha.clone(),
        reason: serde_json::from_str(&r.reason).map_err(|_| internal())?,
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        updated_at: dt(r.updated_at_ms)?,
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
fn head_matches(row: &EvidenceRow, heads: &[ProviderHeadRow]) -> bool {
    row.conclusion == "PASS"
        && heads.iter().any(|h| {
            h.conclusion == "PASS"
                && row.provider_subject.as_ref() == Some(&h.provider_subject)
                && row.provider_revision == Some(h.provider_revision)
                && row.source == h.source
                && row.kind == h.kind
                && row.check_key.as_ref() == Some(&h.check_key)
                && row.sha256 == h.sha256
        })
}
fn severity_rank(severity: &str) -> u8 {
    match severity {
        "BLOCKER" => 0,
        "HIGH" => 1,
        "MEDIUM" => 2,
        "LOW" => 3,
        "INFO" => 4,
        _ => u8::MAX,
    }
}
fn validate_finding(f: &FindingInput) -> ControlResult<()> {
    if f.fingerprint.len() != 64
        || !f
            .fingerprint
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid("findings.fingerprint"));
    }
    bounded_nonempty(&f.description, 8192, "findings.description")?;
    if let Some(location) = &f.location {
        bounded_nonempty(location, 2048, "findings.location")?;
        if !normalized_path(location) {
            return Err(invalid("findings.location"));
        }
    }
    if let Some(steps) = &f.reproduction {
        bounded_nonempty(steps, 8192, "findings.reproduction")?;
    }
    Ok(())
}
fn finding_dto(row: &FindingRow) -> ControlResult<Finding> {
    Ok(Finding {
        id: row.id.clone(),
        project_id: row.project_id.clone(),
        review_id: row.origin_review_id.clone(),
        severity: serde_json::from_value(Value::String(row.severity.clone()))
            .map_err(|_| internal())?,
        fingerprint: row.fingerprint.clone(),
        location: row.location.clone(),
        description: row.description.clone(),
        reproduction: row.reproduction.clone(),
        status: serde_json::from_value(Value::String(row.status.clone()))
            .map_err(|_| internal())?,
        resolution_review_id: row.resolution_review_id.clone(),
        resolution_sha: row.resolution_sha.clone(),
    })
}
fn evidence_gate(
    rows: &[EvidenceRow],
    policy: &Policy,
    authority: &[co_partner_infrastructure::EvidenceProof],
    heads: &[ProviderHeadRow],
) -> ControlResult<()> {
    for required in &policy.validation.required {
        let kind = enum_text(required.kind)?;
        let current: Vec<_> = authority
            .iter()
            .filter(|p| {
                p.expectation.kind == kind
                    && p.expectation.check_key == required.check_key
                    && required.allowed_sources.contains(&p.expectation.source)
            })
            .collect();
        if current.is_empty() || current.iter().any(|p| p.expectation.conclusion != "PASS") {
            return Err(error(
                ErrorCode::EvidenceRequired,
                "The authoritative latest check result is not PASS.",
            ));
        }
        for p in current {
            let provider = format!(
                "trusted-provider-sha256:{}",
                digest(p.provider_subject.as_bytes())
            );
            if !rows.iter().any(|r| {
                r.verification == "VERIFIED"
                    && r.conclusion == "PASS"
                    && r.provider_subject.as_ref() == Some(&provider)
                    && r.provider_revision == Some(p.provider_revision)
                    && r.kind == kind
                    && r.check_key.as_ref() == Some(&required.check_key)
                    && r.source == p.expectation.source
                    && r.sha256 == p.expectation.sha256
            }) {
                return Err(error(ErrorCode::EvidenceRequired,"The authoritative latest result has not been independently verified and persisted."));
            }
        }
        // Durable observations never regress if a provider record disappears or rolls back.
        for head in heads.iter().filter(|h| {
            h.kind == kind
                && h.check_key == required.check_key
                && required.allowed_sources.contains(&h.source)
        }) {
            let latest = authority.iter().find(|p| {
                format!(
                    "trusted-provider-sha256:{}",
                    digest(p.provider_subject.as_bytes())
                ) == head.provider_subject
                    && p.expectation.source == head.source
                    && p.expectation.kind == head.kind
                    && p.expectation.check_key == head.check_key
            });
            if head.conclusion != "PASS"
                || !latest.is_some_and(|p| {
                    p.provider_revision == head.provider_revision
                        && p.expectation.conclusion == head.conclusion
                        && p.expectation.sha256 == head.sha256
                })
            {
                return Err(error(
                    ErrorCode::EvidenceRequired,
                    "Authoritative provider watermark is failed, missing, conflicting or newer.",
                ));
            }
        }
        let mut latest: BTreeMap<&str, (i64, bool)> = BTreeMap::new();
        for row in rows.iter().filter(|r| {
            r.verification == "VERIFIED"
                && r.kind == kind
                && r.check_key.as_ref() == Some(&required.check_key)
                && required.allowed_sources.contains(&r.source)
        }) {
            let subject = row.provider_subject.as_deref().ok_or_else(internal)?;
            let rev = row.provider_revision.ok_or_else(internal)?;
            let pass = row.conclusion == "PASS";
            match latest.get_mut(subject) {
                None => {
                    latest.insert(subject, (rev, pass));
                }
                Some((previous, previous_pass)) if rev > *previous => {
                    *previous = rev;
                    *previous_pass = pass;
                }
                Some((previous, previous_pass)) if rev == *previous => {
                    *previous_pass &= pass;
                }
                _ => {}
            }
        }
        if latest.is_empty() || latest.values().any(|(_, pass)| !*pass) {
            return Err(error(
                ErrorCode::EvidenceRequired,
                "Latest independently verified checks do not satisfy the frozen policy.",
            ));
        }
    }
    Ok(())
}
fn retry_delay(
    frozen: &RetryPolicy,
    current: &RetryPolicy,
    attempt: i64,
    execution_id: &str,
) -> Option<i64> {
    let base = i64::from(frozen.base_seconds.max(current.base_seconds)) * 1000;
    let cap = i64::from(frozen.max_seconds.min(current.max_seconds)) * 1000;
    if base > cap {
        return None;
    }
    let exponent = attempt.saturating_sub(1).clamp(0, 20) as u32;
    let scaled = base.saturating_mul(1_i64 << exponent).min(cap);
    let random = Sha256::digest(execution_id.as_bytes());
    let jitter = i64::from(u16::from_be_bytes([random[0], random[1]])) % (scaled / 5 + 1);
    Some(scaled.saturating_add(jitter).min(cap))
}
fn safe_execution_summary(summary: &str) -> String {
    let safe = audit_reason(summary);
    // Unknown arbitrary strings may themselves be naked credentials. Store no raw
    // substrings; keep only predefined safe summaries and a normalized digest.
    format!(
        "{} [reason-sha256:{}]",
        safe["summary"].as_str().unwrap_or("redacted"),
        safe["reason_sha256"].as_str().unwrap_or("unavailable")
    )
}
async fn expire_live_execution(
    tx: &mut dyn ControlTransaction,
    context: &WriteContext<'_>,
    execution: &ExecutionRow,
) -> ControlResult<()> {
    if !tx
        .mark_execution_expired(&execution.project_id, &execution.id, context.now)
        .await?
        || !tx
            .mark_item_reconciliation_blocked(
                &execution.project_id,
                &execution.work_item_id,
                context.now,
            )
            .await?
    {
        return Err(internal());
    }
    tx.insert_event(&context.event(
        &execution.project_id,
        "EXECUTION",
        &execution.id,
        "LEASE_EXPIRED",
        json!({"work_item_id":execution.work_item_id,"reconciliation":"PENDING"}),
    ))
    .await
}
async fn claim_profile(
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    project: &str,
) -> ControlResult<ExecutorProfileRow> {
    authorize(tx, actor, project, &["DEVELOPER", "VALIDATOR", "REVIEWER"]).await?;
    let principal = tx
        .principal(&actor.principal_id)
        .await?
        .filter(|p| p.enabled && matches!(p.kind.as_str(), "HUMAN" | "EXECUTOR"))
        .ok_or_else(|| error(ErrorCode::Forbidden, "A registered actor is required."))?;
    tx.executor_profile(&principal.id)
        .await?
        .filter(|p| p.enabled && (p.engine == HUMAN_REVIEW) == (principal.kind == "HUMAN"))
        .ok_or_else(|| {
            error(
                ErrorCode::Forbidden,
                "An enabled executor profile is required.",
            )
        })
}
fn phase_name(phase: WorkPhase) -> &'static str {
    match phase {
        WorkPhase::Develop => "DEVELOP",
        WorkPhase::Validate => "VALIDATE",
        WorkPhase::Review => "REVIEW",
        WorkPhase::Deliver => "DELIVER",
    }
}
fn phase_role(phase: &str) -> Option<&'static str> {
    match phase {
        "DEVELOP" => Some("DEVELOPER"),
        "VALIDATE" => Some("VALIDATOR"),
        "REVIEW" => Some("REVIEWER"),
        _ => None,
    }
}
fn claim_position(row: &WorkRow) -> ClaimPosition {
    ClaimPosition {
        priority: row.priority,
        available_at_ms: row.available_at_ms,
        created_at_ms: row.created_at_ms,
        id: row.id.clone(),
    }
}
fn validate_claim_input(input: &WorkItemClaim, profile: &ExecutorProfileRow) -> ControlResult<()> {
    if input
        .work_item_id
        .as_ref()
        .is_some_and(|id| !canonical_uuid(id))
    {
        return Err(not_found());
    }
    if input.phase == Some(WorkPhase::Deliver) {
        return Err(invalid("phase"));
    }
    if let Some(requested) = &input.capabilities {
        let registered: Vec<String> =
            serde_json::from_str(&profile.capabilities_json).map_err(|_| internal())?;
        if requested.len() > 100
            || has_duplicates(requested)
            || requested.iter().any(|c| !registered.contains(c))
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Capability restriction cannot add privileges.",
            ));
        }
    }
    Ok(())
}
fn required_for_phase(item: &WorkRow) -> ControlResult<Vec<String>> {
    if let Some(raw) = &item.phase_required_capabilities_json {
        let cap: PhaseCapabilities = serde_json::from_str(raw).map_err(|_| internal())?;
        return match item.phase.as_str() {
            "DEVELOP" => Ok(cap.develop),
            "VALIDATE" => Ok(cap.validate),
            "REVIEW" => Ok(cap.review),
            "DELIVER" => Ok(cap.deliver),
            _ => Err(internal()),
        };
    }
    serde_json::from_str(&item.required_capabilities_json).map_err(|_| internal())
}
fn claim_security(
    resources_manager: Option<&TrustedResourceManager>,
    item: &WorkRow,
    profile: &ExecutorProfileRow,
    frozen: &Policy,
    current: &Policy,
    input: &WorkItemClaim,
) -> ControlResult<Option<Vec<String>>> {
    if (profile.engine == HUMAN_REVIEW && item.phase != "REVIEW")
        || !frozen.allowed_engines.contains(&profile.engine)
        || !current.allowed_engines.contains(&profile.engine)
    {
        return Ok(None);
    }
    let registered: Vec<String> =
        serde_json::from_str(&profile.capabilities_json).map_err(|_| internal())?;
    let required = required_for_phase(item)?;
    let paths: Vec<String> =
        serde_json::from_str(&item.allowed_paths_json).map_err(|_| internal())?;
    if required.iter().any(|c| {
        !registered.contains(c)
            || !frozen.allowed_capabilities.contains(c)
            || !current.allowed_capabilities.contains(c)
            || input.capabilities.as_ref().is_some_and(|r| !r.contains(c))
    }) || paths.iter().any(|p| {
        !frozen.allowed_paths.iter().any(|a| path_within(p, a))
            || !current.allowed_paths.iter().any(|a| path_within(p, a))
    }) {
        return Ok(None);
    }
    let mut resources = BTreeSet::new();
    for key in frozen
        .resource_policy
        .exclusive_keys
        .iter()
        .chain(&current.resource_policy.exclusive_keys)
    {
        // Exact canonical global physical identity must be independently allowlisted
        // by the trusted deployment, never merely named in an owner policy.
        if key.starts_with("global:")
            && !resources_manager.is_some_and(|m| m.permits(&item.project_id, key))
        {
            return Ok(None);
        }
        resources.insert(canonical_resource(&item.project_id, key)?);
    }
    Ok(Some(resources.into_iter().collect()))
}
async fn verify_claim_replay(
    resources: Option<&TrustedResourceManager>,
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    project: &str,
    response: &ApiSuccess<ClaimResult>,
) -> ControlResult<()> {
    if let ClaimResult::Claimed { assignment, .. } = &response.result {
        let live = tx
            .execution_row(project, &assignment.execution.id)
            .await?
            .ok_or_else(not_found)?;
        if live.principal_id != actor.principal_id
            || !matches!(live.state.as_str(), "LEASED" | "RUNNING")
            || live.reconciliation_state == "PENDING"
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The original execution lease is no longer valid.",
            ));
        }
        if live.lease_expires_at_ms <= Utc::now().timestamp_millis() {
            return Err(error(
                ErrorCode::LeaseExpired,
                "The original execution lease expired.",
            ));
        }
        let profile = claim_profile(tx, actor, project).await?;
        authorize_execution_owner(tx, actor, &live).await?;
        let item = tx
            .work_row(project, &live.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let run = tx
            .run_by_id(project, &item.run_id)
            .await?
            .ok_or_else(not_found)?;
        let current_project = tx.project(project).await?.ok_or_else(not_found)?;
        if item.state != "RUNNING"
            || item.fence_seq != live.fence
            || live.fence.to_string() != assignment.execution.fence
            || run.id != assignment.run.id
            || run.base_sha != assignment.workspace_spec.base_sha
            || !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
        {
            return Err(error(
                ErrorCode::StaleFence,
                "The original assignment no longer matches current work.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(project, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(project, current_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check = WorkItemClaim {
            project_id: project.into(),
            idempotency_key: "replay".into(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(resources, &item, &profile, &frozen, &current, &check)?;
        let occupied = tx.active_resources(project, &live.id).await?;
        if live.engine.as_ref() != Some(&profile.engine)
            || !required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| occupied.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The original assignment no longer satisfies current security.",
            ));
        }
    }
    Ok(())
}
async fn finish_no_work(
    mut tx: Box<dyn ControlTransaction>,
    context: &WriteContext<'_>,
    project: &str,
    reason: &str,
) -> ControlResult<ApiSuccess<ClaimResult>> {
    let result = ClaimResult::NotClaimed {
        claimed: false,
        reason: reason.into(),
        retry_after_ms: 3000,
    };
    let event = context.event(
        project,
        "PROJECT",
        project,
        "CLAIM_NO_WORK",
        json!({"reason":reason}),
    );
    let result = context.finish(&mut *tx, result, event).await?;
    tx.commit().await?;
    Ok(result)
}
fn work_dto(
    r: &WorkRow,
    deps: Vec<String>,
    counts: BTreeMap<String, u64>,
    active: Option<String>,
) -> ControlResult<WorkItem> {
    Ok(WorkItem {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        plan_key: r.plan_key.clone(),
        title: r.title.clone(),
        instructions: r.instructions.clone(),
        criterion_ids: serde_json::from_str(&r.criterion_ids_json).map_err(|_| internal())?,
        dependency_ids: deps,
        allowed_paths: serde_json::from_str(&r.allowed_paths_json).map_err(|_| internal())?,
        phase_required_capabilities: r
            .phase_required_capabilities_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| internal())?,
        required_capabilities: serde_json::from_str(&r.required_capabilities_json)
            .map_err(|_| internal())?,
        resource_keys: serde_json::from_str(&r.resource_keys_json).map_err(|_| internal())?,
        role: serde_json::from_value(Value::String(r.role.clone())).map_err(|_| internal())?,
        phase: serde_json::from_value(Value::String(r.phase.clone())).map_err(|_| internal())?,
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        blocked_reason: r.block_reason.clone(),
        paused_from: r
            .paused_from
            .as_ref()
            .map(|s| serde_json::from_value(Value::String(s.clone())).map_err(|_| internal()))
            .transpose()?,
        priority: u8::try_from(r.priority).map_err(|_| internal())?,
        attempt_counts: counts,
        candidate_sha: r.candidate_sha.clone(),
        candidate_epoch: r.candidate_epoch.to_string(),
        revision: r.revision.to_string(),
        available_at: dt(r.available_at_ms)?,
        active_execution_id: active,
    })
}
fn execution_dto(r: &ExecutionRow) -> ControlResult<Execution> {
    Ok(Execution {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        work_item_id: r.work_item_id.clone(),
        phase: serde_json::from_value(Value::String(r.phase.clone())).map_err(|_| internal())?,
        attempt_no: r.attempt_no.to_string(),
        fence: r.fence.to_string(),
        actor_id: r.principal_id.clone(),
        engine: r.engine.clone(),
        model_label: r.model_label.clone(),
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        leased_at: dt(r.leased_at_ms)?,
        lease_expires_at: dt(r.lease_expires_at_ms)?,
        heartbeat_seq: r.heartbeat_seq.to_string(),
        last_heartbeat_at: r.last_heartbeat_at_ms.map(dt).transpose()?,
        candidate_epoch: if r.candidate_epoch == 0 {
            None
        } else {
            Some(r.candidate_epoch.to_string())
        },
        candidate_sha: r.candidate_sha.clone(),
        external_ref: r.external_ref.clone(),
        outcome_code: r.outcome_code.clone(),
        summary: r.summary.clone(),
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
fn valid_resource_label(key: &str) -> bool {
    let Some((scope, id)) = key.split_once(':') else {
        return false;
    };
    matches!(scope, "project" | "global")
        && !id.is_empty()
        && id.len() <= 128
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b':')
        })
}
fn canonical_resource(project: &str, key: &str) -> ControlResult<String> {
    if !valid_resource_label(key) {
        return Err(invalid("resource_policy.exclusive_keys"));
    }
    let (scope, id) = key.split_once(':').ok_or_else(internal)?;
    Ok(if scope == "project" {
        format!("project:{project}:{id}")
    } else {
        key.to_owned()
    })
}
fn plan_invalid() -> ControlError {
    error(
        ErrorCode::PlanInvalid,
        "Plan is invalid or outside the frozen policy.",
    )
}
fn validate_plan(
    plan: &PlanInput,
    criteria: &[AcceptanceCriterion],
    policy: &Policy,
) -> ControlResult<()> {
    if plan.items.is_empty()
        || plan.items.len() > 100
        || plan.items.iter().map(|i| i.depends_on.len()).sum::<usize>() > 1000
    {
        return Err(plan_invalid());
    }
    let keys: BTreeSet<_> = plan.items.iter().map(|i| i.key.as_str()).collect();
    if keys.len() != plan.items.len() || !keys.contains(plan.delivery_key.as_str()) {
        return Err(plan_invalid());
    }
    let criterion_set: BTreeSet<_> = criteria.iter().map(|c| c.id.as_str()).collect();
    let mut covered = BTreeSet::new();
    let mut graph = BTreeMap::new();
    for item in &plan.items {
        bounded_nonempty(&item.key, 128, "plan.key")?;
        bounded_nonempty(&item.title, 4096, "plan.title")?;
        bounded_nonempty(&item.instructions, 65536, "plan.instructions")?;
        let item_criteria: BTreeSet<_> = item.criterion_ids.iter().map(String::as_str).collect();
        let dependencies: BTreeSet<_> = item.depends_on.iter().map(String::as_str).collect();
        if item_criteria.len() != item.criterion_ids.len()
            || !item_criteria.is_subset(&criterion_set)
            || dependencies.len() != item.depends_on.len()
            || !dependencies.is_subset(&keys)
            || dependencies.contains(item.key.as_str())
        {
            return Err(plan_invalid());
        }
        covered.extend(item_criteria);
        if let Some(stages) = &item.phase_required_capabilities {
            if !item.required_capabilities.is_empty()
                || [
                    &stages.develop,
                    &stages.validate,
                    &stages.review,
                    &stages.deliver,
                ]
                .into_iter()
                .any(|s| {
                    s.len() > 100
                        || has_duplicates(s)
                        || s.iter().any(|c| !policy.allowed_capabilities.contains(c))
                })
            {
                return Err(plan_invalid());
            }
        }
        if item.allowed_paths.is_empty()
            || item.allowed_paths.len() > 100
            || item.required_capabilities.len() > 100
            || item.resource_keys.len() > 100
            || item.allowed_paths.iter().any(|p| {
                !normalized_path(p)
                    || !policy
                        .allowed_paths
                        .iter()
                        .any(|allowed| path_within(p, allowed))
            })
            || item
                .required_capabilities
                .iter()
                .any(|c| !policy.allowed_capabilities.contains(c))
            || item
                .resource_keys
                .iter()
                .any(|k| !policy.resource_policy.exclusive_keys.contains(k))
            || has_duplicates(&item.allowed_paths)
            || has_duplicates(&item.required_capabilities)
            || has_duplicates(&item.resource_keys)
        {
            return Err(plan_invalid());
        }
        graph.insert(item.key.as_str(), dependencies);
    }
    if covered != criterion_set {
        return Err(plan_invalid());
    }
    // Kahn's algorithm verifies cycles even in disconnected components; then predecessor
    // reachability from the unique anchor prevents unintegrated work.
    let mut remaining = graph.clone();
    let mut removed = 0;
    while !remaining.is_empty() {
        let ready: Vec<_> = remaining
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(k, _)| *k)
            .collect();
        if ready.is_empty() {
            return Err(error(
                ErrorCode::PlanCycle,
                "Plan contains a dependency cycle.",
            ));
        }
        removed += ready.len();
        for key in ready {
            remaining.remove(key);
            for deps in remaining.values_mut() {
                deps.remove(key);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![plan.delivery_key.as_str()];
    while let Some(key) = stack.pop() {
        if seen.insert(key) {
            stack.extend(graph[key].iter().copied());
        }
    }
    if seen.len() != removed {
        return Err(plan_invalid());
    }
    Ok(())
}
fn has_duplicates(values: &[String]) -> bool {
    values.iter().collect::<BTreeSet<_>>().len() != values.len()
}
fn path_within(path: &str, allowed: &str) -> bool {
    // Only a literal match or a provable recursive directory scope is accepted. Do not
    // guess that independently supplied wildcard expressions are equivalent.
    if allowed == "**" || path == allowed {
        return true;
    }
    let Some(prefix) = allowed.strip_suffix("/**") else {
        return false;
    };
    if prefix.contains(['*', '?', '[', ']']) {
        return false;
    }
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.starts_with('/'))
}
fn stable_criteria(old: &[AcceptanceCriterion], new: &[AcceptanceCriterion]) -> ControlResult<()> {
    let mut previous: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut next: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for criterion in old {
        previous
            .entry(&criterion.text)
            .or_default()
            .insert(&criterion.id);
    }
    for criterion in new {
        next.entry(&criterion.text)
            .or_default()
            .insert(&criterion.id);
    }
    for (text, ids) in previous {
        if let Some(new_ids) = next.get(text) {
            if ids.intersection(new_ids).count() < ids.len().min(new_ids.len()) {
                return Err(invalid("acceptance_criteria.id"));
            }
        }
    }
    Ok(())
}

struct Content<'a> {
    base: Option<RepositoryBase>,
    title: &'a str,
    body: &'a str,
    acceptance: &'a [AcceptanceCriterion],
    references: &'a [RequirementReference],
    priority: u8,
}
impl<'a> Content<'a> {
    fn new(
        title: &'a str,
        body: &'a str,
        acceptance: &'a [AcceptanceCriterion],
        references: &'a [RequirementReference],
        priority: u8,
    ) -> ControlResult<Self> {
        bounded_nonempty(title, 4096, "title")?;
        if body.len() > 256 * 1024 {
            return Err(limit("body_markdown"));
        }
        if acceptance.len() > 100 {
            return Err(limit("acceptance_criteria"));
        }
        if references.len() > 100 {
            return Err(limit("references"));
        }
        if priority > 100 {
            return Err(invalid("priority"));
        }
        let mut ids = BTreeSet::new();
        for criterion in acceptance {
            bounded_nonempty(&criterion.id, 256, "acceptance_criteria.id")?;
            if !ids.insert(&criterion.id) {
                return Err(invalid("acceptance_criteria.id"));
            }
            if criterion.text.len() > 4096 {
                return Err(limit("acceptance_criteria.text"));
            }
        }
        for reference in references {
            bounded_nonempty(&reference.label, 1024, "references.label")?;
            bounded_nonempty(&reference.uri, 4096, "references.uri")?;
            let uri = url::Url::parse(&reference.uri).map_err(|_| invalid("references.uri"))?;
            if !matches!(uri.scheme(), "https" | "artifact") || uri.password().is_some() {
                return Err(invalid("references.uri"));
            }
            if reference.sha256.as_deref().is_some_and(|sha| {
                sha.len() != 64
                    || !sha
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }) {
                return Err(invalid("references.sha256"));
            }
        }
        Ok(Self {
            base: None,
            title,
            body,
            acceptance,
            references,
            priority,
        })
    }
    fn record(
        &self,
        row: &RequirementRow,
        version: i64,
        actor: &str,
        now: i64,
    ) -> ControlResult<VersionRow> {
        let mut content = json!({"title":self.title,"body_markdown":self.body,"acceptance_criteria":self.acceptance,"references":self.references,"priority":self.priority});
        if let Some(b) = &self.base {
            content["repository_base"] = serde_json::to_value(b).map_err(|_| internal())?;
        }
        Ok(VersionRow {
            repository_base_json: self.base.as_ref().map(canonical).transpose()?,
            project_id: row.project_id.clone(),
            requirement_id: row.id.clone(),
            version,
            title: self.title.into(),
            body_markdown: self.body.into(),
            acceptance_json: canonical(&self.acceptance)?,
            references_json: canonical(&self.references)?,
            priority: i64::from(self.priority),
            content_sha256: digest(canonical(&content)?.as_bytes()),
            created_by: actor.into(),
            created_at_ms: now,
        })
    }
}
fn decode_repo(raw: &Option<String>) -> ControlResult<Option<RepositoryBase>> {
    raw.as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| internal())
}
fn scoped_project(mut p: ProjectRow, raw: &Option<String>) -> ControlResult<ProjectRow> {
    if let Some(b) = decode_repo(raw)? {
        p.repository_url = b.repository_url;
        p.target_ref = b.base_ref;
    }
    Ok(p)
}
fn project_dto(r: &ProjectRow) -> ControlResult<Project> {
    Ok(Project {
        id: r.id.clone(),
        slug: r.slug.clone(),
        name: r.name.clone(),
        repository_url: r.repository_url.clone(),
        target_ref: r.target_ref.clone(),
        enabled: r.enabled,
        policy_version: r.policy_version.to_string(),
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        updated_at: dt(r.updated_at_ms)?,
    })
}
fn policy_dto(r: &PolicyRow) -> ControlResult<PolicyVersion> {
    Ok(PolicyVersion {
        version: r.version.to_string(),
        digest: r.digest.clone(),
        policy: serde_json::from_str(&r.policy_json).map_err(|_| internal())?,
    })
}
fn derived(state: &str, has_execution: bool) -> ControlResult<RequirementStatus> {
    match state {
        "NONE" => Ok(RequirementStatus::Draft),
        "ACTIVE" if !has_execution => Ok(RequirementStatus::Ready),
        "ACTIVE" => Ok(RequirementStatus::Active),
        "PAUSED" => Ok(RequirementStatus::Paused),
        "CANCELLING" => Ok(RequirementStatus::Cancelling),
        "CANCELLED" => Ok(RequirementStatus::Cancelled),
        "DONE" => Ok(RequirementStatus::Done),
        _ => Err(internal()),
    }
}
fn run_dto(r: &RunRow) -> ControlResult<Run> {
    let state = match r.state.as_str() {
        "ACTIVE" => RunState::Active,
        "PAUSED" => RunState::Paused,
        "CANCELLING" => RunState::Cancelling,
        "CANCELLED" => RunState::Cancelled,
        "DONE" => RunState::Done,
        _ => return Err(internal()),
    };
    Ok(Run {
        repository_base: decode_repo(&r.repository_base_json)?,
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        requirement_id: r.requirement_id.clone(),
        requirement_version: r.requirement_version.to_string(),
        run_no: r.run_no.to_string(),
        policy_version: r.policy_version.to_string(),
        policy_digest: r.policy_digest.clone(),
        base_sha: r.base_sha.clone(),
        base_verification: if r.base_verified {
            BaseVerification::Verified
        } else {
            BaseVerification::Unverified
        },
        state,
        revision: r.revision.to_string(),
        delivery_item_id: r.delivery_item_id.clone(),
        created_at: dt(r.created_at_ms)?,
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
fn version_dto(r: &VersionRow) -> ControlResult<RequirementVersion> {
    Ok(RequirementVersion {
        repository_base: decode_repo(&r.repository_base_json)?,
        project_id: r.project_id.clone(),
        requirement_id: r.requirement_id.clone(),
        version: r.version.to_string(),
        title: r.title.clone(),
        body_markdown: r.body_markdown.clone(),
        acceptance_criteria: serde_json::from_str(&r.acceptance_json).map_err(|_| internal())?,
        references: serde_json::from_str(&r.references_json).map_err(|_| internal())?,
        content_sha256: r.content_sha256.clone(),
        created_by: r.created_by.clone(),
        created_at: dt(r.created_at_ms)?,
    })
}
fn requirement_result(
    row: &RequirementRow,
    head: &VersionRow,
    selected: &VersionRow,
    head_run: Option<&RunRow>,
    run: Option<&RunRow>,
) -> ControlResult<RequirementResult> {
    let status = head_run
        .map(|r| derived(&r.state, r.has_execution))
        .transpose()?
        .unwrap_or(RequirementStatus::Draft);
    Ok(RequirementResult {
        requirement: Requirement {
            id: row.id.clone(),
            project_id: row.project_id.clone(),
            external_ref: row.external_ref.clone(),
            head_version: row.head_version.to_string(),
            priority: u8::try_from(head.priority).map_err(|_| internal())?,
            revision: row.revision.to_string(),
            derived_status: status,
            latest_run_id: head_run.map(|r| r.id.clone()),
            created_at: dt(row.created_at_ms)?,
            updated_at: dt(row.updated_at_ms)?,
        },
        version: RequirementVersion {
            repository_base: decode_repo(&selected.repository_base_json)?,
            project_id: selected.project_id.clone(),
            requirement_id: selected.requirement_id.clone(),
            version: selected.version.to_string(),
            title: selected.title.clone(),
            body_markdown: selected.body_markdown.clone(),
            acceptance_criteria: serde_json::from_str(&selected.acceptance_json)
                .map_err(|_| internal())?,
            references: serde_json::from_str(&selected.references_json).map_err(|_| internal())?,
            content_sha256: selected.content_sha256.clone(),
            created_by: selected.created_by.clone(),
            created_at: dt(selected.created_at_ms)?,
        },
        run: run.map(run_dto).transpose()?,
    })
}
fn summary_dto(facts: SummaryFacts) -> ControlResult<StatusSummary> {
    let mut summary = StatusSummary::default();
    for (state, has_execution, count) in facts.requirements {
        let status = derived(&state, has_execution)?;
        let label = serde_json::to_value(status)
            .map_err(|_| internal())?
            .as_str()
            .ok_or_else(internal)?
            .to_owned();
        *summary.requirements_by_status.entry(label).or_default() +=
            u64::try_from(count).map_err(|_| internal())?;
    }
    for (phase, state, count) in facts.work_items {
        summary.items_by_phase_state.insert(
            format!("{phase}/{state}"),
            u64::try_from(count).map_err(|_| internal())?,
        );
    }
    summary.live_executions = u64::try_from(facts.live_executions).map_err(|_| internal())?;
    summary.open_decisions = u64::try_from(facts.open_decisions).map_err(|_| internal())?;
    summary.open_deliveries = u64::try_from(facts.open_deliveries).map_err(|_| internal())?;
    Ok(summary)
}
#[cfg(test)]
mod retry_window_tests {
    use super::*;
    #[test]
    fn corrected_policy_retains_attempt_exponential_and_jitter() {
        let frozen = RetryPolicy {
            base_seconds: 10,
            max_seconds: 300,
            max_reconciliation_seconds: 100,
        };
        let mut current = RetryPolicy {
            base_seconds: 1,
            max_seconds: 5,
            max_reconciliation_seconds: 100,
        };
        assert_eq!(retry_delay(&frozen, &current, 4, "test"), None);
        current.max_seconds = 300;
        let resumed = retry_delay(&frozen, &current, 4, "test").unwrap();
        assert!((80_000..=96_000).contains(&resumed));
        assert_eq!(resumed, retry_delay(&frozen, &current, 4, "test").unwrap());
    }
}
