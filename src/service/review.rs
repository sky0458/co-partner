use super::*;
#[derive(Clone)]
pub struct ReviewService {
    pub(super) domain: ReviewDomain,
    pub(super) dispatch: DispatchDomain,
    pub(super) execution: ExecutionDomain,
    pub(super) evidence: EvidenceDomain,
}
impl ReviewService {
    pub async fn review_submit(
        &self,
        actor: &AuthContext,
        input: ReviewSubmit,
    ) -> ControlResult<ApiSuccess<ReviewResult>> {
        self.domain.review_submit(actor, input).await
    }
    pub async fn finding_list(
        &self,
        actor: &AuthContext,
        input: FindingList,
    ) -> ControlResult<ListPage<Finding>> {
        self.domain.finding_list(actor, input).await
    }
    pub async fn review_list(
        &self,
        actor: &AuthContext,
        input: ReviewList,
    ) -> ControlResult<ListPage<Review>> {
        self.domain.review_list(actor, input).await
    }
}

use crate::contracts::human_review::*;
impl ReviewService {
    /// A receipt is immutable. Re-read the live execution before returning its deadline.
    pub async fn claim(
        &self,
        actor: &AuthContext,
        cmd: HumanClaim,
    ) -> Result<ReviewPacket, ReviewClaimError> {
        self.domain
            .check_human_reviewer(actor, &cmd.project_id)
            .await?;
        let claim = WorkItemClaim {
            project_id: cmd.project_id.clone(),
            idempotency_key: cmd.idempotency_key,
            work_item_id: Some(cmd.work_item_id.clone()),
            phase: Some(WorkPhase::Review),
            capabilities: None,
            lease_seconds: None,
        };
        let assignment = match self.dispatch.work_item_claim(actor, claim).await?.result {
            ClaimResult::Claimed { assignment, .. } => assignment,
            ClaimResult::NotClaimed { reason, .. } => {
                return Err(ReviewClaimError::NotClaimed(reason))
            }
        };
        let execution = self
            .execution
            .current_review(actor, &cmd.project_id, assignment.execution.id)
            .await?;
        if !ExecutionDomain::active_review(actor, &execution, Some(&assignment.execution.fence)) {
            return Err(ReviewClaimError::Revoked);
        }
        let page = self
            .evidence
            .verified_for_review(
                actor,
                cmd.project_id,
                cmd.work_item_id,
                assignment.execution.candidate_sha,
                None,
            )
            .await?;
        let criteria = ReviewDomain::assigned_criteria(
            &assignment.work_item,
            assignment.requirement_version.acceptance_criteria,
        );
        Ok(ReviewPacket {
            execution,
            criteria,
            evidence: page.items,
            next_cursor: page.next_cursor,
            findings: assignment.unresolved_findings,
        })
    }
    /// Recheck the current reviewer and candidate scope on every page.
    pub async fn evidence_page(
        &self,
        actor: &AuthContext,
        cmd: ReviewEvidencePage,
    ) -> ControlResult<ListPage<Evidence>> {
        self.domain
            .check_human_reviewer(actor, &cmd.project_id)
            .await?;
        let ex = self
            .execution
            .current_review(actor, &cmd.project_id, cmd.execution_id)
            .await?;
        ExecutionDomain::require_review_page(actor, &ex)?;
        self.evidence
            .verified_for_review(
                actor,
                cmd.project_id,
                ex.work_item_id,
                ex.candidate_sha,
                Some(cmd.cursor),
            )
            .await
    }
    /// Heartbeat owns the final fence and expiry decision.
    pub async fn renew(
        &self,
        actor: &AuthContext,
        cmd: ExecutionHeartbeat,
    ) -> ControlResult<Execution> {
        self.domain
            .check_human_reviewer(actor, &cmd.project_id)
            .await?;
        let ex = self
            .execution
            .current_review(actor, &cmd.project_id, cmd.execution_id.clone())
            .await?;
        ExecutionDomain::require_review_owner(actor, &ex)?;
        Ok(self.execution.execution_heartbeat(actor, cmd).await?.result)
    }
    /// Interactive submission requires additional human qualification.
    pub async fn submit(
        &self,
        actor: &AuthContext,
        cmd: ReviewSubmit,
    ) -> ControlResult<ReviewResult> {
        self.domain
            .check_human_reviewer(actor, &cmd.project_id)
            .await?;
        Ok(self.domain.review_submit(actor, cmd).await?.result)
    }
}
