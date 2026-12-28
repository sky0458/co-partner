use super::*;
#[derive(Clone)]
pub struct ProjectService {
    pub(super) domain: ProjectDomain,
}
impl ProjectService {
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
    pub async fn project_list(
        &self,
        actor: &AuthContext,
        input: ProjectList,
    ) -> ControlResult<ListPage<Project>> {
        self.domain.project_list(actor, input).await
    }
    pub async fn executor_list(
        &self,
        actor: &AuthContext,
        input: ExecutorList,
    ) -> ControlResult<ListPage<PrincipalProfile>> {
        self.domain.executor_list(actor, input).await
    }
    pub async fn web_project_rename(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::ProjectRename,
    ) -> ControlResult<ApiSuccess<Project>> {
        self.domain.web_project_rename(actor, input).await
    }
}
