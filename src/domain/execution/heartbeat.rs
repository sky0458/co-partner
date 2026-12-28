use super::*;
impl ExecutionDomain {
    /// Renew an existing exact-owner lease; expired/revoked leases never resurrect.
    pub async fn execution_heartbeat(
        &self,
        actor: &AuthContext,
        input: ExecutionHeartbeat,
    ) -> ControlResult<ApiSuccess<Execution>> {
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut tx, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_heartbeat",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        if execution.principal_id != actor.principal_id {
            return Err(not_found());
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING")
            || execution.reconciliation_state == "PENDING"
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution lease is no longer valid.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now || execution.hard_deadline_ms <= context.now
        {
            expire_live_execution(&mut tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::LeaseExpired,
                "The execution lease expired; reconciliation is required.",
            ));
        }
        let fence = positive_integer(&input.fence, "fence")?;
        let item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        if fence != execution.fence || fence != item.fence_seq {
            return Err(error(
                ErrorCode::StaleFence,
                "Fence no longer matches the active execution.",
            ));
        }
        if item.state != "RUNNING" {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Work item is not running.",
            ));
        }
        let roles = tx.roles(&input.project_id, &actor.principal_id).await?;
        let role = match execution.phase.as_str() {
            "DEVELOP" => "DEVELOPER",
            "VALIDATE" => "VALIDATOR",
            "REVIEW" => "REVIEWER",
            _ => return Err(internal()),
        };
        let run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let frozen = policy_dto(
            &tx.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen,
            &current,
            &check_input,
        )?;
        let reservations = tx.active_resources(&project.id, &execution.id).await?;
        let security_ok = roles.iter().any(|r| r == role)
            && matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            && required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| reservations.contains(k)))
            && execution.engine.as_ref() == Some(&profile.engine);
        if !security_ok {
            revoke_executions(
                &mut tx,
                &context,
                vec![LiveExecutionRow {
                    id: execution.id.clone(),
                    project_id: execution.project_id.clone(),
                    work_item_id: execution.work_item_id.clone(),
                    phase: execution.phase.clone(),
                }],
            )
            .await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current security authorization changed; reconciliation is required.",
            ));
        }
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let seq = positive_integer(&input.heartbeat_seq, "heartbeat_seq")?;
        if seq <= execution.heartbeat_seq {
            return Err(error(
                ErrorCode::HeartbeatSequenceConflict,
                "Heartbeat sequence must increase strictly.",
            ));
        }
        if let Some(summary) = &input.progress_summary {
            bounded_nonempty(summary, 4096, "progress_summary")?;
        }
        let previous = execution.heartbeat_seq;
        let duration = execution
            .lease_duration_ms
            .min(i64::from(current.lease.max_seconds) * 1000);
        execution.heartbeat_seq = seq;
        execution.last_heartbeat_at_ms = Some(context.now);
        execution.state = "RUNNING".into();
        execution.lease_expires_at_ms = execution.lease_expires_at_ms.max(
            context
                .now
                .checked_add(duration)
                .ok_or_else(internal)?
                .min(execution.hard_deadline_ms),
        );
        if !tx.renew_execution(&execution, previous).await? {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution changed before heartbeat.",
            ));
        }
        let result = execution_dto(&execution)?;
        let event=context.event(&project.id,"EXECUTION",&execution.id,"LEASE_RENEWED",json!({"fence":input.fence,"heartbeat_seq":input.heartbeat_seq,"lease_expires_at":result.lease_expires_at}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
