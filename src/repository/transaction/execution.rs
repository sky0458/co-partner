use super::*;

/// Execution access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait ExecutionRepository: Send {
    async fn expired_executions(
        &mut self,
        now: i64,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>>;
    async fn mark_execution_reconciled(
        &mut self,
        project: &str,
        id: &str,
        outcome: &str,
        actor: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn executions_page(
        &mut self,
        filter: &crate::contracts::v1::ExecutionList,
        state: Option<&str>,
        phase: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>>;
    async fn live_executions(
        &mut self,
        principal: Option<&str>,
        project: Option<&str>,
    ) -> ControlResult<Vec<LiveExecutionRow>>;
    async fn mark_execution_revoked(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn mark_item_reconciliation_blocked(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn insert_candidate(&mut self, row: &CandidateRow) -> ControlResult<()>;
    /// Last successful final TEST of the exact candidate.
    async fn final_test_execution(&mut self, item: &WorkRow)
        -> ControlResult<Option<ExecutionRow>>;
    async fn end_execution(&mut self, row: &ExecutionRow) -> ControlResult<bool>;
    async fn update_reported_work(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool>;
    async fn release_execution_resources(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
        reason: &str,
    ) -> ControlResult<()>;
    async fn pending_external_operations(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<i64>;
    async fn renew_execution(
        &mut self,
        row: &ExecutionRow,
        previous_seq: i64,
    ) -> ControlResult<bool>;
    async fn mark_execution_expired(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn active_resources(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<Vec<String>>;
    async fn insert_execution(&mut self, row: &ExecutionRow) -> ControlResult<()>;
    async fn execution_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<ExecutionRow>>;
    async fn claim_work(&mut self, row: &WorkRow, expected: i64, now: i64) -> ControlResult<bool>;
    async fn reserve_resource(
        &mut self,
        id: &str,
        project: &str,
        execution: &str,
        key: &str,
        now: i64,
    ) -> ControlResult<()>;
}

#[async_trait]
impl ExecutionRepository for SqliteTransaction {
    async fn expired_executions(
        &mut self,
        now: i64,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE state IN ('LEASED','RUNNING') AND lease_expires_at_ms<=? AND (lease_expires_at_ms,id)>(?,?) ORDER BY lease_expires_at_ms,id LIMIT ?").bind(now).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(execution_record).collect()
    }
    async fn mark_execution_reconciled(
        &mut self,
        project: &str,
        id: &str,
        outcome: &str,
        actor: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET reconciliation_state='RESOLVED',reconciliation_outcome=?,reconciled_by=?,reconciled_at_ms=? WHERE project_id=? AND id=? AND reconciliation_state='PENDING' AND state NOT IN ('LEASED','RUNNING') AND ended_at_ms IS NOT NULL").bind(outcome).bind(actor).bind(now).bind(project).bind(id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn executions_page(
        &mut self,
        f: &crate::contracts::v1::ExecutionList,
        state: Option<&str>,
        phase: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>> {
        sqlx::query("SELECT e.* FROM executions e JOIN work_items w ON w.project_id=e.project_id AND w.id=e.work_item_id WHERE e.project_id=? AND (? IS NULL OR e.work_item_id=?) AND (? IS NULL OR w.run_id=?) AND (? IS NULL OR e.state=?) AND (? IS NULL OR e.phase=?) AND (e.leased_at_ms,e.id)>(?,?) ORDER BY e.leased_at_ms,e.id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.run_id).bind(&f.run_id).bind(state).bind(state).bind(phase).bind(phase).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(execution_record).collect()
    }
    async fn live_executions(
        &mut self,
        principal: Option<&str>,
        project: Option<&str>,
    ) -> ControlResult<Vec<LiveExecutionRow>> {
        sqlx::query("SELECT id,project_id,work_item_id,phase FROM executions WHERE (? IS NULL OR principal_id=?) AND (? IS NULL OR project_id=?) AND state IN ('LEASED','RUNNING')").bind(principal).bind(principal).bind(project).bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,LiveExecutionRow,id,project_id,work_item_id,phase)).collect()
    }
    async fn mark_execution_revoked(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state='REVOKED',ended_at_ms=?,reconciliation_state='PENDING',outcome_code='AUTHORIZATION_REVOKED' WHERE project_id=? AND id=? AND state IN ('LEASED','RUNNING')").bind(now).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn mark_item_reconciliation_blocked(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state='BLOCKED',block_reason='RECONCILIATION_REQUIRED',paused_from=NULL,fence_seq=fence_seq+1,revision=revision+1,updated_at_ms=? WHERE project_id=? AND id=? AND state='RUNNING'").bind(now).bind(project).bind(item).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_candidate(&mut self, r: &CandidateRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO candidates(project_id,work_item_id,epoch,sha,development_execution_id,created_by,created_at_ms) VALUES (?,?,?,?,?,?,?)").bind(&r.project_id).bind(&r.work_item_id).bind(r.epoch).bind(&r.sha).bind(&r.development_execution_id).bind(&r.created_by).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn final_test_execution(
        &mut self,
        item: &WorkRow,
    ) -> ControlResult<Option<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=? AND phase='VALIDATE' AND state='SUCCEEDED' AND outcome_code='VALIDATION_GATE_PASSED' ORDER BY fence DESC LIMIT 1")
          .bind(&item.project_id).bind(&item.id).bind(item.candidate_epoch).bind(&item.candidate_sha)
          .fetch_optional(&mut *self.tx).await.map_err(storage)?.map(execution_record).transpose()
    }
    async fn end_execution(&mut self, r: &ExecutionRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state=?,candidate_epoch=?,candidate_sha=?,external_ref=?,outcome_code=?,summary=?,ended_at_ms=?,reconciliation_state=? WHERE project_id=? AND id=? AND fence=? AND state IN ('LEASED','RUNNING')").bind(&r.state).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.external_ref).bind(&r.outcome_code).bind(&r.summary).bind(r.ended_at_ms).bind(&r.reconciliation_state).bind(&r.project_id).bind(&r.id).bind(r.fence).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn update_reported_work(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase=?,state=?,block_reason=?,candidate_epoch=?,candidate_sha=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='RUNNING'").bind(&r.phase).bind(&r.state).bind(&r.block_reason).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(ended).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn release_execution_resources(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
        reason: &str,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE resource_reservations SET released_at_ms=?,release_reason=? WHERE project_id=? AND execution_id=? AND released_at_ms IS NULL").bind(now).bind(reason).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn pending_external_operations(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM external_operations WHERE project_id=? AND execution_id=? AND state IN ('INTENDED','SENT','UNKNOWN')").bind(project).bind(execution).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn renew_execution(
        &mut self,
        r: &ExecutionRow,
        previous_seq: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state=?,heartbeat_seq=?,last_heartbeat_at_ms=?,lease_expires_at_ms=? WHERE project_id=? AND id=? AND fence=? AND heartbeat_seq=? AND state IN ('LEASED','RUNNING')").bind(&r.state).bind(r.heartbeat_seq).bind(r.last_heartbeat_at_ms).bind(r.lease_expires_at_ms).bind(&r.project_id).bind(&r.id).bind(r.fence).bind(previous_seq).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn mark_execution_expired(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state='EXPIRED',ended_at_ms=?,reconciliation_state='PENDING',outcome_code='LEASE_EXPIRED' WHERE project_id=? AND id=? AND state IN ('LEASED','RUNNING')").bind(now).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn active_resources(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT resource_key FROM resource_reservations WHERE project_id=? AND execution_id=? AND released_at_ms IS NULL ORDER BY resource_key").bind(project).bind(execution).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn insert_execution(&mut self, r: &ExecutionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO executions(id,project_id,work_item_id,phase,attempt_no,fence,principal_id,engine,model_label,state,lease_duration_ms,leased_at_ms,lease_expires_at_ms,hard_deadline_ms,heartbeat_seq,last_heartbeat_at_ms,candidate_epoch,candidate_sha,work_ref,external_ref,outcome_code,summary,ended_at_ms,reconciliation_state) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.phase).bind(r.attempt_no).bind(r.fence).bind(&r.principal_id).bind(&r.engine).bind(&r.model_label).bind(&r.state).bind(r.lease_duration_ms).bind(r.leased_at_ms).bind(r.lease_expires_at_ms).bind(r.hard_deadline_ms).bind(r.heartbeat_seq).bind(r.last_heartbeat_at_ms).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.work_ref).bind(&r.external_ref).bind(&r.outcome_code).bind(&r.summary).bind(r.ended_at_ms).bind(&r.reconciliation_state).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn execution_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(execution_record)
            .transpose()
    }
    async fn claim_work(&mut self, r: &WorkRow, expected: i64, now: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state=?,fence_seq=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state IN ('QUEUED','RETRY_WAIT')").bind(&r.state).bind(r.fence_seq).bind(r.revision).bind(now).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn reserve_resource(
        &mut self,
        id: &str,
        project: &str,
        execution: &str,
        key: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO resource_reservations(id,project_id,execution_id,resource_key,reserved_at_ms) VALUES (?,?,?,?,?)").bind(id).bind(project).bind(execution).bind(key).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
}
