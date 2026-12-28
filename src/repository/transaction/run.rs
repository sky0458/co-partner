use super::*;

/// Run access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait RunRepository: Send {
    async fn run_items(&mut self, project: &str, run: &str) -> ControlResult<Vec<WorkRow>>;
    async fn pending_native_anchors(&mut self, project: &str) -> ControlResult<Vec<WorkRow>>;
    /// Compare-and-set one run's frozen policy under the caller's write lock.
    async fn migrate_run_policy(
        &mut self,
        run: &RunRow,
        policy_version: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn run_has_live_execution(&mut self, project: &str, run: &str) -> ControlResult<bool>;
    async fn candidate_has_post_develop_attempt(&mut self, item: &WorkRow) -> ControlResult<bool>;
    async fn set_run_control(
        &mut self,
        run: &RunRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn set_work_control(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool>;
    async fn pending_run_reconciliation(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Vec<String>>;
    async fn pending_item_reconciliation(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<String>>;
    async fn count_open_item_decisions(&mut self, project: &str, item: &str) -> ControlResult<i64>;
    async fn cancel_item_decisions(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<()>;
    async fn latest_run(
        &mut self,
        project: &str,
        requirement: &str,
        version: Option<i64>,
    ) -> ControlResult<Option<RunRow>>;
    async fn run(
        &mut self,
        project: &str,
        requirement: &str,
        id: &str,
    ) -> ControlResult<Option<RunRow>>;
    async fn finish_delivery_run(
        &mut self,
        run: &RunRow,
        item: &WorkRow,
        now: i64,
    ) -> ControlResult<bool>;
    async fn record_run_base_proof(
        &mut self,
        project: &str,
        run: &str,
        base: &str,
        target: &str,
        now: i64,
    ) -> ControlResult<()>;
    async fn insert_run(
        &mut self,
        row: &RunRow,
        actor: &str,
        rerun_from: Option<&str>,
    ) -> ControlResult<()>;
    async fn insert_plan_item(&mut self, item: &WorkItem, now: i64) -> ControlResult<()>;
    async fn insert_plan_dependency(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
        predecessor: &str,
    ) -> ControlResult<()>;
}

#[async_trait]
impl RunRepository for SqliteTransaction {
    async fn migrate_run_policy(
        &mut self,
        run: &RunRow,
        policy_version: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE requirement_runs SET policy_version=?,revision=revision+1,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND policy_version=? AND state='ACTIVE'")
            .bind(policy_version).bind(now).bind(&run.project_id).bind(&run.id).bind(run.revision).bind(run.policy_version)
            .execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn run_has_live_execution(&mut self, project: &str, run: &str) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM executions e JOIN work_items w ON w.project_id=e.project_id AND w.id=e.work_item_id WHERE e.project_id=? AND w.run_id=? AND e.state IN ('LEASED','RUNNING'))")
            .bind(project).bind(run).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn candidate_has_post_develop_attempt(&mut self, item: &WorkRow) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM executions WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND phase IN ('VALIDATE','REVIEW'))")
            .bind(&item.project_id).bind(&item.id).bind(item.candidate_epoch).fetch_one(&mut *self.tx).await.map_err(storage)
    }

    async fn pending_native_anchors(&mut self, project: &str) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT w.* FROM requirement_runs r JOIN work_items w ON w.project_id=r.project_id AND w.id=r.delivery_item_id
          JOIN project_policies p ON p.project_id=r.project_id AND p.version=r.policy_version
          WHERE r.project_id=? AND r.state IN ('ACTIVE','PAUSED') AND w.role='ANCHOR' AND w.phase='DELIVER'
          AND w.state='APPROVED' AND json_type(p.policy_json,'$.workflow')='object' ORDER BY w.id")
          .bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(work_record).collect()
    }
    async fn run_items(&mut self, project: &str, run: &str) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT * FROM work_items WHERE project_id=? AND run_id=? ORDER BY id")
            .bind(project)
            .bind(run)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(storage)?
            .into_iter()
            .map(work_record)
            .collect()
    }
    async fn set_run_control(
        &mut self,
        r: &RunRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE requirement_runs SET state=?,revision=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(&r.state).bind(r.revision).bind(now).bind(r.ended_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn set_work_control(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state=?,phase=?,block_reason=?,paused_from=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(&r.state).bind(&r.phase).bind(&r.block_reason).bind(&r.paused_from).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(ended).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn pending_run_reconciliation(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT e.id FROM executions e JOIN work_items w ON w.project_id=e.project_id AND w.id=e.work_item_id WHERE e.project_id=? AND w.run_id=? AND (e.reconciliation_state='PENDING' OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=e.project_id AND x.execution_id=e.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) UNION SELECT d.id FROM deliveries d WHERE d.project_id=? AND d.run_id=? AND (d.state IN ('IN_FLIGHT','UNKNOWN') OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=d.project_id AND x.delivery_id=d.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) ORDER BY 1").bind(project).bind(run).bind(project).bind(run).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn pending_item_reconciliation(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT e.id FROM executions e WHERE e.project_id=? AND e.work_item_id=? AND (e.reconciliation_state='PENDING' OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=e.project_id AND x.execution_id=e.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) ORDER BY e.id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn count_open_item_decisions(&mut self, project: &str, item: &str) -> ControlResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM decisions WHERE project_id=? AND work_item_id=? AND state='OPEN'",
        )
        .bind(project)
        .bind(item)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn cancel_item_decisions(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE decisions SET state='CANCELLED',revision=revision+1,resolved_at_ms=? WHERE project_id=? AND work_item_id=? AND state='OPEN'").bind(now).bind(project).bind(item).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn latest_run(
        &mut self,
        project: &str,
        requirement: &str,
        version: Option<i64>,
    ) -> ControlResult<Option<RunRow>> {
        let query = format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND (? IS NULL OR r.requirement_version=?) ORDER BY r.run_no DESC LIMIT 1");
        sqlx::query(&query)
            .bind(project)
            .bind(requirement)
            .bind(version)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn run(
        &mut self,
        project: &str,
        requirement: &str,
        id: &str,
    ) -> ControlResult<Option<RunRow>> {
        let query = format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND r.id=?");
        sqlx::query(&query)
            .bind(project)
            .bind(requirement)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn finish_delivery_run(
        &mut self,
        run: &RunRow,
        item: &WorkRow,
        now: i64,
    ) -> ControlResult<bool> {
        let updated=sqlx::query("UPDATE work_items SET state='DONE',revision=revision+1,ended_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND phase='DELIVER' AND state='APPROVED'").bind(now).bind(now).bind(&item.project_id).bind(&item.id).bind(item.revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1;
        if !updated {
            return Ok(false);
        }
        Ok(sqlx::query("UPDATE requirement_runs SET state='DONE',revision=revision+1,ended_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='ACTIVE'").bind(now).bind(now).bind(&run.project_id).bind(&run.id).bind(run.revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn record_run_base_proof(
        &mut self,
        project: &str,
        run: &str,
        base: &str,
        target: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO run_base_proofs(project_id,run_id,base_sha,observed_target_sha,verified_at_ms) VALUES (?,?,?,?,?) ON CONFLICT(project_id,run_id) DO UPDATE SET base_sha=excluded.base_sha,observed_target_sha=excluded.observed_target_sha,verified_at_ms=excluded.verified_at_ms").bind(project).bind(run).bind(base).bind(target).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_run(
        &mut self,
        r: &RunRow,
        actor: &str,
        rerun_from: Option<&str>,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirement_runs(id,project_id,requirement_id,requirement_version,run_no,policy_version,base_sha,delivery_item_id,state,revision,activated_by,rerun_from_id,created_at_ms,updated_at_ms,ended_at_ms,repository_base_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.project_id).bind(&r.requirement_id).bind(r.requirement_version).bind(r.run_no).bind(r.policy_version).bind(&r.base_sha).bind(&r.delivery_item_id).bind(&r.state).bind(r.revision).bind(actor).bind(rerun_from).bind(r.created_at_ms).bind(r.created_at_ms).bind(r.ended_at_ms).bind(&r.repository_base_json).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_plan_item(&mut self, item: &WorkItem, now: i64) -> ControlResult<()> {
        // Store typed domain facts; initialization invariants are determined by Domain.
        use crate::contracts::v1::WorkRole;
        let role = match item.role {
            WorkRole::Anchor => "ANCHOR",
            WorkRole::Change => "CHANGE",
        };
        let encode = |v: &Vec<String>| {
            serde_json::to_string(v).map_err(|_| ControlError {
                code: ErrorCode::InternalError,
                message: "Encoding plan failed.".into(),
                retryable: false,
                details: Default::default(),
            })
        };
        sqlx::query("INSERT INTO work_items(id,project_id,run_id,plan_key,role,title,instructions,criterion_ids_json,allowed_paths_json,required_capabilities_json,phase_required_capabilities_json,resource_keys_json,priority,phase,state,revision,available_at_ms,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?, 'DEVELOP','QUEUED',1,?,?,?)")
            .bind(&item.id).bind(&item.project_id).bind(&item.run_id).bind(&item.plan_key).bind(role).bind(&item.title).bind(&item.instructions)
            .bind(encode(&item.criterion_ids)?).bind(encode(&item.allowed_paths)?).bind(encode(&item.required_capabilities)?).bind(item.phase_required_capabilities.as_ref().map(serde_json::to_string).transpose().map_err(|_| internal_storage_encoding())?).bind(encode(&item.resource_keys)?)
            .bind(i64::from(item.priority)).bind(now).bind(now).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_plan_dependency(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
        predecessor: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO work_item_dependencies(project_id,run_id,work_item_id,depends_on_id) VALUES (?,?,?,?)").bind(project).bind(run).bind(item).bind(predecessor).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
}
