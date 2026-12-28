use super::*;
impl ExecutionDomain {
    pub async fn execution_get(
        &self,
        actor: &AuthContext,
        input: ExecutionGet,
    ) -> ControlResult<ExecutionDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let ex = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        let summary = tx
            .execution_evidence_summary(&ex.project_id, &ex.id)
            .await?
            .into_iter()
            .map(|(k, v)| Ok((k, u64::try_from(v).map_err(|_| internal())?)))
            .collect::<ControlResult<_>>()?;
        let details = ExecutionDetails {
            execution: execution_dto(&ex)?,
            reconciliation_state: ex.reconciliation_state,
            evidence_summary: summary,
        };
        tx.commit().await?;
        Ok(details)
    }
}
