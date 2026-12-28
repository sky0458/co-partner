use super::*;

/// Delivery access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait DeliveryRepository: Send {
    async fn deliveries_page(
        &mut self,
        project: &str,
        run: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DeliveryRow>>;
    async fn delivery(&mut self, project: &str, id: &str) -> ControlResult<Option<DeliveryRow>>;
    async fn open_delivery(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Option<DeliveryRow>>;
    async fn insert_delivery(&mut self, row: &DeliveryRow) -> ControlResult<()>;
    async fn settle_delivery(&mut self, row: &DeliveryRow, expected: i64) -> ControlResult<bool>;
    async fn reauthorize_delivery(
        &mut self,
        row: &DeliveryRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn insert_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        digest: &str,
        summary: &str,
    ) -> ControlResult<()>;
    async fn delivery_operation(
        &mut self,
        project: &str,
        delivery: &str,
    ) -> ControlResult<Option<(String, String, Option<String>)>>;
    async fn record_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        state: &str,
        provider_ref: Option<&str>,
        summary: &str,
    ) -> ControlResult<bool>;

    async fn link_delivery_evidence(&mut self, row: &DeliveryRow, id: &str) -> ControlResult<()>;
    async fn count_unfinished_dependencies(
        &mut self,
        project: &str,
        run: &str,
        anchor: &str,
    ) -> ControlResult<i64>;
}

#[async_trait]
impl DeliveryRepository for SqliteTransaction {
    async fn deliveries_page(
        &mut self,
        project: &str,
        run: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND run_id=? AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(project).bind(run).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(delivery_record).collect()
    }
    async fn delivery(&mut self, project: &str, id: &str) -> ControlResult<Option<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(delivery_record)
            .transpose()
    }
    async fn open_delivery(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Option<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND run_id=? AND state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN')").bind(project).bind(run).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(delivery_record).transpose()
    }
    async fn insert_delivery(&mut self, r: &DeliveryRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO deliveries(id,project_id,run_id,work_item_id,candidate_epoch,candidate_sha,target_ref,expected_target_sha,mode,state,authorized_by,confirmed_by,external_ref,observed_sha,reason,revision,created_at_ms,updated_at_ms,ended_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.run_id).bind(&r.work_item_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.target_ref).bind(&r.expected_target_sha).bind(&r.mode).bind(&r.state).bind(&r.authorized_by).bind(&r.confirmed_by).bind(&r.external_ref).bind(&r.observed_sha).bind(&r.reason).bind(r.revision).bind(r.created_at_ms).bind(r.updated_at_ms).bind(r.ended_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn settle_delivery(&mut self, r: &DeliveryRow, expected: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE deliveries SET state=?,confirmed_by=?,external_ref=?,observed_sha=?,reason=?,revision=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state IN ('AUTHORIZED','UNKNOWN','IN_FLIGHT')").bind(&r.state).bind(&r.confirmed_by).bind(&r.external_ref).bind(&r.observed_sha).bind(&r.reason).bind(r.revision).bind(r.updated_at_ms).bind(r.ended_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn reauthorize_delivery(
        &mut self,
        r: &DeliveryRow,
        expected: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE deliveries SET state='AUTHORIZED',authorized_by=?,reason=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='UNKNOWN' AND mode<>'MANUAL_ACCEPT' AND observed_sha IS NOT NULL AND external_ref IS NOT NULL").bind(&r.authorized_by).bind(&r.reason).bind(r.revision).bind(r.updated_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        digest: &str,
        summary: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO external_operations(id,project_id,delivery_id,operation_kind,operation_key,input_digest,state,outcome_summary,created_by,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,?,'INTENDED',?,?,?,?)")
        .bind(&row.id).bind(&row.project_id).bind(&row.id).bind(&row.mode).bind(&row.id).bind(digest).bind(summary).bind(&row.authorized_by).bind(row.created_at_ms).bind(row.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn delivery_operation(
        &mut self,
        project: &str,
        delivery: &str,
    ) -> ControlResult<Option<(String, String, Option<String>)>> {
        sqlx::query_as("SELECT state,outcome_summary,provider_ref FROM external_operations WHERE project_id=? AND delivery_id=? AND id=delivery_id").bind(project).bind(delivery).fetch_optional(&mut *self.tx).await.map_err(storage)
    }
    async fn record_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        state: &str,
        provider_ref: Option<&str>,
        summary: &str,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE external_operations SET state=?,provider_ref=?,outcome_summary=?,updated_at_ms=? WHERE project_id=? AND id=? AND delivery_id=? AND (provider_ref IS NULL OR provider_ref IS ?)").bind(state).bind(provider_ref).bind(summary).bind(row.updated_at_ms).bind(&row.project_id).bind(&row.id).bind(&row.id).bind(provider_ref).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn link_delivery_evidence(&mut self, r: &DeliveryRow, id: &str) -> ControlResult<()> {
        sqlx::query("INSERT INTO delivery_evidence(project_id,work_item_id,delivery_id,evidence_id) VALUES(?,?,?,?)").bind(&r.project_id).bind(&r.work_item_id).bind(&r.id).bind(id).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn count_unfinished_dependencies(
        &mut self,
        project: &str,
        run: &str,
        anchor: &str,
    ) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM work_items WHERE project_id=? AND run_id=? AND id<>? AND state<>'DONE'").bind(project).bind(run).bind(anchor).fetch_one(&mut *self.tx).await.map_err(storage)
    }
}
