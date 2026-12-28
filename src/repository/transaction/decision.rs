use super::*;

/// Decision access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait DecisionRepository: Send {
    async fn insert_decision(&mut self, d: &DecisionRow) -> ControlResult<()>;
    async fn decision(&mut self, project: &str, id: &str) -> ControlResult<Option<DecisionRow>>;
    async fn resolve_decision(&mut self, d: &DecisionRow, expected: i64) -> ControlResult<bool>;
    async fn resolved_decisions(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<DecisionRow>>;
    async fn decisions_page(
        &mut self,
        f: &crate::contracts::v1::DecisionList,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DecisionRow>>;
}

#[async_trait]
impl DecisionRepository for SqliteTransaction {
    async fn insert_decision(&mut self, d: &DecisionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO decisions(id,project_id,run_id,work_item_id,execution_id,question,options_json,allow_free_text,state,response_json,requested_by,resolved_by,revision,created_at_ms,resolved_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)").bind(&d.id).bind(&d.project_id).bind(&d.run_id).bind(&d.work_item_id).bind(&d.execution_id).bind(&d.question).bind(&d.options_json).bind(d.allow_free_text).bind(&d.state).bind(&d.response_json).bind(&d.requested_by).bind(&d.resolved_by).bind(d.revision).bind(d.created_at_ms).bind(d.resolved_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn decision(&mut self, project: &str, id: &str) -> ControlResult<Option<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(decision_record)
            .transpose()
    }
    async fn resolve_decision(&mut self, d: &DecisionRow, expected: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE decisions SET state='RESOLVED',response_json=?,resolved_by=?,revision=?,resolved_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='OPEN'").bind(&d.response_json).bind(&d.resolved_by).bind(d.revision).bind(d.resolved_at_ms).bind(&d.project_id).bind(&d.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn resolved_decisions(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND work_item_id=? AND state='RESOLVED' ORDER BY created_at_ms,id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(decision_record).collect()
    }
    async fn decisions_page(
        &mut self,
        f: &crate::contracts::v1::DecisionList,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND (? IS NULL OR run_id=?) AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR state=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.run_id).bind(&f.run_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(state).bind(state).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(decision_record).collect()
    }
}
