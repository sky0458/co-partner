use super::*;

/// Evidence access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait EvidenceRepository: Send {
    async fn evidence_page(
        &mut self,
        filter: &crate::contracts::v1::EvidenceList,
        kind: Option<&str>,
        verification: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<EvidenceRow>>;
    async fn observe_provider_head(&mut self, row: &ProviderHeadRow) -> ControlResult<bool>;
    async fn provider_heads(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<ProviderHeadRow>>;
    async fn insert_evidence(&mut self, row: &EvidenceRow) -> ControlResult<()>;
    async fn evidence_row(&mut self, project: &str, id: &str)
        -> ControlResult<Option<EvidenceRow>>;
    async fn update_evidence_verification(&mut self, row: &EvidenceRow) -> ControlResult<bool>;
    /// Previously verified provider watermarks for this candidate before the actual Test lease.
    async fn prior_test_provider_revisions(
        &mut self,
        execution: &ExecutionRow,
    ) -> ControlResult<Vec<(String, String, String, String, i64)>>;
    async fn candidate_evidence(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<EvidenceRow>>;
}

#[async_trait]
impl EvidenceRepository for SqliteTransaction {
    async fn evidence_page(
        &mut self,
        f: &crate::contracts::v1::EvidenceList,
        kind: Option<&str>,
        verification: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<EvidenceRow>> {
        sqlx::query("SELECT * FROM evidence WHERE project_id=? AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR execution_id=?) AND (? IS NULL OR candidate_sha=?) AND (? IS NULL OR kind=?) AND (? IS NULL OR verification=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.execution_id).bind(&f.execution_id).bind(&f.candidate_sha).bind(&f.candidate_sha).bind(kind).bind(kind).bind(verification).bind(verification).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(evidence_record).collect()
    }
    async fn observe_provider_head(&mut self, r: &ProviderHeadRow) -> ControlResult<bool> {
        Ok(sqlx::query("INSERT INTO evidence_provider_heads(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject,provider_revision,conclusion,sha256,verified_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject) DO UPDATE SET provider_revision=excluded.provider_revision,conclusion=CASE WHEN excluded.provider_revision=evidence_provider_heads.provider_revision THEN 'CONFLICT' ELSE excluded.conclusion END,sha256=excluded.sha256,verified_at_ms=excluded.verified_at_ms WHERE excluded.provider_revision>evidence_provider_heads.provider_revision OR (excluded.provider_revision=evidence_provider_heads.provider_revision AND evidence_provider_heads.conclusion<>'CONFLICT' AND (excluded.conclusion<>evidence_provider_heads.conclusion OR excluded.sha256 IS NOT evidence_provider_heads.sha256))")
        .bind(&r.project_id).bind(&r.work_item_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.kind).bind(&r.source).bind(&r.check_key).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.conclusion).bind(&r.sha256).bind(r.verified_at_ms).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn provider_heads(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<ProviderHeadRow>> {
        sqlx::query("SELECT * FROM evidence_provider_heads WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=? ORDER BY provider_subject").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ProviderHeadRow,project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject,provider_revision,conclusion,sha256,verified_at_ms)).collect()
    }
    async fn insert_evidence(&mut self, r: &EvidenceRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO evidence(id,project_id,work_item_id,execution_id,candidate_epoch,candidate_sha,kind,source,check_key,external_ref,uri,sha256,conclusion,metadata_json,verification,source_check_ref,provider_subject,provider_revision,verified_by,verified_at_ms,created_by,created_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.execution_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.kind).bind(&r.source).bind(&r.check_key).bind(&r.external_ref).bind(&r.uri).bind(&r.sha256).bind(&r.conclusion).bind(&r.metadata_json).bind(&r.verification).bind(&r.source_check_ref).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.verified_by).bind(r.verified_at_ms).bind(&r.created_by).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn evidence_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<EvidenceRow>> {
        sqlx::query("SELECT * FROM evidence WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(evidence_record)
            .transpose()
    }
    async fn update_evidence_verification(&mut self, r: &EvidenceRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE evidence SET verification=?,source_check_ref=?,provider_subject=?,provider_revision=?,verified_by=?,verified_at_ms=? WHERE project_id=? AND id=? AND verification='REPORTED'").bind(&r.verification).bind(&r.source_check_ref).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.verified_by).bind(r.verified_at_ms).bind(&r.project_id).bind(&r.id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn prior_test_provider_revisions(
        &mut self,
        execution: &ExecutionRow,
    ) -> ControlResult<Vec<(String, String, String, String, i64)>> {
        sqlx::query_as("SELECT kind,source,check_key,provider_subject,MAX(provider_revision)
          FROM evidence WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=?
          AND verification='VERIFIED' AND check_key IS NOT NULL AND provider_subject IS NOT NULL
          AND provider_revision>0 AND verified_at_ms<=? AND (execution_id IS NULL OR execution_id<>?)
          GROUP BY kind,source,check_key,provider_subject")
          .bind(&execution.project_id).bind(&execution.work_item_id).bind(execution.candidate_epoch)
          .bind(&execution.candidate_sha).bind(execution.leased_at_ms).bind(&execution.id)
          .fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn candidate_evidence(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<EvidenceRow>> {
        sqlx::query("SELECT e.* FROM evidence e WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=? AND (e.verification<>'VERIFIED' OR EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1 AND (vm.role='VERIFIER' OR (vm.role IN ('DEVELOPER','VALIDATOR','REVIEWER') AND e.kind IN ('TEST','CI','ARTIFACT','BUILD') AND e.source<>'MANUAL_ATTEST' AND e.provider_subject IS NOT NULL AND e.provider_revision>0 AND EXISTS(SELECT 1 FROM executor_profiles ep WHERE ep.principal_id=vp.id AND ep.enabled=1 AND ep.engine<>'human-review') AND EXISTS(SELECT 1 FROM work_items w JOIN requirement_runs r ON r.id=w.run_id AND r.project_id=w.project_id JOIN project_policies fp ON fp.project_id=r.project_id AND fp.version=r.policy_version JOIN projects p ON p.id=r.project_id JOIN project_policies cp ON cp.project_id=p.id AND cp.version=p.policy_version WHERE w.id=e.work_item_id AND w.project_id=e.project_id AND json_type(fp.policy_json,'$.workflow')='object' AND json_type(cp.policy_json,'$.workflow')='object'))))) ORDER BY id").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(evidence_record).collect()
    }
}
