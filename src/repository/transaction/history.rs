use super::*;

/// History access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait HistoryRepository: Send {
    async fn history_preview(&mut self, id: &str) -> ControlResult<Option<HistoryPreviewRow>>;
    async fn history_add_preview(&mut self, r: &HistoryPreviewRow, now: i64) -> ControlResult<()>;
    async fn history_consume_preview(&mut self, id: &str, now: i64) -> ControlResult<bool>;
    async fn history_batch(&mut self, id: &str) -> ControlResult<Option<HistoryBatchRow>>;
    async fn history_add_batch(&mut self, r: &HistoryBatchRow) -> ControlResult<()>;
    async fn history_delegated_creation_receipt(
        &mut self,
        project: &str,
        batch: &str,
        actor: &str,
    ) -> ControlResult<bool>;
    async fn history_project_key(
        &mut self,
        key: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_project_id(&mut self, id: &str)
        -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_project_link(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_add_project(&mut self, r: &HistoricalProjectRow) -> ControlResult<()>;
    async fn history_attach_project(
        &mut self,
        id: &str,
        project: &str,
        batch: &str,
    ) -> ControlResult<bool>;
    async fn history_task_key(
        &mut self,
        project: &str,
        key: &str,
    ) -> ControlResult<Option<HistoricalTaskRow>>;
    async fn history_task_id(&mut self, id: &str) -> ControlResult<Option<HistoricalTaskRow>>;
    async fn history_add_task(&mut self, r: &HistoricalTaskRow) -> ControlResult<()>;
    async fn history_archive_event(&mut self, id: &str)
        -> ControlResult<Option<HistoryArchiveRow>>;
    async fn history_archive_task(
        &mut self,
        r: &HistoryArchiveRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn history_project_slug(&mut self, key: &str) -> ControlResult<Option<ProjectRow>>;
    async fn history_observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
    ) -> ControlResult<ObservationPage>;
}

#[async_trait]
impl HistoryRepository for SqliteTransaction {
    async fn history_preview(&mut self, id: &str) -> ControlResult<Option<HistoryPreviewRow>> {
        sqlx::query("SELECT * FROM historical_import_previews WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryPreviewRow,
                    id,
                    actor_id,
                    batch_id,
                    request_digest,
                    plan_digest,
                    expires_at_ms,
                    consumed_at_ms
                )
            })
            .transpose()
    }
    async fn history_add_preview(&mut self, r: &HistoryPreviewRow, now: i64) -> ControlResult<()> {
        sqlx::query("DELETE FROM historical_import_previews WHERE expires_at_ms<=? OR consumed_at_ms IS NOT NULL").bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM historical_import_previews WHERE actor_id=?")
                .bind(&r.actor_id)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(storage)?;
        if count >= 16 {
            return Err(ControlError {
                code: ErrorCode::ServiceUnavailable,
                message: "Too many unconfirmed historical previews.".into(),
                retryable: true,
                details: Default::default(),
            });
        }
        sqlx::query("INSERT INTO historical_import_previews(id,actor_id,batch_id,request_digest,plan_digest,expires_at_ms) VALUES(?,?,?,?,?,?)").bind(&r.id).bind(&r.actor_id).bind(&r.batch_id).bind(&r.request_digest).bind(&r.plan_digest).bind(r.expires_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_consume_preview(&mut self, id: &str, now: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE historical_import_previews SET consumed_at_ms=? WHERE id=? AND expires_at_ms>? AND consumed_at_ms IS NULL").bind(now).bind(id).bind(now).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn history_batch(&mut self, id: &str) -> ControlResult<Option<HistoryBatchRow>> {
        sqlx::query("SELECT * FROM historical_import_batches WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryBatchRow,
                    id,
                    actor_id,
                    request_digest,
                    result_json,
                    created_at_ms
                )
            })
            .transpose()
    }
    async fn history_add_batch(&mut self, r: &HistoryBatchRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_import_batches(id,actor_id,request_digest,result_json,created_at_ms) VALUES(?,?,?,?,?)").bind(&r.id).bind(&r.actor_id).bind(&r.request_digest).bind(&r.result_json).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_delegated_creation_receipt(
        &mut self,
        project: &str,
        batch: &str,
        actor: &str,
    ) -> ControlResult<bool> {
        // Only an actual audit of this exact original creation, and no historical
        // membership whatsoever, can support the submitter's content-free receipt.
        // Revoked memberships retain rows and therefore never satisfy this test.
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_events e WHERE e.project_id=?1 AND e.aggregate_id=?1 AND e.aggregate_type='PROJECT' AND e.event_type='PROJECT_REGISTERED' AND e.actor_id=?3 AND json_extract(e.payload_json,'$.history_import_batch')=?2) AND NOT EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=?1 AND m.principal_id=?3)").bind(project).bind(batch).bind(actor).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn history_project_key(
        &mut self,
        key: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_projects WHERE external_key=?")
            .bind(key)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_project_row)
            .transpose()
    }
    async fn history_project_id(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_projects WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_project_row)
            .transpose()
    }
    async fn history_project_link(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query(
            "SELECT *,external_key AS key FROM historical_projects WHERE linked_project_id=?",
        )
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(storage)?
        .map(history_project_row)
        .transpose()
    }
    async fn history_add_project(&mut self, r: &HistoricalProjectRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_projects(id,external_key,name,repository_url,owner_principal_id,linked_project_id,linked_batch_id,created_by,batch_id,imported_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.key).bind(&r.name).bind(&r.repository_url).bind(&r.owner_principal_id).bind(&r.linked_project_id).bind(&r.linked_batch_id).bind(&r.created_by).bind(&r.batch_id).bind(r.imported_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_attach_project(
        &mut self,
        id: &str,
        project: &str,
        batch: &str,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE historical_projects SET linked_project_id=?,linked_batch_id=? WHERE id=? AND linked_project_id IS NULL").bind(project).bind(batch).bind(id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn history_task_key(
        &mut self,
        project: &str,
        key: &str,
    ) -> ControlResult<Option<HistoricalTaskRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_tasks WHERE history_project_id=? AND external_key=?").bind(project).bind(key).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(history_task_row).transpose()
    }
    async fn history_task_id(&mut self, id: &str) -> ControlResult<Option<HistoricalTaskRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_tasks WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_task_row)
            .transpose()
    }
    async fn history_add_task(&mut self, r: &HistoricalTaskRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_tasks(id,history_project_id,external_key,external_status,payload_json,batch_id,imported_by,imported_at_ms,revision,archived_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.history_project_id).bind(&r.key).bind(&r.external_status).bind(&r.payload_json).bind(&r.batch_id).bind(&r.imported_by).bind(r.imported_at_ms).bind(r.revision).bind(r.archived_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_archive_event(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoryArchiveRow>> {
        sqlx::query("SELECT * FROM historical_archive_events WHERE operation_id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryArchiveRow,
                    operation_id,
                    task_id,
                    actor_id,
                    request_digest,
                    reason,
                    archived,
                    revision,
                    created_at_ms
                )
            })
            .transpose()
    }
    async fn history_archive_task(
        &mut self,
        r: &HistoryArchiveRow,
        expected: i64,
    ) -> ControlResult<bool> {
        if sqlx::query(
            "UPDATE historical_tasks SET revision=?,archived_at_ms=? WHERE id=? AND revision=?",
        )
        .bind(r.revision)
        .bind(r.archived.then_some(r.created_at_ms))
        .bind(&r.task_id)
        .bind(expected)
        .execute(&mut *self.tx)
        .await
        .map_err(storage)?
        .rows_affected()
            != 1
        {
            return Ok(false);
        }
        sqlx::query("INSERT INTO historical_archive_events(operation_id,task_id,actor_id,request_digest,reason,archived,revision,created_at_ms) VALUES(?,?,?,?,?,?,?,?)").bind(&r.operation_id).bind(&r.task_id).bind(&r.actor_id).bind(&r.request_digest).bind(&r.reason).bind(r.archived).bind(r.revision).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(true)
    }
    async fn history_project_slug(&mut self, key: &str) -> ControlResult<Option<ProjectRow>> {
        sqlx::query("SELECT * FROM projects WHERE slug=?")
            .bind(key)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(project_row)
            .transpose()
    }
    async fn history_observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
    ) -> ControlResult<ObservationPage> {
        use crate::contracts::observer::Topic;
        use serde_json::json;
        let visible="((p.linked_project_id IS NULL AND (p.owner_principal_id=?1 OR (p.created_by=?1 AND ?2))) OR (p.linked_project_id IS NOT NULL AND EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=p.linked_project_id AND m.principal_id=?1 AND m.revoked_at_ms IS NULL)))";
        let rel=match q.topic {
            Topic::HistoryProjects=>format!("SELECT json_object('id',p.id,'label',p.name,'key',p.external_key,'owner',p.owner_principal_id,'repository',p.repository_url,'linkedProjectId',p.linked_project_id,'linkedBatchId',p.linked_batch_id,'importedBy',p.created_by,'importedAt',p.imported_at_ms,'kind','HISTORICAL_IMPORTED','count',(SELECT count(*) FROM historical_tasks t WHERE t.history_project_id=p.id AND t.archived_at_ms IS NULL),'archivedCount',(SELECT count(*) FROM historical_tasks t WHERE t.history_project_id=p.id AND t.archived_at_ms IS NOT NULL)) AS row FROM historical_projects p WHERE {visible} AND (?3 IS NULL OR p.id=?3) AND ?4 IS NULL AND ?5 IS NULL AND (?6 IS NULL OR instr(lower(p.name),lower(?6))>0 OR instr(lower(p.external_key),lower(?6))>0) ORDER BY p.name,p.id"),
            Topic::HistoryTasks=>format!("SELECT json_object('id',t.id,'label',json_extract(t.payload_json,'$.title'),'key',t.external_key,'status',t.external_status,'kind','HISTORICAL_IMPORTED','completedAt',json_extract(t.payload_json,'$.completed_at'),'evidenceAt',json_extract(t.payload_json,'$.evidence_at'),'revision',CAST(t.revision AS TEXT),'archived',t.archived_at_ms IS NOT NULL,'importedAt',t.imported_at_ms,'importedBy',t.imported_by) AS row FROM historical_tasks t JOIN historical_projects p ON p.id=t.history_project_id WHERE {visible} AND p.id=?3 AND ?4 IS NULL AND (?5='ALL' OR (?5='ARCHIVED' AND t.archived_at_ms IS NOT NULL) OR (t.archived_at_ms IS NULL AND (?5 IS NULL OR ?5=t.external_status))) AND (?6 IS NULL OR instr(lower(json_extract(t.payload_json,'$.title')),lower(?6))>0 OR instr(lower(t.external_key),lower(?6))>0) ORDER BY t.imported_at_ms DESC,t.id"),
            Topic::HistoryDetail=>format!("SELECT json_object('id',t.id,'label',json_extract(t.payload_json,'$.title'),'key',t.external_key,'status',t.external_status,'kind','HISTORICAL_IMPORTED','payload',json(t.payload_json),'revision',CAST(t.revision AS TEXT),'archived',t.archived_at_ms IS NOT NULL,'importedAt',t.imported_at_ms,'importedBy',t.imported_by,'batch',t.batch_id,'canArchive',(?2 AND ((p.linked_project_id IS NULL AND (p.owner_principal_id=?1 OR p.created_by=?1)) OR (p.linked_project_id IS NOT NULL AND EXISTS(SELECT 1 FROM project_members a WHERE a.project_id=p.linked_project_id AND a.principal_id=?1 AND a.role='OWNER' AND a.revoked_at_ms IS NULL)))),'archiveEvents',json(coalesce((SELECT json_group_array(json_object('operation',a.operation_id,'actor',a.actor_id,'at',a.created_at_ms,'reason',a.reason,'archived',a.archived,'revision',a.revision)) FROM (SELECT * FROM historical_archive_events e WHERE e.task_id=t.id ORDER BY revision DESC LIMIT 32) a),'[]'))) AS row FROM historical_tasks t JOIN historical_projects p ON p.id=t.history_project_id WHERE {visible} AND p.id=?3 AND t.id=?4 AND ?5 IS NULL AND ?6 IS NULL"),
            _=>return Err(ControlError{code:ErrorCode::InvalidArgument,message:"Unsupported history observation.".into(),retryable:false,details:Default::default()})
        };
        let n = i64::from(q.limit);
        let offset = n * i64::from(q.page);
        let rows: Vec<String> =
            sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ?7 OFFSET ?8"))
                .bind(actor)
                .bind(admin)
                .bind(&q.project)
                .bind(&q.requirement)
                .bind(&q.status)
                .bind(&q.keyword)
                .bind(n)
                .bind(offset)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(storage)?;
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
            .bind(actor)
            .bind(admin)
            .bind(&q.project)
            .bind(&q.requirement)
            .bind(&q.status)
            .bind(&q.keyword)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(storage)?;
        let rows = rows
            .into_iter()
            .map(|s| {
                serde_json::from_str(&s).map_err(|_| ControlError {
                    code: ErrorCode::InternalError,
                    message: "Invalid persisted history.".into(),
                    retryable: false,
                    details: Default::default(),
                })
            })
            .collect::<ControlResult<Vec<_>>>()?;
        Ok(ObservationPage {
            rows,
            meta: json!({"total":count,"history":true}),
        })
    }
}
