use super::*;
use std::collections::BTreeMap;
const REQUIREMENT_UPDATED: &str = "MAX(r.updated_at_ms,COALESCE((SELECT MAX(MAX(x.updated_at_ms,COALESCE((SELECT MAX(w.updated_at_ms) FROM work_items w WHERE w.project_id=x.project_id AND w.run_id=x.id),0))) FROM requirement_runs x WHERE x.project_id=r.project_id AND x.requirement_id=r.id AND x.requirement_version=r.head_version),0))";
const REQUIREMENT_COLUMNS: &str =
    "r.id,r.project_id,r.external_ref,r.head_version,r.revision,r.created_by,r.created_at_ms";

/// Requirement access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait RequirementRepository: Send {
    async fn requirements_page(
        &mut self,
        f: &crate::contracts::v1::RequirementList,
        updated_since: Option<i64>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RequirementRow>>;
    async fn versions_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<VersionRow>>;
    async fn runs_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RunRow>>;
    async fn external_closure(
        &mut self,
        project: &str,
        requirement: &str,
        version: i64,
    ) -> ControlResult<Option<ExternalClosureRow>>;
    async fn insert_external_closure(&mut self, row: &ExternalClosureRow) -> ControlResult<()>;
    async fn external_closure_dispositions(
        &mut self,
        project: &str,
        items: &[RequirementRow],
    ) -> ControlResult<BTreeMap<String, String>>;
    async fn requirement(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<RequirementRow>>;
    async fn version(
        &mut self,
        project: &str,
        id: &str,
        version: i64,
    ) -> ControlResult<Option<VersionRow>>;
    async fn insert_requirement(&mut self, row: &RequirementRow) -> ControlResult<()>;
    async fn insert_version(&mut self, row: &VersionRow) -> ControlResult<()>;
    async fn replace_requirement_head(
        &mut self,
        row: &RequirementRow,
        expected_revision: i64,
    ) -> ControlResult<bool>;
    async fn requirement_archived(&mut self, p: &str, id: &str) -> ControlResult<bool>;
    async fn web_requirement_archive(
        &mut self,
        p: &str,
        id: &str,
        actor: &str,
        archived: bool,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
}

#[async_trait]
impl RequirementRepository for SqliteTransaction {
    async fn requirements_page(
        &mut self,
        f: &crate::contracts::v1::RequirementList,
        updated_since: Option<i64>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RequirementRow>> {
        let status = f.status.map(|v| match v {
            crate::contracts::v1::RequirementStatus::Draft => "DRAFT",
            crate::contracts::v1::RequirementStatus::Ready => "READY",
            crate::contracts::v1::RequirementStatus::Active => "ACTIVE",
            crate::contracts::v1::RequirementStatus::Paused => "PAUSED",
            crate::contracts::v1::RequirementStatus::Cancelling => "CANCELLING",
            crate::contracts::v1::RequirementStatus::Cancelled => "CANCELLED",
            crate::contracts::v1::RequirementStatus::Done => "DONE",
            crate::contracts::v1::RequirementStatus::ExternalCompleted => "EXTERNAL_COMPLETED",
            crate::contracts::v1::RequirementStatus::Superseded => "SUPERSEDED",
        });
        sqlx::query(&format!("SELECT {REQUIREMENT_COLUMNS},{REQUIREMENT_UPDATED} AS updated_at_ms FROM requirements r JOIN requirement_versions v ON v.project_id=r.project_id AND v.requirement_id=r.id AND v.version=r.head_version LEFT JOIN requirement_runs rr ON rr.project_id=r.project_id AND rr.id=(SELECT x.id FROM requirement_runs x WHERE x.project_id=r.project_id AND x.requirement_id=r.id AND x.requirement_version=r.head_version ORDER BY x.run_no DESC LIMIT 1) LEFT JOIN requirement_external_closures c ON (c.project_id,c.requirement_id,c.requirement_version)=(r.project_id,r.id,r.head_version) WHERE r.project_id=? AND r.archived_at_ms IS NULL AND (? IS NULL OR r.external_ref=?) AND (? IS NULL OR v.priority=?) AND (? IS NULL OR {REQUIREMENT_UPDATED}>=?) AND (? IS NULL OR CASE WHEN c.id IS NOT NULL THEN c.disposition WHEN rr.id IS NULL THEN 'DRAFT' WHEN rr.state='ACTIVE' AND NOT EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=rr.project_id AND w.run_id=rr.id) THEN 'READY' ELSE rr.state END=?) AND (r.created_at_ms,r.id)>(?,?) ORDER BY r.created_at_ms,r.id LIMIT ?")).bind(&f.project_id).bind(&f.external_ref).bind(&f.external_ref).bind(f.priority.map(i64::from)).bind(f.priority.map(i64::from)).bind(updated_since).bind(updated_since).bind(status).bind(status).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(requirement_row).collect()
    }
    async fn versions_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<VersionRow>> {
        sqlx::query("SELECT * FROM requirement_versions WHERE project_id=? AND requirement_id=? AND version>? ORDER BY version LIMIT ?").bind(project).bind(requirement).bind(after.time).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(version_row).collect()
    }
    async fn runs_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RunRow>> {
        sqlx::query(&format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND r.run_no>? ORDER BY r.run_no LIMIT ?")).bind(project).bind(requirement).bind(after.time).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(run_row).collect()
    }
    async fn external_closure(
        &mut self,
        project: &str,
        requirement: &str,
        version: i64,
    ) -> ControlResult<Option<ExternalClosureRow>> {
        sqlx::query("SELECT * FROM requirement_external_closures WHERE project_id=? AND requirement_id=? AND requirement_version=?")
            .bind(project).bind(requirement).bind(version).fetch_optional(&mut *self.tx).await.map_err(storage)?
            .map(|row| record!(row, ExternalClosureRow, id, project_id, requirement_id, requirement_version, disposition, reason, evidence_refs_json, occurred_at_ms, recorded_at_ms, recorded_by, cancelled_run_id)).transpose()
    }
    async fn insert_external_closure(&mut self, row: &ExternalClosureRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirement_external_closures(id,project_id,requirement_id,requirement_version,disposition,reason,evidence_refs_json,occurred_at_ms,recorded_at_ms,recorded_by,cancelled_run_id) VALUES (?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&row.id).bind(&row.project_id).bind(&row.requirement_id).bind(row.requirement_version)
            .bind(&row.disposition).bind(&row.reason).bind(&row.evidence_refs_json).bind(row.occurred_at_ms)
            .bind(row.recorded_at_ms).bind(&row.recorded_by).bind(&row.cancelled_run_id)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn external_closure_dispositions(
        &mut self,
        project: &str,
        items: &[RequirementRow],
    ) -> ControlResult<BTreeMap<String, String>> {
        if items.is_empty() {
            return Ok(BTreeMap::new());
        }
        let page = serde_json::to_string(
            &items
                .iter()
                .filter(|r| r.project_id == project)
                .map(|r| (&r.id, r.head_version))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| internal_storage_encoding())?;
        let rows: Vec<(String,String)> = sqlx::query_as("SELECT c.requirement_id,c.disposition FROM json_each(?) j JOIN requirement_external_closures c ON c.project_id=? AND c.requirement_id=json_extract(j.value,'$[0]') AND c.requirement_version=json_extract(j.value,'$[1]')")
            .bind(page).bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?;
        Ok(rows.into_iter().collect())
    }
    async fn requirement(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<RequirementRow>> {
        sqlx::query(&format!("SELECT {REQUIREMENT_COLUMNS},{REQUIREMENT_UPDATED} AS updated_at_ms FROM requirements r WHERE r.project_id=? AND r.id=?"))
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(requirement_row)
            .transpose()
    }
    async fn version(
        &mut self,
        project: &str,
        id: &str,
        version: i64,
    ) -> ControlResult<Option<VersionRow>> {
        sqlx::query("SELECT * FROM requirement_versions WHERE project_id=? AND requirement_id=? AND version=?")
            .bind(project).bind(id).bind(version)
            .fetch_optional(&mut *self.tx).await.map_err(storage)?.map(version_row).transpose()
    }
    async fn insert_requirement(&mut self, r: &RequirementRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.project_id).bind(&r.external_ref).bind(r.head_version).bind(r.revision)
            .bind(&r.created_by).bind(r.created_at_ms).bind(r.updated_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_version(&mut self, r: &VersionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms,repository_base_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.project_id).bind(&r.requirement_id).bind(r.version).bind(&r.title).bind(&r.body_markdown)
            .bind(&r.acceptance_json).bind(&r.references_json).bind(r.priority).bind(&r.content_sha256)
            .bind(&r.created_by).bind(r.created_at_ms).bind(&r.repository_base_json).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn replace_requirement_head(
        &mut self,
        r: &RequirementRow,
        expected_revision: i64,
    ) -> ControlResult<bool> {
        let count=sqlx::query("UPDATE requirements SET head_version=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=?")
            .bind(r.head_version).bind(r.revision).bind(r.updated_at_ms).bind(&r.project_id).bind(&r.id).bind(expected_revision)
            .execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        Ok(count == 1)
    }
    async fn requirement_archived(&mut self, p: &str, id: &str) -> ControlResult<bool> {
        sqlx::query_scalar(
            "SELECT archived_at_ms IS NOT NULL FROM requirements WHERE project_id=? AND id=?",
        )
        .bind(p)
        .bind(id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn web_requirement_archive(
        &mut self,
        p: &str,
        id: &str,
        actor: &str,
        archived: bool,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE requirements SET archived_at_ms=?,archived_by=?,revision=revision+1,updated_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(archived.then_some(now)).bind(archived.then_some(actor)).bind(now).bind(p).bind(id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
}
