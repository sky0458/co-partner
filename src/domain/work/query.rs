use super::*;
impl WorkDomain {
    pub async fn work_item_list(
        &self,
        actor: &AuthContext,
        input: WorkItemList,
    ) -> ControlResult<ListPage<WorkItem>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let phase = input.phase.map(enum_text).transpose()?;
        let state = input.state.map(enum_text).transpose()?;
        if let Some(caps) = &input.capabilities {
            distinct_labels(caps, "capabilities")?;
        }
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "work_item_list",
            &(
                &input.project_id,
                &input.run_id,
                &input.requirement_id,
                &phase,
                &state,
                &input.eligible_only,
                &input.capabilities,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .work_page(
                &input,
                phase.as_deref(),
                state.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let profile = tx.executor_profile(&actor.principal_id).await?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let policy = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let roles = tx.roles(&project.id, &actor.principal_id).await?;
        // Keep the unfiltered cursor. An entire page can be ineligible.
        let eligible_actor =
            (input.eligible_only == Some(true)).then_some(actor.principal_id.as_str());
        let mut page_facts = tx
            .work_page_facts(&project.id, &page.items, eligible_actor)
            .await?;
        let mut items = Vec::new();
        for r in page.items {
            let required = required_for_phase(&r)?;
            if eligible_actor.is_none()
                && input
                    .capabilities
                    .as_ref()
                    .is_some_and(|c| required.iter().any(|v| !c.contains(v)))
            {
                continue;
            }
            let facts = page_facts.items.remove(&r.id).unwrap_or_default();
            if eligible_actor.is_some() {
                if !project.enabled
                    || !matches!(r.state.as_str(), "QUEUED" | "RETRY_WAIT")
                    || r.available_at_ms > Utc::now().timestamp_millis()
                {
                    continue;
                }
                let Some(prof) = profile.as_ref().filter(|p| p.enabled) else {
                    continue;
                };
                let (state, policy_row) = page_facts.runs.get(&r.run_id).ok_or_else(internal)?;
                if state != "ACTIVE"
                    || facts
                        .dependencies
                        .iter()
                        .any(|(_, sha, status)| sha.is_none() || status != "DONE")
                {
                    continue;
                }
                let frozen = policy_dto(policy_row)?.policy;
                if !phase_authorized(&roles, &r.phase, &frozen, &policy) {
                    continue;
                }
                let filter = WorkItemClaim {
                    project_id: r.project_id.clone(),
                    idempotency_key: String::new(),
                    work_item_id: Some(r.id.clone()),
                    phase: input.phase,
                    capabilities: input.capabilities.clone(),
                    lease_seconds: None,
                };
                if claim_security(
                    self.resource_manager.as_deref(),
                    &r,
                    prof,
                    &frozen,
                    &policy,
                    &filter,
                )?
                .is_none()
                {
                    continue;
                }
                if (r.phase == "REVIEW" && review_independent(&frozen, &policy)
                    || r.phase == "VALIDATE" && test_independent(&frozen, &policy))
                    && page_facts.contributions.contains(&r.id)
                    || r.phase == "VALIDATE"
                        && test_independent(&frozen, &policy)
                        && page_facts.review_approvals.contains(&r.id)
                {
                    continue;
                }
            }
            let deps = facts
                .dependencies
                .into_iter()
                .map(|(id, _, _)| id)
                .collect();
            items.push(work_dto(
                &r,
                deps,
                attempt_counts(facts.attempts)?,
                facts.live_execution,
            )?);
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn work_item_get(
        &self,
        actor: &AuthContext,
        input: WorkItemGet,
    ) -> ControlResult<WorkItemDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let w = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let details = WorkItemDetails {
            work_item: assemble_work(&mut tx, &w).await?,
            latest_execution: tx
                .latest_execution(&w.project_id, &w.id)
                .await?
                .as_ref()
                .map(execution_dto)
                .transpose()?,
            dependency_outputs: tx
                .dependency_outputs(&w.project_id, &w.run_id, &w.id)
                .await?
                .into_iter()
                .filter_map(|(id, sha, status)| {
                    if status == "DONE" {
                        sha.map(|sha| DependencyOutput {
                            work_item_id: id,
                            sha,
                        })
                    } else {
                        None
                    }
                })
                .collect(),
            findings: tx
                .open_findings(&w.project_id, &w.id)
                .await?
                .iter()
                .map(finding_dto)
                .collect::<ControlResult<_>>()?,
        };
        tx.commit().await?;
        Ok(details)
    }
}
