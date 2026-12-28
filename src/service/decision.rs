use super::*;
#[derive(Clone)]
pub struct DecisionService {
    pub(super) domain: DecisionDomain,
}
impl DecisionService {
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
}
