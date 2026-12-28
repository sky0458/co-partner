use super::*;

/// Project access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait ProjectRepository: Send {
    async fn projects_page(
        &mut self,
        actor: &str,
        enabled: Option<bool>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ProjectRow>>;
    async fn project(&mut self, id: &str) -> ControlResult<Option<ProjectRow>>;
    async fn policy(&mut self, project: &str, version: i64) -> ControlResult<Option<PolicyRow>>;
    async fn replace_project_state(
        &mut self,
        row: &ProjectRow,
        expected_revision: i64,
    ) -> ControlResult<bool>;
    async fn insert_project(&mut self, row: &ProjectRow) -> ControlResult<()>;
    async fn insert_policy(&mut self, row: &PolicyRow) -> ControlResult<()>;
    async fn insert_owner(
        &mut self,
        project: &str,
        principal: &str,
        time_ms: i64,
    ) -> ControlResult<()>;
    async fn summary(&mut self, project: &str) -> ControlResult<SummaryFacts>;
    async fn web_project_rename(
        &mut self,
        p: &str,
        name: &str,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
}

#[async_trait]
impl ProjectRepository for SqliteTransaction {
    async fn projects_page(
        &mut self,
        actor: &str,
        enabled: Option<bool>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ProjectRow>> {
        sqlx::query("SELECT p.* FROM projects p WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=p.id AND m.principal_id=? AND m.revoked_at_ms IS NULL) AND (? IS NULL OR p.enabled=?) AND (p.created_at_ms,p.id)>(?,?) ORDER BY p.created_at_ms,p.id LIMIT ?").bind(actor).bind(enabled).bind(enabled).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(project_row).collect()
    }
    async fn project(&mut self, id: &str) -> ControlResult<Option<ProjectRow>> {
        sqlx::query("SELECT * FROM projects WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(project_row)
            .transpose()
    }
    async fn policy(&mut self, project: &str, version: i64) -> ControlResult<Option<PolicyRow>> {
        sqlx::query("SELECT * FROM project_policies WHERE project_id=? AND version=?")
            .bind(project)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(policy_row)
            .transpose()
    }
    async fn replace_project_state(
        &mut self,
        r: &ProjectRow,
        expected_revision: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE projects SET enabled=?,policy_version=?,revision=?,updated_at_ms=? WHERE id=? AND revision=?")
            .bind(r.enabled).bind(r.policy_version).bind(r.revision).bind(r.updated_at_ms).bind(&r.id).bind(expected_revision)
            .execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_project(&mut self, r: &ProjectRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO projects(id,slug,name,repository_url,target_ref,enabled,policy_version,revision,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.slug).bind(&r.name).bind(&r.repository_url).bind(&r.target_ref).bind(r.enabled)
            .bind(r.policy_version).bind(r.revision).bind(r.created_at_ms).bind(r.updated_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_policy(&mut self, r: &PolicyRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO project_policies(project_id,version,policy_json,digest,created_by,created_at_ms) VALUES (?,?,?,?,?,?)")
            .bind(&r.project_id).bind(r.version).bind(&r.policy_json).bind(&r.digest).bind(&r.created_by).bind(r.created_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_owner(
        &mut self,
        project: &str,
        principal: &str,
        time_ms: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO project_members(project_id,principal_id,role,created_at_ms) VALUES (?,?,'OWNER',?)")
            .bind(project).bind(principal).bind(time_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn summary(&mut self, project: &str) -> ControlResult<SummaryFacts> {
        let requirements = sqlx::query_as::<_,(String,bool,i64)>(
            "SELECT COALESCE(c.disposition,r.state,'NONE'), EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=r.project_id AND w.run_id=r.id),COUNT(*) FROM requirements q LEFT JOIN requirement_runs r ON r.id=(SELECT latest.id FROM requirement_runs latest WHERE latest.project_id=q.project_id AND latest.requirement_id=q.id AND latest.requirement_version=q.head_version ORDER BY latest.run_no DESC LIMIT 1) LEFT JOIN requirement_external_closures c ON (c.project_id,c.requirement_id,c.requirement_version)=(q.project_id,q.id,q.head_version) WHERE q.project_id=? GROUP BY 1,2")
            .bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?;
        let work_items = sqlx::query_as(
            "SELECT phase,state,COUNT(*) FROM work_items WHERE project_id=? GROUP BY phase,state",
        )
        .bind(project)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(storage)?;
        let live_executions = sqlx::query_scalar(
            "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('LEASED','RUNNING')",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)?;
        let open_decisions = sqlx::query_scalar(
            "SELECT COUNT(*) FROM decisions WHERE project_id=? AND state='OPEN'",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)?;
        let open_deliveries=sqlx::query_scalar("SELECT COUNT(*) FROM deliveries WHERE project_id=? AND state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN')")
            .bind(project).fetch_one(&mut *self.tx).await.map_err(storage)?;
        Ok(SummaryFacts {
            requirements,
            work_items,
            live_executions,
            open_decisions,
            open_deliveries,
        })
    }
    async fn web_project_rename(
        &mut self,
        p: &str,
        name: &str,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE projects SET name=?,revision=revision+1,updated_at_ms=? WHERE id=? AND revision=?").bind(name).bind(now).bind(p).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
}
