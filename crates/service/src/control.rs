//! Application use-case entry points, delegating behavior to Domain only.
use co_partner_contracts::native_oauth::*;
use co_partner_contracts::v1::*;
use co_partner_domain::ControlDomain;

/// Services for durable project and requirement use cases.
#[derive(Clone)]
pub struct ControlService {
    domain: ControlDomain,
}
impl ControlService {
    pub async fn wait_observation(&self, seen: u64) -> u64 {
        self.domain.wait_observation(seen).await
    }
    pub async fn observation_stamp(&self, actor: &AuthContext) -> ControlResult<(i64, i64)> {
        self.domain.observation_stamp(actor).await
    }
    pub async fn observe(
        &self,
        actor: &AuthContext,
        q: &co_partner_contracts::observer::Observation,
    ) -> ControlResult<co_partner_contracts::observer::ObservationPage> {
        let mut page = self.domain.observe(actor, q).await?;
        if let (co_partner_contracts::observer::Topic::Detail, Some(project)) =
            (q.topic, q.project.as_ref())
        {
            let eligible = self
                .domain
                .work_item_list(
                    actor,
                    WorkItemList {
                        project_id: project.clone(),
                        limit: Some(100),
                        cursor: None,
                        run_id: None,
                        requirement_id: q.requirement.clone(),
                        phase: None,
                        state: None,
                        eligible_only: Some(true),
                        capabilities: None,
                    },
                )
                .await?;
            page.meta["claimability"] = if !eligible.items.is_empty() {
                "ELIGIBLE"
            } else if eligible.next_cursor.is_some() {
                "UNKNOWN"
            } else {
                "NOT_ELIGIBLE"
            }
            .into();
        }
        Ok(page)
    }
    pub fn new(domain: ControlDomain) -> Self {
        Self { domain }
    }
    pub async fn web_login(
        &self,
        login: &str,
        password: String,
        prior: Option<&str>,
    ) -> OAuthResult<co_partner_contracts::web_session::WebLoginResult> {
        self.domain.web_login(login, password, prior).await
    }
    pub async fn web_validate(
        &self,
        raw: &str,
    ) -> OAuthResult<co_partner_contracts::web_session::WebSessionInfo> {
        self.domain.web_validate(raw).await
    }
    pub async fn web_revoke(&self, raw: &str, sid: &str) -> OAuthResult<bool> {
        self.domain.web_revoke(raw, sid).await
    }
    pub async fn web_rotate(&self, raw: &str, password: String) -> OAuthResult<()> {
        self.domain.web_rotate(raw, password).await
    }
    pub fn native_oauth_enabled(&self) -> bool {
        self.domain.native_oauth_enabled()
    }
    pub async fn issue_web_setup(&self) -> OAuthResult<String> {
        self.domain.issue_web_setup().await
    }
    pub async fn web_setup_status(
        &self,
    ) -> OAuthResult<co_partner_contracts::web_admin::SetupStatus> {
        self.domain.web_setup_status().await
    }
    pub async fn web_enroll(
        &self,
        input: co_partner_contracts::web_admin::WebEnrollment,
        setup: bool,
    ) -> OAuthResult<co_partner_contracts::web_admin::WebEnrollmentReceipt> {
        self.domain.web_enroll(input, setup).await
    }
    pub async fn workbench_identity(&self, token: &str) -> OAuthResult<String> {
        self.domain.workbench_identity(token).await
    }
    pub async fn identity_mutate(
        &self,
        token: &str,
        cmd: co_partner_contracts::web_admin::IdentityEnvelope,
    ) -> OAuthResult<serde_json::Value> {
        self.domain.identity_mutate(token, cmd).await
    }
    pub async fn history_preview(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::history::HistoryBatch,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_preview(actor, input).await
    }
    pub async fn history_commit(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::history::HistoryCommit,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_commit(actor, input).await
    }
    pub async fn history_archive(
        &self,
        actor: &AuthContext,
        input: co_partner_contracts::history::HistoryArchive,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_archive(actor, input).await
    }
    pub async fn web_business(
        &self,
        actor: &AuthContext,
        cmd: co_partner_contracts::web_admin::BusinessMutation,
    ) -> ControlResult<serde_json::Value> {
        use co_partner_contracts::web_admin::BusinessMutation::*;
        macro_rules! result {
            ($method:ident,$input:expr) => {
                serde_json::to_value(self.domain.$method(actor, $input).await?.result).map_err(
                    |_| ControlError {
                        code: ErrorCode::InternalError,
                        message: "Result encoding failed.".into(),
                        retryable: false,
                        details: Default::default(),
                    },
                )
            };
        }
        match cmd {
            ProjectCreate(v) => result!(project_register, v),
            ProjectRename(v) => result!(web_project_rename, v),
            ProjectPolicy(v) => result!(project_policy_update, v),
            ProjectEnabled(v) => result!(project_set_enabled, v),
            MemberSet(v) => result!(project_member_set, v),
            ExecutorRegister(v) => result!(executor_register, v),
            PrincipalDisable(v) => result!(web_disable_principal, v),
            RequirementCreate(v) => result!(requirement_create, v),
            RequirementUpdate(v) => result!(requirement_update, v),
            RequirementArchive(v) => result!(web_requirement_archive, v),
            RequirementActivate(v) => result!(requirement_activate, v),
            RunPause(v) => result!(requirement_pause, v),
            RunResume(v) => result!(requirement_resume, v),
            RunCancel(v) => result!(requirement_cancel, v),
            WorkPause(v) => result!(work_item_pause, v),
            WorkResume(v) => result!(work_item_resume, v),
            WorkCancel(v) => result!(work_item_cancel, v),
            DecisionResolve(v) => result!(decision_resolve, v),
            Reconcile(v) => result!(execution_reconcile, v),
            EvidenceAttest(v) => result!(evidence_attest, v),
        }
    }
    pub async fn oauth_initialize(&self) -> OAuthResult<()> {
        self.domain.oauth_initialize().await
    }
    pub async fn oauth_owner_preview(&self, id: &str) -> OAuthResult<OwnerBinding> {
        self.domain.oauth_owner_preview(id).await
    }
    pub async fn oauth_enroll(
        &self,
        input: LocalNativeAccount,
    ) -> OAuthResult<NativeEnrollmentReceipt> {
        self.domain.oauth_enroll(input).await
    }
    pub async fn oauth_account_checkpoint(
        &self,
        login: &str,
    ) -> OAuthResult<NativeCredentialCheckpoint> {
        self.domain.oauth_account_checkpoint(login).await
    }
    pub async fn oauth_account_preview(
        &self,
        login: &str,
        recover: bool,
    ) -> OAuthResult<NativeAccountPreview> {
        self.domain.oauth_account_preview(login, recover).await
    }
    pub async fn oauth_rotate_local(
        &self,
        input: LocalPasswordChange,
    ) -> OAuthResult<NativeEnrollmentReceipt> {
        self.domain.oauth_rotate_local(input).await
    }
    pub async fn oauth_change_authenticated(
        &self,
        actor: &AuthContext,
        current: String,
        new: String,
    ) -> OAuthResult<()> {
        self.domain
            .oauth_change_authenticated(actor, current, new)
            .await
    }
    pub async fn oauth_register_client(
        &self,
        input: LocalNativeClient,
    ) -> OAuthResult<Option<String>> {
        self.domain.oauth_register_client(input).await
    }
    pub async fn oauth_reset_grants(&self) -> OAuthResult<()> {
        self.domain.oauth_reset_grants().await
    }
    pub async fn oauth_begin(&self, input: AuthorizationRequest) -> OAuthResult<AuthorizationPage> {
        self.domain.oauth_begin(input).await
    }
    pub async fn oauth_decide(
        &self,
        input: AuthorizationDecision,
    ) -> OAuthResult<AuthorizationRedirect> {
        self.domain.oauth_decide(input).await
    }
    pub async fn oauth_token(&self, input: TokenRequest) -> OAuthResult<TokenReply> {
        self.domain.oauth_token(input).await
    }
    pub async fn oauth_revoke(&self, client: ClientAuthentication, token: &str) -> OAuthResult<()> {
        self.domain.oauth_revoke(client, token).await
    }
    pub async fn oauth_disable_login(&self, login: &str) -> OAuthResult<()> {
        self.domain.oauth_disable_login(login).await
    }
    pub async fn oauth_disable_client(&self, id: &str) -> OAuthResult<()> {
        self.domain.oauth_disable_client(id).await
    }
    pub async fn provision_local_human(&self, human: LocalHuman) -> ControlResult<()> {
        self.domain.provision_local_human(human).await
    }
    pub async fn provision_local_executor(&self, executor: LocalExecutor) -> ControlResult<()> {
        self.domain.provision_local_executor(executor).await
    }
    pub async fn executor_register(
        &self,
        actor: &AuthContext,
        input: ExecutorRegister,
    ) -> ControlResult<ApiSuccess<PrincipalProfile>> {
        self.domain.executor_register(actor, input).await
    }
    pub async fn project_member_set(
        &self,
        actor: &AuthContext,
        input: ProjectMemberSet,
    ) -> ControlResult<ApiSuccess<MembershipResult>> {
        self.domain.project_member_set(actor, input).await
    }
    pub async fn reap_expired(&self) -> ControlResult<(usize, usize)> {
        self.domain.reap_expired().await
    }
    pub fn federated_profile(&self) -> Option<FederatedProfile> {
        self.domain.federated_profile()
    }
    pub async fn federated_auth(&self, token: &str) -> ControlResult<(AuthContext, i64)> {
        self.domain.federated_auth(token).await
    }
    pub async fn authenticate_remote_subject(
        &self,
        issuer: &str,
        subject: &str,
        admin_scope: bool,
    ) -> ControlResult<AuthContext> {
        self.domain
            .authenticate_remote_subject(issuer, subject, admin_scope)
            .await
    }
    pub async fn check_local_identity(&self, actor: &AuthContext) -> ControlResult<()> {
        self.domain.check_local_identity(actor).await
    }
    pub async fn project_register(
        &self,
        actor: &AuthContext,
        input: ProjectRegister,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        self.domain.project_register(actor, input).await
    }
    pub async fn project_get(
        &self,
        actor: &AuthContext,
        input: ProjectGet,
    ) -> ControlResult<ProjectDetails> {
        self.domain.project_get(actor, &input.project_id).await
    }
    pub async fn project_policy_update(
        &self,
        actor: &AuthContext,
        input: ProjectPolicyUpdate,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        self.domain.project_policy_update(actor, input).await
    }
    pub async fn project_set_enabled(
        &self,
        actor: &AuthContext,
        input: ProjectSetEnabled,
    ) -> ControlResult<ApiSuccess<Project>> {
        self.domain.project_set_enabled(actor, input).await
    }
    pub async fn requirement_create(
        &self,
        actor: &AuthContext,
        input: RequirementCreate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        self.domain.requirement_create(actor, input).await
    }
    pub async fn requirement_update(
        &self,
        actor: &AuthContext,
        input: RequirementUpdate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        self.domain.requirement_update(actor, input).await
    }
    pub async fn requirement_activate(
        &self,
        actor: &AuthContext,
        input: RequirementActivate,
    ) -> ControlResult<ApiSuccess<ActivationResult>> {
        self.domain.requirement_activate(actor, input).await
    }
    pub async fn work_item_claim(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        self.domain.work_item_claim(actor, input).await
    }
    pub async fn execution_heartbeat(
        &self,
        actor: &AuthContext,
        input: ExecutionHeartbeat,
    ) -> ControlResult<ApiSuccess<Execution>> {
        self.domain.execution_heartbeat(actor, input).await
    }
    pub async fn execution_report(
        &self,
        actor: &AuthContext,
        input: ExecutionReport,
    ) -> ControlResult<ApiSuccess<ExecutionReportResult>> {
        self.domain.execution_report(actor, input).await
    }
    pub async fn evidence_add(
        &self,
        actor: &AuthContext,
        input: EvidenceAdd,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        self.domain.evidence_add(actor, input).await
    }
    pub async fn evidence_verify(
        &self,
        actor: &AuthContext,
        input: EvidenceVerify,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        self.domain.evidence_verify(actor, input).await
    }
    pub async fn evidence_attest(
        &self,
        actor: &AuthContext,
        input: EvidenceAttest,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        self.domain.evidence_attest(actor, input).await
    }
    pub async fn check_human_reviewer(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<()> {
        self.domain.check_human_reviewer(actor, project).await
    }
    pub async fn review_submit(
        &self,
        actor: &AuthContext,
        input: ReviewSubmit,
    ) -> ControlResult<ApiSuccess<ReviewResult>> {
        self.domain.review_submit(actor, input).await
    }
    pub async fn delivery_prepare(
        &self,
        actor: &AuthContext,
        input: DeliveryPrepare,
    ) -> ControlResult<ApiSuccess<Delivery>> {
        self.domain.delivery_prepare(actor, input).await
    }
    pub async fn delivery_confirm(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        self.domain.delivery_confirm(actor, input).await
    }
    pub async fn execution_list(
        &self,
        actor: &AuthContext,
        input: ExecutionList,
    ) -> ControlResult<ListPage<Execution>> {
        self.domain.execution_list(actor, input).await
    }
    pub async fn evidence_list(
        &self,
        actor: &AuthContext,
        input: EvidenceList,
    ) -> ControlResult<ListPage<Evidence>> {
        self.domain.evidence_list(actor, input).await
    }
    pub async fn delivery_get(
        &self,
        actor: &AuthContext,
        input: DeliveryGet,
    ) -> ControlResult<ListPage<Delivery>> {
        self.domain.delivery_get(actor, input).await
    }
    pub async fn project_list(
        &self,
        actor: &AuthContext,
        input: ProjectList,
    ) -> ControlResult<ListPage<Project>> {
        self.domain.project_list(actor, input).await
    }
    pub async fn work_item_cancel(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.domain.work_item_cancel(actor, input).await
    }
    pub async fn work_item_resume(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.domain.work_item_resume(actor, input).await
    }
    pub async fn work_item_pause(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.domain.work_item_pause(actor, input).await
    }
    pub async fn requirement_cancel(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<RunCancelResult>> {
        self.domain.requirement_cancel(actor, input).await
    }
    pub async fn requirement_resume(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.domain.requirement_resume(actor, input).await
    }
    pub async fn requirement_pause(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.domain.requirement_pause(actor, input).await
    }
    pub async fn execution_reconcile(
        &self,
        actor: &AuthContext,
        input: ExecutionReconcile,
    ) -> ControlResult<ApiSuccess<ReconcileResult>> {
        self.domain.execution_reconcile(actor, input).await
    }
    pub async fn decision_resolve(
        &self,
        actor: &AuthContext,
        input: DecisionResolve,
    ) -> ControlResult<ApiSuccess<DecisionResult>> {
        self.domain.decision_resolve(actor, input).await
    }
    pub async fn decision_list(
        &self,
        actor: &AuthContext,
        input: DecisionList,
    ) -> ControlResult<ListPage<Decision>> {
        self.domain.decision_list(actor, input).await
    }
    pub async fn audit_list(
        &self,
        actor: &AuthContext,
        input: AuditList,
    ) -> ControlResult<ListPage<AuditEvent>> {
        self.domain.audit_list(actor, input).await
    }
    pub async fn finding_list(
        &self,
        actor: &AuthContext,
        input: FindingList,
    ) -> ControlResult<ListPage<Finding>> {
        self.domain.finding_list(actor, input).await
    }
    pub async fn review_list(
        &self,
        actor: &AuthContext,
        input: ReviewList,
    ) -> ControlResult<ListPage<Review>> {
        self.domain.review_list(actor, input).await
    }
    pub async fn execution_get(
        &self,
        actor: &AuthContext,
        input: ExecutionGet,
    ) -> ControlResult<ExecutionDetails> {
        self.domain.execution_get(actor, input).await
    }
    pub async fn work_item_get(
        &self,
        actor: &AuthContext,
        input: WorkItemGet,
    ) -> ControlResult<WorkItemDetails> {
        self.domain.work_item_get(actor, input).await
    }
    pub async fn work_item_list(
        &self,
        actor: &AuthContext,
        input: WorkItemList,
    ) -> ControlResult<ListPage<WorkItem>> {
        self.domain.work_item_list(actor, input).await
    }
    pub async fn requirement_history(
        &self,
        actor: &AuthContext,
        input: RequirementHistory,
    ) -> ControlResult<HistoryPage> {
        self.domain.requirement_history(actor, input).await
    }
    pub async fn requirement_list(
        &self,
        actor: &AuthContext,
        input: RequirementList,
    ) -> ControlResult<ListPage<Requirement>> {
        self.domain.requirement_list(actor, input).await
    }
    pub async fn executor_list(
        &self,
        actor: &AuthContext,
        input: ExecutorList,
    ) -> ControlResult<ListPage<PrincipalProfile>> {
        self.domain.executor_list(actor, input).await
    }
    pub async fn requirement_get(
        &self,
        actor: &AuthContext,
        input: RequirementGet,
    ) -> ControlResult<RequirementResult> {
        self.domain.requirement_get(actor, input).await
    }
}
