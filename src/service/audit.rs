use super::*;
#[derive(Clone)]
pub struct AuditService {
    pub(super) domain: AuditDomain,
}
impl AuditService {
    pub async fn audit_list(
        &self,
        actor: &AuthContext,
        input: AuditList,
    ) -> ControlResult<ListPage<AuditEvent>> {
        self.domain.audit_list(actor, input).await
    }
}
