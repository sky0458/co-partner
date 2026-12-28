use super::*;

/// Observation access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait ObservationRepository: Send {
    async fn observation_stamp(&mut self, principal: &str) -> ControlResult<(i64, i64)>;
    async fn observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage>;
}

#[async_trait]
impl ObservationRepository for SqliteTransaction {
    async fn observation_stamp(&mut self, principal: &str) -> ControlResult<(i64, i64)> {
        sqlx::query_as("SELECT coalesce((SELECT max(seq) FROM audit_events),0)+(SELECT count(*) FROM identity_admin_events)+(SELECT count(*) FROM historical_import_batches)+(SELECT count(*) FROM historical_archive_events)+(SELECT count(*) FROM web_jwt_events),coalesce((SELECT min(min(e.lease_expires_at_ms,e.hard_deadline_ms)) FROM executions e WHERE e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>CAST(unixepoch('subsec')*1000 AS INTEGER) AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=? AND m.project_id=e.project_id AND m.revoked_at_ms IS NULL)),0)").bind(principal).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage> {
        self.observer_read(actor, admin, q, now).await
    }
}
