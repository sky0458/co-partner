use super::*;
impl ProjectDomain {
    /// Register a new project, policy v1 and its owner atomically.
    pub async fn project_register(
        &self,
        actor: &AuthContext,
        input: ProjectRegister,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut tx, actor).await?;
        if !current_global_admin(self.identity.as_deref(), &mut tx, actor).await?
            || !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global project registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(actor, None, REGISTER, &input.idempotency_key, &input)?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let owner = tx
            .principal(&input.owner_principal_id)
            .await?
            .filter(|p| p.enabled && p.kind == "HUMAN")
            .ok_or_else(|| {
                error(
                    ErrorCode::InvalidArgument,
                    "The project owner must be an enabled preprovisioned human.",
                )
            })?;
        if native_owner_required(self.identity.as_deref(), &mut tx).await? {
            if !tx.native_login_active(&owner.id).await? {
                return Err(invalid("owner_principal_id"));
            }
            if self
                .git
                .as_ref()
                .is_none_or(|g| !g.trusted_repositories().contains(&input.repository_url))
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Select a repository already registered by the deployment operator.",
                ));
            }
        }
        if !canonical_uuid(&owner.id) {
            return Err(invalid("owner_principal_id"));
        }
        let result = register_project_rows(&mut tx, actor, &input, new_id(), context.now).await?;
        let row = &result.project;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_REGISTERED",
            json!({"policy_version":"1"}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Return a project only to its presently authorized members, even for a global administrator.
    pub async fn project_get(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<ProjectDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, project, &[]).await?;
        let row = tx.project(project).await?.ok_or_else(not_found)?;
        let policy = tx
            .policy(project, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let facts = tx.summary(project).await?;
        let result = ProjectDetails {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
            status_summary: summary_dto(facts)?,
        };
        tx.commit().await?;
        Ok(result)
    }

    /// Append a policy version; only an explicit, checked migration can advance one frozen run.
    pub async fn project_policy_update(
        &self,
        actor: &AuthContext,
        input: ProjectPolicyUpdate,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_policy_update",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        let next = new_workflow_policy(&input.policy);
        validate_policy(&next)?;
        let previous = tx
            .policy(&row.id, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let old = policy_dto(&previous)?.policy;
        let migration = if let Some(request) = input.migrate_run.as_ref() {
            Some(super::workflow_migration::prepare(&mut tx, &row, &next, request).await?)
        } else {
            None
        };
        // A frozen quality policy is immutable, but removal of currently allowed security
        // scope cannot remain effective on a live attempt. Conservatively revoke when
        // an engine/capability/path rule is removed or the required resource set changes.
        if old
            .allowed_engines
            .iter()
            .any(|v| !next.allowed_engines.contains(v))
            || old
                .allowed_capabilities
                .iter()
                .any(|v| !next.allowed_capabilities.contains(v))
            || old
                .allowed_paths
                .iter()
                .any(|v| !next.allowed_paths.contains(v))
            || old.resource_policy != next.resource_policy
            || (!old.review.independent && next.review.independent)
            || (!old.workflow.as_ref().is_some_and(|w| w.independent_test)
                && next.workflow.as_ref().is_some_and(|w| w.independent_test))
        {
            let live = tx.live_executions(None, Some(&row.id)).await?;
            revoke_executions(&mut tx, &context, live).await?;
        }
        if old != next {
            invalidate_manual_authorizations(&mut tx, &context, Some(&row.id), None).await?;
        }
        let policy_json = canonical(&next)?;
        row.policy_version = row.policy_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let policy = PolicyRow {
            project_id: row.id.clone(),
            version: row.policy_version,
            digest: digest(policy_json.as_bytes()),
            policy_json,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        tx.insert_policy(&policy).await?;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        if let Some(migration) = migration {
            super::workflow_migration::apply(&mut tx, &context, &policy, migration).await?;
        }
        // The current independent policy also applies to undelivered anchors.
        // Reopen only when a previously real result no longer satisfies it.
        super::workflow_refresh::refresh_undelivered(
            self.resource_manager.as_deref(),
            &mut tx,
            &context,
            &row.id,
            &next,
        )
        .await?;
        let result = ProjectResult {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
        };
        let event=context.event(&row.id,"PROJECT",&row.id,"PROJECT_POLICY_UPDATED",json!({"policy_version":row.policy_version.to_string(),"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    pub async fn web_project_rename(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::ProjectRename,
    ) -> ControlResult<ApiSuccess<Project>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.name, 1024, "name")?;
        let cx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "web_project_rename",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut p = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if p.revision != expected
            || !tx
                .web_project_rename(&p.id, &input.name, expected, cx.now)
                .await?
        {
            return Err(conflict(p.revision));
        }
        p.name = input.name;
        p.revision += 1;
        p.updated_at_ms = cx.now;
        let result = project_dto(&p)?;
        let event = cx.event(
            &p.id,
            "PROJECT",
            &p.id,
            "PROJECT_RENAMED",
            json!({"revision":p.revision.to_string()}),
        );
        let response = cx.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
