use super::*;
mod administration;

/// Identity invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct IdentityDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
}
impl IdentityDomain {
    pub async fn web_login(
        &self,
        login: &str,
        password: String,
        prior: Option<&str>,
    ) -> IdentityResult<crate::contracts::web_session::WebLoginResult> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_login(login, password, prior)
            .await
    }
    pub async fn web_validate(
        &self,
        raw: &str,
    ) -> IdentityResult<crate::contracts::web_session::WebSessionInfo> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_validate(raw)
            .await
    }
    pub async fn web_revoke(&self, raw: &str, sid: &str) -> IdentityResult<bool> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_revoke(raw, sid)
            .await
    }
    pub async fn web_rotate(&self, raw: &str, password: String) -> IdentityResult<()> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_rotate(raw, password)
            .await
    }
    pub fn identity_enabled(&self) -> bool {
        self.identity.is_some()
    }
    pub fn site_profile(&self) -> Option<SiteProfile> {
        self.identity.as_ref().map(|s| s.profile().clone())
    }
    pub async fn key_auth(&self, raw: &str) -> IdentityResult<KeyIdentity> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::AccessDenied)?
            .verify_key(raw)
            .await
    }
    pub async fn register_access_client(
        &self,
        r: ClientRegistration,
    ) -> IdentityResult<serde_json::Value> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::AccessDenied)?
            .register_access_client(r)
            .await
    }
    pub async fn first_access_key(&self, r: FirstKeyRequest) -> IdentityResult<serde_json::Value> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::AccessDenied)?
            .first_access_key(r)
            .await
    }
    pub async fn issue_web_setup(&self) -> IdentityResult<String> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .issue_web_setup()
            .await
    }
    pub async fn web_setup_status(
        &self,
    ) -> IdentityResult<crate::contracts::web_admin::SetupStatus> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_setup_status()
            .await
    }
    pub async fn web_enroll(
        &self,
        input: crate::contracts::web_admin::WebEnrollment,
    ) -> IdentityResult<crate::contracts::web_admin::WebEnrollmentReceipt> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .web_enroll(input)
            .await
    }
    pub async fn workbench_identity(&self, token: &str) -> IdentityResult<String> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .workbench_identity(token)
            .await
    }
    pub async fn identity_initialize(&self) -> IdentityResult<()> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .initialize()
            .await
    }
    pub async fn identity_owner_preview(&self, id: &str) -> IdentityResult<OwnerBinding> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .owner_preview(id)
            .await
    }
    pub async fn identity_enroll(
        &self,
        input: LocalNativeAccount,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .enroll(input)
            .await
    }
    pub async fn identity_account_checkpoint(
        &self,
        login: &str,
    ) -> IdentityResult<NativeCredentialCheckpoint> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .account_checkpoint(login)
            .await
    }
    pub async fn identity_account_preview(
        &self,
        login: &str,
        recover: bool,
    ) -> IdentityResult<NativeAccountPreview> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .account_preview(login, recover)
            .await
    }
    pub async fn identity_rotate_local(
        &self,
        input: LocalPasswordChange,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .rotate_local(input)
            .await
    }
    pub async fn identity_change_authenticated(
        &self,
        actor: &AuthContext,
        current: String,
        new: String,
    ) -> IdentityResult<()> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .change_authenticated(
                &actor.principal_id,
                actor
                    .web_session_id
                    .as_deref()
                    .ok_or(IdentityError::AccessDenied)?,
                current,
                new,
            )
            .await
    }
    pub async fn identity_restore_lock(&self) -> IdentityResult<()> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .restore_lock()
            .await
    }
    pub async fn identity_disable_login(&self, login: &str) -> IdentityResult<()> {
        self.identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?
            .disable_login(login)
            .await
    }
}
impl IdentityDomain {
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
}
impl IdentityDomain {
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
                    "Unknown or disabled principal.",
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
        authenticate(&mut tx, actor).await?;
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
}
impl IdentityDomain {
    pub async fn web_disable_principal(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::DisablePrincipal,
    ) -> ControlResult<ApiSuccess<Value>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut tx, actor).await?;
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
        if let Some(r) = cx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let facts = tx
            .principal_disable_facts(&actor.principal_id, &input.principal_id)
            .await?;
        if !facts.administrator_active
            || !facts.target_active
            || facts.projects_without_other_owner
            || facts.last_administrator
        {
            return Err(error(ErrorCode::Forbidden,"The identity cannot be disabled; preserve the last enabled administrator and project OWNER."));
        }
        let live = tx.live_executions(Some(&input.principal_id), None).await?;
        revoke_executions(&mut tx, &cx, live).await?;
        invalidate_manual_authorizations(&mut tx, &cx, None, Some(&input.principal_id)).await?;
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
                &mut tx,
                json!({"id":input.principal_id,"enabled":false}),
                event,
            )
            .await?;
        tx.commit().await?;
        Ok(response)
    }
}
