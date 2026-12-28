use super::*;
impl RequirementDomain {
    /// Freeze current requirement, policy and a validated full DAG in exactly one transaction.
    pub async fn requirement_activate(
        &self,
        actor: &AuthContext,
        input: RequirementActivate,
    ) -> ControlResult<ApiSuccess<ActivationResult>> {
        // Observe trusted local Git outside the write transaction, after initial authorization.
        // A committed replay keeps its original proof/envelope even if the local ref later moves.
        let proof = if let Some(git) = &self.git {
            let mut pre = self.store.begin_read().await?;
            authorize(&mut pre, actor, &input.project_id, &["OWNER"]).await?;
            key(&input.idempotency_key)?;
            let context = WriteContext::new(
                actor,
                Some(&input.project_id),
                "co_partner_requirement_activate",
                &input.idempotency_key,
                &input,
            )?;
            if let Some(result) = context.replay(&mut pre).await? {
                pre.commit().await?;
                return Ok(result);
            }
            let p = pre
                .project(&input.project_id)
                .await?
                .ok_or_else(not_found)?;
            if !p.enabled {
                return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
            }
            let v = pre
                .version(
                    &input.project_id,
                    &input.requirement_id,
                    positive_integer(&input.version, "version")?,
                )
                .await?
                .ok_or_else(not_found)?;
            if pre
                .external_closure(&input.project_id, &input.requirement_id, v.version)
                .await?
                .is_some()
            {
                return Err(error(ErrorCode::InvalidTransition,"This immutable requirement version has an external closure; create a new version to begin work."));
            }
            let b = self.validate_repository_base(
                &input.project_id,
                decode_repo(&v.repository_base_json)?,
            )?;
            if native_owner_required(self.identity.as_deref(), &mut pre).await? && b.is_none() {
                return Err(error(ErrorCode::Forbidden,"The deployment operator must bind this new project UUID to a trusted repository, and the requirement must select its base branch before activation."));
            }
            let p = scoped_project(p, &v.repository_base_json)?;
            pre.commit().await?;
            let verified = git
                .verify_base(&p.repository_url, &p.target_ref, &input.base_sha)
                .await?;
            validate_base_proof(&input.base_sha, &verified)?;
            if b.is_some() && verified.target_sha != input.base_sha {
                return Err(error(
                    ErrorCode::RevisionConflict,
                    "Base branch advanced; review and reselect the exact tip.",
                ));
            }
            Some(verified)
        } else {
            None
        };
        let mut tx = self.store.begin_write().await?;
        // Explicit EDITOR activation delegation is not in the current deployed policy model.
        // Until such a delegation exists, only an OWNER can authorize activation.
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_activate",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if !project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        let mut requirement = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        if tx
            .requirement_archived(&requirement.project_id, &requirement.id)
            .await?
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Restore the archived requirement before activation.",
            ));
        }
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if requirement.revision != expected {
            return Err(conflict(requirement.revision));
        }
        let version = positive_integer(&input.version, "version")?;
        if version != requirement.head_version {
            return Err(error(
                ErrorCode::PlanFrozen,
                "Only the current version can be activated.",
            ));
        }
        if tx
            .external_closure(&project.id, &requirement.id, version)
            .await?
            .is_some()
        {
            return Err(error(ErrorCode::InvalidTransition,"This immutable requirement version has an external closure; create a new version to begin work."));
        }
        let previous = tx
            .latest_run(&input.project_id, &input.requirement_id, None)
            .await?;
        if previous
            .as_ref()
            .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run already exists.",
            ));
        }
        if let Some(source) = input.rerun_from.as_ref() {
            if !previous.as_ref().is_some_and(|r| &r.id == source) {
                return Err(invalid("rerun_from"));
            }
        } else if previous
            .as_ref()
            .is_some_and(|r| r.requirement_version == version)
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Explicit rerun source is required.",
            ));
        }
        if !(matches!(input.base_sha.len(), 40 | 64)
            && input
                .base_sha
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        {
            return Err(invalid("base_sha"));
        }
        let content = tx
            .version(&project.id, &requirement.id, version)
            .await?
            .ok_or_else(internal)?;
        if native_owner_required(self.identity.as_deref(), &mut tx).await?
            && content.repository_base_json.is_none()
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Select an operator-authorized repository and base branch before activation.",
            ));
        }
        if content.repository_base_json.is_some() && proof.is_none() {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Selected repository unavailable.",
            ));
        }
        let policy_record = tx
            .policy(&project.id, project.policy_version)
            .await?
            .ok_or_else(internal)?;
        let policy = policy_dto(&policy_record)?.policy;
        let criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&content.acceptance_json).map_err(|_| internal())?;
        if content.body_markdown.trim().is_empty()
            || criteria.is_empty()
            || criteria.iter().any(|c| c.text.trim().is_empty())
        {
            return Err(error(
                ErrorCode::PlanInvalid,
                "Activation requires complete content and acceptance criteria.",
            ));
        }
        let plan = input.plan.unwrap_or_else(|| PlanInput {
            delivery_key: "main".into(),
            items: vec![PlanItemInput {
                key: "main".into(),
                title: content.title.clone(),
                instructions: "Implement, validate and integrate the complete frozen requirement version and its acceptance criteria, supplied separately in the assignment.".into(),
                criterion_ids: criteria.iter().map(|c| c.id.clone()).collect(),
                depends_on: vec![],
                required_capabilities: Vec::new(),
                phase_required_capabilities: None,
                allowed_paths: policy.allowed_paths.clone(),
                resource_keys: policy.resource_policy.exclusive_keys.clone(),
            }],
        });
        validate_plan(&plan, &criteria, &policy)?;
        let ids: BTreeMap<String, String> = plan
            .items
            .iter()
            .map(|i| (i.key.clone(), new_id()))
            .collect();
        let run = RunRow {
            repository_base_json: content.repository_base_json.clone(),
            id: new_id(),
            project_id: project.id.clone(),
            requirement_id: requirement.id.clone(),
            requirement_version: version,
            policy_version: project.policy_version,
            run_no: previous
                .as_ref()
                .map_or(Some(1), |r| r.run_no.checked_add(1))
                .ok_or_else(internal)?,
            base_sha: input.base_sha,
            delivery_item_id: ids[&plan.delivery_key].clone(),
            state: "ACTIVE".into(),
            revision: 1,
            created_at_ms: context.now,
            ended_at_ms: None,
            has_execution: false,
            base_verified: proof.is_some(),
            policy_digest: policy_record.digest,
        };
        let resources: Vec<String> = policy
            .resource_policy
            .exclusive_keys
            .iter()
            .map(|key| canonical_resource(&project.id, key))
            .collect::<ControlResult<_>>()?;
        let mut items = Vec::with_capacity(plan.items.len());
        for item in plan.items {
            items.push(WorkItem {
                id: ids[&item.key].clone(),
                project_id: project.id.clone(),
                run_id: run.id.clone(),
                role: if item.key == plan.delivery_key {
                    WorkRole::Anchor
                } else {
                    WorkRole::Change
                },
                plan_key: item.key,
                title: item.title,
                instructions: item.instructions,
                criterion_ids: item.criterion_ids,
                dependency_ids: item.depends_on.iter().map(|key| ids[key].clone()).collect(),
                allowed_paths: item.allowed_paths,
                required_capabilities: item.required_capabilities,
                phase_required_capabilities: item.phase_required_capabilities,
                resource_keys: resources.clone(),
                phase: WorkPhase::Develop,
                state: WorkState::Queued,
                blocked_reason: None,
                paused_from: None,
                priority: u8::try_from(content.priority).map_err(|_| internal())?,
                attempt_counts: BTreeMap::from([
                    ("DEVELOP".into(), 0),
                    ("VALIDATE".into(), 0),
                    ("REVIEW".into(), 0),
                ]),
                candidate_sha: None,
                candidate_epoch: "0".into(),
                revision: "1".into(),
                available_at: dt(context.now)?,
                active_execution_id: None,
            });
        }
        tx.insert_run(&run, &actor.principal_id, input.rerun_from.as_deref())
            .await?;
        if let Some(proof) = proof.as_ref() {
            tx.record_run_base_proof(
                &run.project_id,
                &run.id,
                &proof.base_sha,
                &proof.target_sha,
                context.now,
            )
            .await?;
        }
        for item in &items {
            tx.insert_plan_item(item, context.now).await?;
        }
        for item in &items {
            for predecessor in &item.dependency_ids {
                tx.insert_plan_dependency(&project.id, &run.id, &item.id, predecessor)
                    .await?;
            }
        }
        requirement.revision = requirement.revision.checked_add(1).ok_or_else(internal)?;
        requirement.updated_at_ms = context.now;
        if !tx.replace_requirement_head(&requirement, expected).await? {
            return Err(conflict(expected));
        }
        let snapshot =
            requirement_result(&requirement, &content, &content, Some(&run), Some(&run))?;
        let result = ActivationResult {
            requirement: snapshot.requirement,
            run: run_dto(&run)?,
            work_items: items,
        };
        let event=context.event(&project.id,"RUN",&run.id,"REQUIREMENT_ACTIVATED",json!({"requirement_id":requirement.id,"version":version.to_string(),"policy_version":project.policy_version.to_string(),"base_sha_verification":if run.base_verified{"VERIFIED"}else{"UNVERIFIED"},"observed_target_sha":proof.as_ref().map(|p|&p.target_sha),"work_item_count":result.work_items.len()}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
