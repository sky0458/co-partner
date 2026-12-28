use super::*;

/// Audit access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait AuditRepository: Send {
    async fn audit_page(
        &mut self,
        f: &crate::contracts::v1::AuditList,
        after: i64,
        limit: i64,
    ) -> ControlResult<Vec<AuditRow>>;
    async fn cursor_key(&mut self) -> ControlResult<Vec<u8>>;
    async fn receipt(
        &mut self,
        principal: &str,
        scope: &str,
        tool: &str,
        key: &str,
    ) -> ControlResult<Option<ReceiptRow>>;
    async fn insert_receipt(&mut self, row: &ReceiptRow) -> ControlResult<()>;
    async fn insert_event(&mut self, row: &EventRow) -> ControlResult<()>;
}

#[async_trait]
impl AuditRepository for SqliteTransaction {
    async fn audit_page(
        &mut self,
        f: &crate::contracts::v1::AuditList,
        after: i64,
        limit: i64,
    ) -> ControlResult<Vec<AuditRow>> {
        sqlx::query("SELECT seq,project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,occurred_at_ms,payload_json FROM audit_events WHERE project_id=? AND (? IS NULL OR aggregate_type=?) AND (? IS NULL OR aggregate_id=?) AND seq>? ORDER BY seq LIMIT ?").bind(&f.project_id).bind(&f.aggregate_type).bind(&f.aggregate_type).bind(&f.aggregate_id).bind(&f.aggregate_id).bind(after).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,AuditRow,seq,project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,occurred_at_ms,payload_json)).collect()
    }
    async fn cursor_key(&mut self) -> ControlResult<Vec<u8>> {
        sqlx::query_scalar("SELECT signing_key FROM cursor_signing WHERE singleton=1")
            .fetch_one(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn receipt(
        &mut self,
        principal: &str,
        scope: &str,
        tool: &str,
        key: &str,
    ) -> ControlResult<Option<ReceiptRow>> {
        sqlx::query("SELECT * FROM idempotency_receipts WHERE principal_id=? AND scope_key=? AND tool_name=? AND idempotency_key=?")
            .bind(principal).bind(scope).bind(tool).bind(key)
            .fetch_optional(&mut *self.tx).await.map_err(storage)?.map(receipt_row).transpose()
    }
    async fn insert_receipt(&mut self, r: &ReceiptRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO idempotency_receipts(principal_id,scope_key,project_id,tool_name,idempotency_key,request_sha256,result_json,created_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.principal_id).bind(&r.scope_key).bind(&r.project_id).bind(&r.tool_name).bind(&r.idempotency_key)
            .bind(&r.request_sha256).bind(&r.result_json).bind(r.created_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_event(&mut self, r: &EventRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO audit_events(project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,payload_json,occurred_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.project_id).bind(&r.aggregate_type).bind(&r.aggregate_id).bind(&r.event_type)
            .bind(&r.actor_id).bind(&r.request_id).bind(r.payload.to_string()).bind(r.occurred_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
}
