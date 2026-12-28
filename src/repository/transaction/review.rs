use super::*;

/// Review access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait ReviewRepository: Send {
    async fn reviews_page(
        &mut self,
        f: &crate::contracts::v1::ReviewList,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ReviewRow>>;
    async fn page_finding_links(
        &mut self,
        project: &str,
        reviews: &[&str],
    ) -> ControlResult<Vec<(String, String, String)>>;
    async fn findings_page(
        &mut self,
        f: &crate::contracts::v1::FindingList,
        state: Option<&str>,
        severity: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<FindingRow>>;
    async fn invalidate_manual_authorizations(
        &mut self,
        project: Option<&str>,
        principal: Option<&str>,
        now: i64,
    ) -> ControlResult<Vec<(String, String)>>;
    async fn reopen_approved_review(
        &mut self,
        project: &str,
        item: &str,
        revision: i64,
        now: i64,
        phase: &str,
    ) -> ControlResult<bool>;
    async fn insert_review(&mut self, row: &ReviewRow) -> ControlResult<()>;
    async fn open_findings(&mut self, project: &str, item: &str) -> ControlResult<Vec<FindingRow>>;
    async fn insert_finding(&mut self, row: &FindingRow) -> ControlResult<()>;
    async fn update_finding_severity(
        &mut self,
        project: &str,
        id: &str,
        severity: &str,
    ) -> ControlResult<()>;
    async fn resolve_finding(&mut self, row: &FindingRow) -> ControlResult<bool>;
    async fn link_review_finding(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        finding: &str,
        relation: &str,
    ) -> ControlResult<()>;
    async fn link_review_evidence(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        evidence: &str,
    ) -> ControlResult<()>;
    async fn approved_reviewers(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
        ai_native: bool,
    ) -> ControlResult<Vec<String>>;
    async fn settle_review_work(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool>;
    async fn candidate_source(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
    ) -> ControlResult<Option<CandidateSource>>;
    async fn contributor_ids(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<String>>;
    async fn reviewer_already_approved(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
        ai_native: bool,
    ) -> ControlResult<bool>;
    /// Historical approvals on this exact candidate, independent of later evidence refresh.
    async fn reviewer_has_approved_candidate(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
    ) -> ControlResult<bool>;
}

// AI-native approval is tied to the exact immutable candidate and review record.
// Unlike legacy validation-first review, subsequent test observations do not require
// the earlier reviewer to cite results that did not yet exist. Explicit citations
// were checked against the authoritative head at submission and must remain
// verifiable on that immutable candidate. Later test PASS results do not invalidate
// an earlier code review; the separately enforced final test gate handles current results.
const NATIVE_APPROVALS: &str = "SELECT DISTINCT r.reviewer_id FROM reviews r
 JOIN candidates c ON c.project_id=r.project_id AND c.work_item_id=r.work_item_id
 AND c.epoch=r.candidate_epoch AND c.sha=r.target_sha
 WHERE r.project_id=?1 AND r.work_item_id=?2 AND r.candidate_epoch=?3
 AND (?4 IS NULL OR r.target_sha=?4) AND (?5 IS NULL OR r.reviewer_id=?5)
 AND r.verdict='APPROVE'
 AND NOT EXISTS (
 SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id
 WHERE re.project_id=r.project_id AND re.review_id=r.id AND (
 e.work_item_id<>r.work_item_id OR e.candidate_epoch<>r.candidate_epoch OR e.candidate_sha<>r.target_sha
 OR e.verification<>'VERIFIED' OR e.conclusion<>'PASS'
 OR NOT EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id
 AND vm.project_id=e.project_id AND vm.revoked_at_ms IS NULL
 WHERE vp.id=e.verified_by AND vp.enabled=1 AND (vm.role='VERIFIER' OR (
 vm.role IN ('DEVELOPER','VALIDATOR','REVIEWER') AND e.kind IN ('TEST','CI','ARTIFACT','BUILD')
 AND e.source<>'MANUAL_ATTEST' AND e.provider_subject IS NOT NULL AND e.provider_revision>0
 AND EXISTS(SELECT 1 FROM executor_profiles ep WHERE ep.principal_id=vp.id AND ep.enabled=1 AND ep.engine<>'human-review')
 )))
 OR e.provider_subject IS NULL OR e.provider_revision IS NULL OR e.provider_revision<=0
 )) ORDER BY r.reviewer_id";

#[async_trait]
impl ReviewRepository for SqliteTransaction {
    async fn reviews_page(
        &mut self,
        f: &crate::contracts::v1::ReviewList,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ReviewRow>> {
        sqlx::query("SELECT * FROM reviews WHERE project_id=? AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR target_sha=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.target_sha).bind(&f.target_sha).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ReviewRow,id,project_id,work_item_id,execution_id,candidate_epoch,target_sha,reviewer_id,verdict,summary,criterion_results_json,created_at_ms)).collect()
    }
    async fn page_finding_links(
        &mut self,
        project: &str,
        reviews: &[&str],
    ) -> ControlResult<Vec<(String, String, String)>> {
        if reviews.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(reviews).map_err(|_| internal_storage_encoding())?;
        sqlx::query_as(
            "SELECT review_id,relation,finding_id FROM review_finding_links
            WHERE project_id=? AND review_id IN (SELECT value FROM json_each(?))
            ORDER BY review_id,relation,finding_id",
        )
        .bind(project)
        .bind(ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn findings_page(
        &mut self,
        f: &crate::contracts::v1::FindingList,
        state: Option<&str>,
        severity: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<FindingRow>> {
        sqlx::query("SELECT f.*,r.candidate_epoch AS origin_epoch FROM findings f JOIN reviews r ON r.project_id=f.project_id AND r.id=f.origin_review_id WHERE f.project_id=? AND (? IS NULL OR f.work_item_id=?) AND (? IS NULL OR f.status=?) AND (? IS NULL OR f.severity=?) AND (f.created_at_ms,f.id)>(?,?) ORDER BY f.created_at_ms,f.id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(state).bind(state).bind(severity).bind(severity).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(finding_record).collect()
    }
    async fn invalidate_manual_authorizations(
        &mut self,
        project: Option<&str>,
        principal: Option<&str>,
        now: i64,
    ) -> ControlResult<Vec<(String, String)>> {
        sqlx::query_as("UPDATE deliveries SET state=CASE WHEN mode='MANUAL_ACCEPT' THEN 'CANCELLED' ELSE 'UNKNOWN' END,revision=revision+1,updated_at_ms=?,ended_at_ms=CASE WHEN mode='MANUAL_ACCEPT' THEN ? ELSE NULL END WHERE state='AUTHORIZED' AND (? IS NULL OR project_id=?) AND (? IS NULL OR authorized_by=? OR EXISTS(SELECT 1 FROM reviews r WHERE r.project_id=deliveries.project_id AND r.work_item_id=deliveries.work_item_id AND r.candidate_epoch=deliveries.candidate_epoch AND r.reviewer_id=?) OR EXISTS(SELECT 1 FROM evidence e WHERE e.project_id=deliveries.project_id AND e.work_item_id=deliveries.work_item_id AND e.candidate_epoch=deliveries.candidate_epoch AND e.candidate_sha=deliveries.candidate_sha AND e.verified_by=?)) RETURNING project_id,id").bind(now).bind(now).bind(project).bind(project).bind(principal).bind(principal).bind(principal).bind(principal).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn reopen_approved_review(
        &mut self,
        project: &str,
        item: &str,
        revision: i64,
        now: i64,
        phase: &str,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase=?,state='QUEUED',block_reason='EVIDENCE_REFRESH_REQUIRED',revision=revision+1,available_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND phase='DELIVER' AND state='APPROVED'").bind(phase).bind(now).bind(now).bind(project).bind(item).bind(revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_review(&mut self, r: &ReviewRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO reviews(id,project_id,work_item_id,execution_id,candidate_epoch,target_sha,reviewer_id,verdict,summary,criterion_results_json,created_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.execution_id).bind(r.candidate_epoch).bind(&r.target_sha).bind(&r.reviewer_id).bind(&r.verdict).bind(&r.summary).bind(&r.criterion_results_json).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn open_findings(&mut self, project: &str, item: &str) -> ControlResult<Vec<FindingRow>> {
        sqlx::query("SELECT f.*,r.candidate_epoch AS origin_epoch FROM findings f JOIN reviews r ON r.project_id=f.project_id AND r.id=f.origin_review_id WHERE f.project_id=? AND f.work_item_id=? AND f.status='OPEN' ORDER BY f.id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(finding_record).collect()
    }
    async fn insert_finding(&mut self, r: &FindingRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO findings(id,project_id,work_item_id,origin_review_id,severity,fingerprint,location,description,reproduction,status,resolution_review_id,resolution_sha,created_at_ms,resolved_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.origin_review_id).bind(&r.severity).bind(&r.fingerprint).bind(&r.location).bind(&r.description).bind(&r.reproduction).bind(&r.status).bind(&r.resolution_review_id).bind(&r.resolution_sha).bind(r.created_at_ms).bind(r.resolved_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn update_finding_severity(
        &mut self,
        project: &str,
        id: &str,
        severity: &str,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE findings SET severity=? WHERE project_id=? AND id=? AND status='OPEN'")
            .bind(severity)
            .bind(project)
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(storage)?;
        Ok(())
    }
    async fn resolve_finding(&mut self, r: &FindingRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE findings SET status=?,resolution_review_id=?,resolution_sha=?,resolved_at_ms=? WHERE project_id=? AND id=? AND status='OPEN'").bind(&r.status).bind(&r.resolution_review_id).bind(&r.resolution_sha).bind(r.resolved_at_ms).bind(&r.project_id).bind(&r.id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn link_review_finding(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        finding: &str,
        relation: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO review_finding_links(project_id,work_item_id,review_id,finding_id,relation) VALUES (?,?,?,?,?)").bind(project).bind(item).bind(review).bind(finding).bind(relation).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn link_review_evidence(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        evidence: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO review_evidence(project_id,work_item_id,review_id,evidence_id) VALUES (?,?,?,?)").bind(project).bind(item).bind(review).bind(evidence).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn approved_reviewers(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
        ai_native: bool,
    ) -> ControlResult<Vec<String>> {
        if ai_native {
            return sqlx::query_scalar(NATIVE_APPROVALS)
                .bind(project)
                .bind(item)
                .bind(epoch)
                .bind(sha)
                .bind(Option::<&str>::None)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(storage);
        }
        sqlx::query_scalar("SELECT DISTINCT r.reviewer_id FROM reviews r WHERE r.project_id=? AND r.work_item_id=? AND r.candidate_epoch=? AND r.target_sha=? AND r.verdict='APPROVE'  AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND (e.verification<>'VERIFIED' OR e.conclusion<>'PASS' OR NOT EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) OR NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=e.project_id AND h.work_item_id=e.work_item_id AND h.candidate_epoch=e.candidate_epoch AND h.candidate_sha=e.candidate_sha AND h.kind=e.kind AND h.source=e.source AND h.check_key=e.check_key AND h.provider_subject=e.provider_subject AND h.provider_revision=e.provider_revision AND h.conclusion='PASS' AND h.sha256 IS e.sha256))) AND EXISTS (SELECT 1 FROM review_evidence re WHERE re.project_id=r.project_id AND re.review_id=r.id) AND NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=r.project_id AND h.work_item_id=r.work_item_id AND h.candidate_epoch=r.candidate_epoch AND h.candidate_sha=r.target_sha AND h.conclusion='PASS' AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND e.verification='VERIFIED' AND e.conclusion='PASS' AND EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) AND e.kind=h.kind AND e.source=h.source AND e.check_key=h.check_key AND e.provider_subject=h.provider_subject AND e.provider_revision=h.provider_revision AND e.sha256 IS h.sha256)) ORDER BY r.reviewer_id").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn settle_review_work(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase=?,state=?,block_reason=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='RUNNING'").bind(&r.phase).bind(&r.state).bind(&r.block_reason).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(ended).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn candidate_source(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
    ) -> ControlResult<Option<CandidateSource>> {
        sqlx::query("SELECT c.sha,c.epoch,c.development_execution_id,c.created_by,c.created_at_ms,e.work_ref FROM candidates c JOIN executions e ON e.project_id=c.project_id AND e.id=c.development_execution_id WHERE c.project_id=? AND c.work_item_id=? AND c.epoch=?").bind(project).bind(item).bind(epoch).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(|row|record!(row,CandidateSource,sha,epoch,development_execution_id,created_by,created_at_ms,work_ref)).transpose()
    }
    async fn contributor_ids(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("WITH RECURSIVE ancestors(id) AS (SELECT ? UNION SELECT d.depends_on_id FROM ancestors a JOIN work_item_dependencies d ON d.project_id=? AND d.run_id=? AND d.work_item_id=a.id) SELECT DISTINCT c.created_by FROM ancestors a JOIN candidates c ON c.project_id=? AND c.work_item_id=a.id ORDER BY c.created_by").bind(item).bind(project).bind(run).bind(project).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn reviewer_already_approved(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
        ai_native: bool,
    ) -> ControlResult<bool> {
        if ai_native {
            return Ok(sqlx::query_scalar::<_, String>(NATIVE_APPROVALS)
                .bind(project)
                .bind(item)
                .bind(epoch)
                .bind(Option::<&str>::None)
                .bind(reviewer)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(storage)?
                .is_some());
        }
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM reviews r WHERE r.project_id=? AND r.work_item_id=? AND r.candidate_epoch=? AND r.reviewer_id=? AND r.verdict='APPROVE'  AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND (e.verification<>'VERIFIED' OR e.conclusion<>'PASS' OR NOT EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) OR NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=e.project_id AND h.work_item_id=e.work_item_id AND h.candidate_epoch=e.candidate_epoch AND h.candidate_sha=e.candidate_sha AND h.kind=e.kind AND h.source=e.source AND h.check_key=e.check_key AND h.provider_subject=e.provider_subject AND h.provider_revision=e.provider_revision AND h.conclusion='PASS' AND h.sha256 IS e.sha256))) AND EXISTS (SELECT 1 FROM review_evidence re WHERE re.project_id=r.project_id AND re.review_id=r.id) AND NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=r.project_id AND h.work_item_id=r.work_item_id AND h.candidate_epoch=r.candidate_epoch AND h.candidate_sha=r.target_sha AND h.conclusion='PASS' AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND e.verification='VERIFIED' AND e.conclusion='PASS' AND EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) AND e.kind=h.kind AND e.source=h.source AND e.check_key=h.check_key AND e.provider_subject=h.provider_subject AND e.provider_revision=h.provider_revision AND e.sha256 IS h.sha256)) )").bind(project).bind(item).bind(epoch).bind(reviewer).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn reviewer_has_approved_candidate(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
    ) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM reviews r JOIN candidates c ON c.project_id=r.project_id AND c.work_item_id=r.work_item_id AND c.epoch=r.candidate_epoch AND c.sha=r.target_sha WHERE r.project_id=? AND r.work_item_id=? AND r.candidate_epoch=? AND r.reviewer_id=? AND r.verdict='APPROVE')").bind(project).bind(item).bind(epoch).bind(reviewer).fetch_one(&mut *self.tx).await.map_err(storage)
    }
}
