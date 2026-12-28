use super::*;
impl ProjectDomain {
    /// Register or revise a preprovisioned executor. Global admin cannot grant themselves project roles.
    pub async fn executor_register(
        &self,
        actor: &AuthContext,
        input: ExecutorRegister,
    ) -> ControlResult<ApiSuccess<PrincipalProfile>> {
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
                "Global executor registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            None,
            "co_partner_executor_register",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| {
                p.enabled
                    && if p.kind == "HUMAN" {
                        input.engine == HUMAN_REVIEW
                            && p.id != actor.principal_id
                            && input.model_label.is_none()
                    } else {
                        p.kind == "EXECUTOR" && input.engine != HUMAN_REVIEW
                    }
            })
            .ok_or_else(|| invalid("principal_id"))?;
        bounded_nonempty(&input.engine, 256, "engine")?;
        if let Some(label) = &input.model_label {
            bounded_nonempty(label, 256, "model_label")?;
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        if input.capabilities.len() > 100 {
            return Err(limit("capabilities"));
        }
        distinct_labels(&input.capabilities, "capabilities")?;
        let before = tx.executor_profile(&input.principal_id).await?;
        let expected = input
            .expected_revision
            .as_deref()
            .map(|r| positive_integer(r, "expected_revision"))
            .transpose()?;
        let revision = match (&before, expected) {
            (None, None) => 1,
            (None, Some(_)) => return Err(not_found()),
            (Some(prior), Some(r)) if prior.revision == r => {
                r.checked_add(1).ok_or_else(internal)?
            }
            (Some(prior), _) => return Err(conflict(prior.revision)),
        };
        let mut capabilities = input.capabilities.clone();
        capabilities.sort();
        let row = ExecutorProfileRow {
            principal_id: principal.id.clone(),
            engine: input.engine,
            model_label: input.model_label,
            capabilities_json: canonical(&capabilities)?,
            enabled: input.enabled,
            revision,
            updated_at_ms: context.now,
        };
        if let Some(prior) = before {
            // Security-profile changes revoke all potentially affected live attempts,
            // conservatively retaining resource reservations until independent reconciliation.
            if !row.enabled
                || prior.engine != row.engine
                || prior.capabilities_json != row.capabilities_json
            {
                let executions = tx.live_executions(Some(&principal.id), None).await?;
                revoke_executions(&mut tx, &context, executions).await?;
                invalidate_manual_authorizations(&mut tx, &context, None, Some(&principal.id))
                    .await?;
            }
            if !tx.replace_executor_profile(&row, prior.revision).await? {
                return Err(conflict(prior.revision));
            }
        } else {
            tx.insert_executor_profile(&row).await?;
        }
        let result = PrincipalProfile {
            principal_id: principal.id.clone(),
            kind: principal.kind,
            display_name: principal.display_name,
            engine: Some(row.engine),
            model_label: row.model_label,
            capabilities,
            enabled: row.enabled,
            revision: row.revision.to_string(),
        };
        let mut event=context.event("","PRINCIPAL",&principal.id,"EXECUTOR_PROFILE_CHANGED",json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        event.project_id = None;
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Replace one project's member roles; safely revoke affected in-flight authorization.
    pub async fn project_member_set(
        &self,
        actor: &AuthContext,
        input: ProjectMemberSet,
    ) -> ControlResult<ApiSuccess<MembershipResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_member_set",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if project.revision != expected {
            return Err(conflict(project.revision));
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| p.enabled || !input.enabled)
            .ok_or_else(|| invalid("principal_id"))?;
        let requested: BTreeSet<String> = input
            .roles
            .iter()
            .map(|r| role_name(*r).to_owned())
            .collect();
        if requested.len() != input.roles.len() || input.enabled && requested.is_empty() {
            return Err(invalid("roles"));
        }
        let strict = native_owner_required(self.identity.as_deref(), &mut tx).await?;
        let can_login =
            principal.enabled && (!strict || tx.native_login_active(&principal.id).await?);
        if input.enabled
            && requested.contains("OWNER")
            && (principal.kind != "HUMAN" || (strict && !can_login))
        {
            return Err(invalid("roles"));
        }
        let old: BTreeSet<String> = tx
            .roles(&project.id, &principal.id)
            .await?
            .into_iter()
            .collect();
        let new = if input.enabled {
            requested
        } else {
            BTreeSet::new()
        };
        if can_login
            && old.contains("OWNER")
            && !new.contains("OWNER")
            && if strict {
                tx.count_enabled_native_owners(&project.id).await?
            } else {
                tx.count_enabled_owners(&project.id).await?
            } <= 1
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "The last enabled OWNER cannot be removed.",
            ));
        }
        let removed: Vec<_> = old.difference(&new).cloned().collect();
        let added: Vec<_> = new.difference(&old).cloned().collect();
        let live = tx
            .live_executions(Some(&principal.id), Some(&project.id))
            .await?;
        let mut affected = Vec::new();
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let new_roles: Vec<_> = new.iter().cloned().collect();
        for e in live {
            let item = tx
                .work_row(&project.id, &e.work_item_id)
                .await?
                .ok_or_else(internal)?;
            let run = tx
                .run_by_id(&project.id, &item.run_id)
                .await?
                .ok_or_else(internal)?;
            let frozen = policy_dto(
                &tx.policy(&project.id, run.policy_version)
                    .await?
                    .ok_or_else(internal)?,
            )?
            .policy;
            if !phase_authorized(&new_roles, &e.phase, &frozen, &current) {
                affected.push(e);
            }
        }
        revoke_executions(&mut tx, &context, affected).await?;
        tx.set_member_roles(&project.id, &principal.id, &removed, &added, context.now)
            .await?;
        if !removed.is_empty() && principal.kind == "HUMAN" {
            tx.revoke_web_sessions(
                &principal.id,
                &actor.principal_id,
                "WEB_PROJECT_PERMISSION_REVOKED",
                context.now / 1000,
            )
            .await?;
        }
        if removed.iter().any(|r| {
            matches!(
                r.as_str(),
                "OWNER" | "DEVELOPER" | "VALIDATOR" | "REVIEWER" | "VERIFIER"
            )
        }) {
            invalidate_manual_authorizations(
                &mut tx,
                &context,
                Some(&project.id),
                Some(&principal.id),
            )
            .await?;
        }
        if !removed.is_empty() {
            super::workflow_refresh::refresh_undelivered(
                self.resource_manager.as_deref(),
                &mut tx,
                &context,
                &project.id,
                &current,
            )
            .await?;
        }
        project.revision = project.revision.checked_add(1).ok_or_else(internal)?;
        project.updated_at_ms = context.now;
        if !tx.replace_project_state(&project, expected).await? {
            return Err(conflict(expected));
        }
        let result = MembershipResult {
            project: project_dto(&project)?,
            membership: Membership {
                principal_id: principal.id.clone(),
                roles: new
                    .iter()
                    .map(|r| role_dto(r))
                    .collect::<ControlResult<_>>()?,
                enabled: input.enabled,
            },
        };
        let event=context.event(&project.id,"PROJECT",&project.id,"PROJECT_MEMBERSHIP_CHANGED",json!({"principal_id":principal.id,"roles":new,"enabled":input.enabled,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
