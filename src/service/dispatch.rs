use super::*;
#[derive(Clone)]
pub struct DispatchService {
    pub(super) domain: DispatchDomain,
}
impl DispatchService {
    pub async fn reap_expired(&self) -> ControlResult<(usize, usize)> {
        self.domain.reap_expired().await
    }
    pub async fn work_item_claim(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        self.domain.work_item_claim(actor, input).await
    }
}
