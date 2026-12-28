use super::*;
impl RequirementDomain {
    /// Create a draft and its immutable first content version.
    pub async fn requirement_create(
        &self,
        actor: &AuthContext,
        input: RequirementCreate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            CREATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if let Some(reference) = &input.external_ref {
            bounded_nonempty(reference, 512, "external_ref")?;
        }
        let mut content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            input.priority.unwrap_or(50),
        )?;
        let base = if input.repository_base.is_none()
            && self
                .git
                .as_ref()
                .is_some_and(|g| g.manages_project(&input.project_id))
        {
            let pr = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
            Some(RepositoryBase {
                repository_url: pr.repository_url,
                base_ref: pr.target_ref,
            })
        } else {
            input.repository_base
        };
        content.base = self.validate_repository_base(&input.project_id, base)?;
        let row = RequirementRow {
            id: new_id(),
            project_id: input.project_id.clone(),
            external_ref: input.external_ref,
            head_version: 1,
            revision: 1,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
            updated_at_ms: context.now,
        };
        let version = content.record(&row, 1, &actor.principal_id, context.now)?;
        let result = requirement_result(&row, &version, &version, None, None)?;
        tx.insert_requirement(&row).await?;
        tx.insert_version(&version).await?;
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_CREATED",
            json!({"version":"1","revision":"1"}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Atomically CAS the head and append a new version, provided no run is nonterminal.
    pub async fn requirement_update(
        &self,
        actor: &AuthContext,
        input: RequirementUpdate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            UPDATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        if tx.requirement_archived(&row.project_id, &row.id).await? {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Restore the archived requirement before editing.",
            ));
        }
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if tx
            .latest_run(&row.project_id, &row.id, None)
            .await?
            .is_some_and(|run| matches!(run.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run freezes this requirement.",
            ));
        }
        let prior = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let old_criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&prior.acceptance_json).map_err(|_| internal())?;
        stable_criteria(&old_criteria, &input.acceptance_criteria)?;
        let priority = input
            .priority
            .unwrap_or(u8::try_from(prior.priority).map_err(|_| internal())?);
        let mut content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            priority,
        )?;
        content.base = self.validate_repository_base(
            &input.project_id,
            input
                .repository_base
                .or(decode_repo(&prior.repository_base_json)?),
        )?;
        row.head_version = row.head_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let version = content.record(&row, row.head_version, &actor.principal_id, context.now)?;
        tx.insert_version(&version).await?;
        if !tx.replace_requirement_head(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = requirement_result(&row, &version, &version, None, None)?;
        // Avoid copying arbitrary user-written reason/description into audit event payload.
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_UPDATED",
            json!({"version":row.head_version.to_string(),"revision":row.revision.to_string()}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
