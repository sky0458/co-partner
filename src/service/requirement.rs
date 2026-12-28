use super::*;
#[derive(Clone)]
pub struct RequirementService {
    pub(super) domain: RequirementDomain,
}
impl RequirementService {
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
    pub async fn requirement_close_external(
        &self,
        actor: &AuthContext,
        input: RequirementCloseExternal,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        self.domain.requirement_close_external(actor, input).await
    }
    pub async fn requirement_activate(
        &self,
        actor: &AuthContext,
        input: RequirementActivate,
    ) -> ControlResult<ApiSuccess<ActivationResult>> {
        self.domain.requirement_activate(actor, input).await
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
    pub async fn requirement_get(
        &self,
        actor: &AuthContext,
        input: RequirementGet,
    ) -> ControlResult<RequirementResult> {
        self.domain.requirement_get(actor, input).await
    }
    pub async fn web_requirement_archive(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::ArchiveRequirement,
    ) -> ControlResult<ApiSuccess<serde_json::Value>> {
        self.domain.web_requirement_archive(actor, input).await
    }
}
