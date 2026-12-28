use super::*;

/// Work access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait WorkRepository: Send {
    async fn work_page(
        &mut self,
        f: &crate::contracts::v1::WorkItemList,
        phase: Option<&str>,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<WorkRow>>;
    async fn latest_execution(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Option<ExecutionRow>>;
    async fn execution_evidence_summary(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Vec<(String, i64)>>;
    async fn claim_candidates(
        &mut self,
        project: &str,
        item: Option<&str>,
        phase: Option<&str>,
        now: i64,
        after: Option<&ClaimPosition>,
    ) -> ControlResult<Vec<WorkRow>>;
    async fn work_row(&mut self, project: &str, item: &str) -> ControlResult<Option<WorkRow>>;
    async fn run_by_id(&mut self, project: &str, run: &str) -> ControlResult<Option<RunRow>>;
    async fn dependency_outputs(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, Option<String>, String)>>;
    async fn attempt_facts(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, String, i64)>>;
    async fn live_count(&mut self, project: &str) -> ControlResult<i64>;
    async fn resource_occupied(&mut self, key: &str) -> ControlResult<bool>;
}

#[async_trait]
impl WorkRepository for SqliteTransaction {
    async fn work_page(
        &mut self,
        f: &crate::contracts::v1::WorkItemList,
        phase: Option<&str>,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT w.* FROM work_items w JOIN requirement_runs r ON r.project_id=w.project_id AND r.id=w.run_id WHERE w.project_id=? AND (? IS NULL OR w.run_id=?) AND (? IS NULL OR r.requirement_id=?) AND (? IS NULL OR w.phase=?) AND (? IS NULL OR w.state=?) AND (w.created_at_ms,w.id)>(?,?) ORDER BY w.created_at_ms,w.id LIMIT ?").bind(&f.project_id).bind(&f.run_id).bind(&f.run_id).bind(&f.requirement_id).bind(&f.requirement_id).bind(phase).bind(phase).bind(state).bind(state).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(work_record).collect()
    }
    async fn latest_execution(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Option<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE project_id=? AND work_item_id=? ORDER BY leased_at_ms DESC,fence DESC LIMIT 1").bind(project).bind(item).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(execution_record).transpose()
    }
    async fn execution_evidence_summary(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Vec<(String, i64)>> {
        sqlx::query_as("SELECT verification,COUNT(*) FROM evidence WHERE project_id=? AND execution_id=? GROUP BY verification").bind(project).bind(id).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn claim_candidates(
        &mut self,
        project: &str,
        item: Option<&str>,
        phase: Option<&str>,
        now: i64,
        after: Option<&ClaimPosition>,
    ) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT w.* FROM work_items w JOIN requirement_runs r ON r.project_id=w.project_id AND r.id=w.run_id WHERE w.project_id=? AND (? IS NULL OR w.id=?) AND (? IS NULL OR w.phase=?) AND w.state IN ('QUEUED','RETRY_WAIT') AND w.available_at_ms<=? AND r.state='ACTIVE' AND (? IS NULL OR (-w.priority,w.available_at_ms,w.created_at_ms,w.id) > (?,?,?,?)) AND NOT EXISTS(SELECT 1 FROM work_item_dependencies d JOIN work_items p ON p.project_id=d.project_id AND p.run_id=d.run_id AND p.id=d.depends_on_id WHERE d.project_id=w.project_id AND d.run_id=w.run_id AND d.work_item_id=w.id AND p.state<>'DONE') AND NOT EXISTS(SELECT 1 FROM executions e WHERE e.project_id=w.project_id AND e.work_item_id=w.id AND (e.state IN ('LEASED','RUNNING') OR e.reconciliation_state='PENDING')) ORDER BY w.priority DESC,w.available_at_ms,w.created_at_ms,w.id LIMIT 100")
            .bind(project).bind(item).bind(item).bind(phase).bind(phase).bind(now).bind(after.map(|a|a.id.as_str())).bind(after.map(|a|-a.priority)).bind(after.map(|a|a.available_at_ms)).bind(after.map(|a|a.created_at_ms)).bind(after.map(|a|a.id.as_str())).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(work_record).collect()
    }
    async fn work_row(&mut self, project: &str, item: &str) -> ControlResult<Option<WorkRow>> {
        sqlx::query("SELECT * FROM work_items WHERE project_id=? AND id=?")
            .bind(project)
            .bind(item)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(work_record)
            .transpose()
    }
    async fn run_by_id(&mut self, project: &str, run: &str) -> ControlResult<Option<RunRow>> {
        sqlx::query(&format!("{RUN_SELECT} WHERE r.project_id=? AND r.id=?"))
            .bind(project)
            .bind(run)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn dependency_outputs(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, Option<String>, String)>> {
        sqlx::query_as("SELECT p.id,p.candidate_sha,p.state FROM work_item_dependencies d JOIN work_items p ON p.project_id=d.project_id AND p.run_id=d.run_id AND p.id=d.depends_on_id WHERE d.project_id=? AND d.run_id=? AND d.work_item_id=? ORDER BY p.id").bind(project).bind(run).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn attempt_facts(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, String, i64)>> {
        sqlx::query_as("SELECT phase,state,COUNT(*) FROM executions WHERE project_id=? AND work_item_id=? GROUP BY phase,state").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn live_count(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('LEASED','RUNNING')",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn resource_occupied(&mut self, key: &str) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM resource_reservations WHERE resource_key=? AND released_at_ms IS NULL)").bind(key).fetch_one(&mut *self.tx).await.map_err(storage)
    }
}
