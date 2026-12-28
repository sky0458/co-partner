use super::*;

/// Workspace access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait WorkspaceRepository: Send {
    async fn workspace_phase(
        &mut self,
        p: &str,
        e: &str,
        phase: &str,
        path: Option<&str>,
    ) -> ControlResult<()>;
    async fn workspace_cleanup_defer(
        &mut self,
        p: &str,
        id: &str,
        observed: i64,
        now: i64,
    ) -> ControlResult<()>;
    async fn workspace_retirements(&mut self, now: i64) -> ControlResult<Vec<(String, String)>>;
    async fn workspace_retirement(
        &mut self,
        project: &str,
        id: &str,
        now: i64,
    ) -> ControlResult<Option<(String, String, i64)>>;
}

#[async_trait]
impl WorkspaceRepository for SqliteTransaction {
    async fn workspace_phase(
        &mut self,
        p: &str,
        e: &str,
        phase: &str,
        path: Option<&str>,
    ) -> ControlResult<()> {
        let row=sqlx::query("UPDATE executions SET workspace_phase=?,workspace_path=coalesce(?,workspace_path) WHERE project_id=? AND id=? AND (workspace_phase IS NULL OR workspace_phase IN ('PENDING','ACTIVE') OR workspace_phase=?)").bind(phase).bind(path).bind(p).bind(e).bind(phase).execute(&mut *self.tx).await.map_err(storage)?;
        if row.rows_affected() != 1 {
            return Err(storage(sqlx::Error::RowNotFound));
        }
        Ok(())
    }
    async fn workspace_cleanup_defer(
        &mut self,
        p: &str,
        id: &str,
        observed: i64,
        now: i64,
    ) -> ControlResult<()> {
        // Multiple processes can observe the same row; count each retry once.
        let delay = 1000i64 << observed.clamp(0, 5);
        sqlx::query("UPDATE executions SET workspace_cleanup_attempts=workspace_cleanup_attempts+1, workspace_cleanup_after_ms=?,workspace_phase=CASE WHEN workspace_cleanup_attempts>=5 THEN 'RETAINED' ELSE workspace_phase END WHERE project_id=? AND id=? AND workspace_cleanup_attempts=? AND workspace_phase IN ('PENDING','ACTIVE') AND state NOT IN ('LEASED','RUNNING')")
         .bind(now.saturating_add(delay)).bind(p).bind(id).bind(observed).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn workspace_retirements(&mut self, now: i64) -> ControlResult<Vec<(String, String)>> {
        let sql = format!("SELECT e.project_id,e.id{WORKSPACE_JOINS}{WORKSPACE_RETIREMENT} ORDER BY e.workspace_cleanup_after_ms,e.id LIMIT 32");
        sqlx::query_as(&sql)
            .bind(now)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn workspace_retirement(
        &mut self,
        project: &str,
        id: &str,
        now: i64,
    ) -> ControlResult<Option<(String, String, i64)>> {
        let sql = format!("SELECT json_extract(r.repository_base_json,'$.repository_url'),e.work_ref,e.workspace_cleanup_attempts{WORKSPACE_JOINS}{WORKSPACE_RETIREMENT} AND e.project_id=? AND e.id=?");
        sqlx::query_as(&sql)
            .bind(now)
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)
    }
}
