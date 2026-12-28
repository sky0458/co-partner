use super::*;
#[derive(Clone)]
pub struct DeliveryService {
    pub(super) domain: DeliveryDomain,
}
impl DeliveryService {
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
    pub async fn delivery_get(
        &self,
        actor: &AuthContext,
        input: DeliveryGet,
    ) -> ControlResult<ListPage<Delivery>> {
        self.domain.delivery_get(actor, input).await
    }
}
