use super::*;
#[derive(Clone)]
pub struct IdentityService {
    pub(super) domain: IdentityDomain,
}
impl IdentityService {
    pub async fn web_login(
        &self,
        login: &str,
        password: String,
        prior: Option<&str>,
    ) -> IdentityResult<crate::contracts::web_session::WebLoginResult> {
        self.domain.web_login(login, password, prior).await
    }
    pub async fn web_validate(
        &self,
        raw: &str,
    ) -> IdentityResult<crate::contracts::web_session::WebSessionInfo> {
        self.domain.web_validate(raw).await
    }
    pub async fn web_revoke(&self, raw: &str, sid: &str) -> IdentityResult<bool> {
        self.domain.web_revoke(raw, sid).await
    }
    pub async fn web_rotate(&self, raw: &str, password: String) -> IdentityResult<()> {
        self.domain.web_rotate(raw, password).await
    }
    pub fn identity_enabled(&self) -> bool {
        self.domain.identity_enabled()
    }
    pub async fn issue_web_setup(&self) -> IdentityResult<String> {
        self.domain.issue_web_setup().await
    }
    pub async fn web_setup_status(
        &self,
    ) -> IdentityResult<crate::contracts::web_admin::SetupStatus> {
        self.domain.web_setup_status().await
    }
    pub async fn web_enroll(
        &self,
        input: crate::contracts::web_admin::WebEnrollment,
    ) -> IdentityResult<crate::contracts::web_admin::WebEnrollmentReceipt> {
        self.domain.web_enroll(input).await
    }
    pub async fn workbench_identity(&self, token: &str) -> IdentityResult<String> {
        self.domain.workbench_identity(token).await
    }
    pub async fn identity_mutate(
        &self,
        token: &str,
        cmd: crate::contracts::web_admin::IdentityEnvelope,
    ) -> IdentityResult<serde_json::Value> {
        self.domain.identity_mutate(token, cmd).await
    }
    pub async fn identity_initialize(&self) -> IdentityResult<()> {
        self.domain.identity_initialize().await
    }
    pub async fn identity_owner_preview(&self, id: &str) -> IdentityResult<OwnerBinding> {
        self.domain.identity_owner_preview(id).await
    }
    pub async fn identity_enroll(
        &self,
        input: LocalNativeAccount,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        self.domain.identity_enroll(input).await
    }
    pub async fn identity_account_checkpoint(
        &self,
        login: &str,
    ) -> IdentityResult<NativeCredentialCheckpoint> {
        self.domain.identity_account_checkpoint(login).await
    }
    pub async fn identity_account_preview(
        &self,
        login: &str,
        recover: bool,
    ) -> IdentityResult<NativeAccountPreview> {
        self.domain.identity_account_preview(login, recover).await
    }
    pub async fn identity_rotate_local(
        &self,
        input: LocalPasswordChange,
    ) -> IdentityResult<NativeEnrollmentReceipt> {
        self.domain.identity_rotate_local(input).await
    }
    pub async fn identity_change_authenticated(
        &self,
        actor: &AuthContext,
        current: String,
        new: String,
    ) -> IdentityResult<()> {
        self.domain
            .identity_change_authenticated(actor, current, new)
            .await
    }
    pub async fn identity_restore_lock(&self) -> IdentityResult<()> {
        self.domain.identity_restore_lock().await
    }
    pub async fn identity_disable_login(&self, login: &str) -> IdentityResult<()> {
        self.domain.identity_disable_login(login).await
    }
    pub async fn provision_local_human(&self, human: LocalHuman) -> ControlResult<()> {
        self.domain.provision_local_human(human).await
    }
    pub async fn provision_local_executor(&self, executor: LocalExecutor) -> ControlResult<()> {
        self.domain.provision_local_executor(executor).await
    }
    pub async fn key_auth(&self, raw: &str) -> IdentityResult<KeyIdentity> {
        self.domain.key_auth(raw).await
    }
    pub async fn register_access_client(
        &self,
        r: ClientRegistration,
    ) -> IdentityResult<serde_json::Value> {
        self.domain.register_access_client(r).await
    }
    pub async fn first_access_key(&self, r: FirstKeyRequest) -> IdentityResult<serde_json::Value> {
        self.domain.first_access_key(r).await
    }
    pub fn site_profile(&self) -> Option<SiteProfile> {
        self.domain.site_profile()
    }
    #[cfg(feature = "qualification-fixtures")]
    pub async fn check_local_identity(&self, actor: &AuthContext) -> ControlResult<()> {
        self.domain.check_local_identity(actor).await
    }
    pub async fn web_disable_principal(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::DisablePrincipal,
    ) -> ControlResult<ApiSuccess<serde_json::Value>> {
        self.domain.web_disable_principal(actor, input).await
    }
}
