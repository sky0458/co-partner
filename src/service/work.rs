use super::*;
#[derive(Clone)]
pub struct WorkService {
    pub(super) domain: WorkDomain,
}
impl WorkService {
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
}
