use super::*;
#[derive(Clone)]
pub struct RunService {
    pub(super) domain: RunDomain,
}
impl RunService {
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
}
