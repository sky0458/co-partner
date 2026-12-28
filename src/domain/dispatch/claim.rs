use super::*;
impl DispatchDomain {
    /// Acquire a phase-specific lease before preparing a bound working tree.
    /// No execution authorization is emitted without a fresh trusted Git observation.
    pub async fn work_item_claim(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        let project = input.project_id.clone();
        let mut result = self.claim_lease(actor, input).await?;
        let spec = match &result.result {
            ClaimResult::Claimed { assignment, .. } if assignment.run.repository_base.is_some() => {
                Some(assignment.workspace_spec.clone())
            }
            _ => None,
        };
        if let Some(s) = spec {
            let git = self.git.as_ref().ok_or_else(internal)?;
            // Never create a late orphan after cancellation/reconciliation and
            // retirement. Acquire the persistent write authority before Git's
            // repo/host locks and check the actual fence both before and after
            // preparing. Any cancelled/expired/failed preparation stays PENDING
            // for the same independently authorized retirement path. A replay
            // must not remove a tree another legitimate caller already received.
            let mut tx = self.store.begin_write().await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut tx,
                actor,
                &project,
                &result,
            )
            .await?;
            let path = git.prepare_workspace(&project, &s).await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut tx,
                actor,
                &project,
                &result,
            )
            .await?;
            if let ClaimResult::Claimed { assignment, .. } = &result.result {
                tx.workspace_phase(&project, &assignment.execution.id, "ACTIVE", Some(&path))
                    .await?;
            }
            tx.commit().await?;
            if let ClaimResult::Claimed { assignment, .. } = &mut result.result {
                assignment.workspace_spec.worktree_path = Some(path);
            }
        }
        Ok(result)
    }
    async fn claim_lease(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        let project_id = &input.project_id;
        let mut pre = self.store.begin_read().await?;
        let profile = claim_profile(&mut pre, actor, project_id).await?;
        key(&input.idempotency_key)?;
        let pre_context = WriteContext::new(
            actor,
            Some(project_id),
            "co_partner_work_item_claim",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = pre_context.replay(&mut pre).await? {
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut pre,
                actor,
                project_id,
                &result,
            )
            .await?;
            pre.commit().await?;
            return self.reverify_claim_replay(actor, project_id, result).await;
        }
        let project = pre.project(project_id).await?.ok_or_else(not_found)?;
        if !project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        validate_claim_input(&input, &profile)?;
        if let Some(id) = &input.work_item_id {
            if pre.work_row(project_id, id).await?.is_none() {
                return Err(not_found());
            }
        }
        let roles = pre.roles(project_id, &actor.principal_id).await?;
        pre.commit().await?;

        let scan = self
            .scan_candidates(actor, &input, &project, &roles)
            .await?;
        self.reserve_lease(actor, input, project, scan).await
    }
}
