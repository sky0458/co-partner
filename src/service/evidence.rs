use super::*;
#[derive(Clone)]
pub struct EvidenceService {
    pub(super) domain: EvidenceDomain,
}
impl EvidenceService {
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
    pub async fn evidence_list(
        &self,
        actor: &AuthContext,
        input: EvidenceList,
    ) -> ControlResult<ListPage<Evidence>> {
        self.domain.evidence_list(actor, input).await
    }
}
