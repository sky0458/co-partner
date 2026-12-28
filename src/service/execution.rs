use super::*;
#[derive(Clone)]
pub struct ExecutionService {
    pub(super) domain: ExecutionDomain,
}
impl ExecutionService {
    pub async fn execution_heartbeat(
        &self,
        actor: &AuthContext,
        input: ExecutionHeartbeat,
    ) -> ControlResult<ApiSuccess<Execution>> {
        self.domain.execution_heartbeat(actor, input).await
    }
    pub async fn execution_report(
        &self,
        actor: &AuthContext,
        input: ExecutionReport,
    ) -> ControlResult<ApiSuccess<ExecutionReportResult>> {
        self.domain.execution_report(actor, input).await
    }
    pub async fn execution_list(
        &self,
        actor: &AuthContext,
        input: ExecutionList,
    ) -> ControlResult<ListPage<Execution>> {
        self.domain.execution_list(actor, input).await
    }
    pub async fn execution_reconcile(
        &self,
        actor: &AuthContext,
        input: ExecutionReconcile,
    ) -> ControlResult<ApiSuccess<ReconcileResult>> {
        self.domain.execution_reconcile(actor, input).await
    }
    pub async fn execution_get(
        &self,
        actor: &AuthContext,
        input: ExecutionGet,
    ) -> ControlResult<ExecutionDetails> {
        self.domain.execution_get(actor, input).await
    }
}
