use super::*;
impl EvidenceDomain {
    /// Report evidence as REPORTED only; a client cannot grant itself a verified result.
    pub async fn evidence_add(
        &self,
        actor: &AuthContext,
        input: EvidenceAdd,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut tx, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_add",
            &input.idempotency_key,
            &input,
        )?;
        let execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut tx, actor, &execution).await?;
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now {
            expire_live_execution(&mut tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(ErrorCode::LeaseExpired, "Execution expired."));
        }
        let item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        if positive_integer(&input.fence, "fence")? != execution.fence
            || item.fence_seq != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
        }
        let run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED") || item.state != "RUNNING" {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current run is not valid.",
            ));
        }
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
        let resources = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !claim_security(
                self.resource_manager.as_deref(),
                &item,
                &profile,
                &frozen,
                &current,
                &check_input,
            )?
            .as_ref()
            .is_some_and(|keys| keys.iter().all(|k| resources.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current authorization changed.",
            ));
        }
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if execution.phase == "DEVELOP" && input.kind != EvidenceKind::Log {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Only logs can precede development candidate settlement.",
            ));
        }
        if execution.candidate_epoch > 0 && execution.candidate_sha != item.candidate_sha {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Execution candidate is no longer current.",
            ));
        }
        if input
            .candidate_sha
            .as_ref()
            .is_some_and(|sha| Some(sha) != execution.candidate_sha.as_ref())
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Evidence candidate mismatch.",
            ));
        }
        if input.kind != EvidenceKind::Log
            && (execution.candidate_sha.is_none() || input.check_key.is_none())
        {
            return Err(invalid("check_key"));
        }
        if input.kind == EvidenceKind::Log {
            if input.source != "local-log" || input.check_key.is_some() {
                return Err(invalid("source"));
            }
        } else {
            let allowed = frozen.validation.required.iter().any(|c| {
                Some(&c.check_key) == input.check_key.as_ref()
                    && c.kind == input.kind
                    && c.allowed_sources.contains(&input.source)
            });
            if !allowed {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Evidence source is not in the frozen validation policy.",
                ));
            }
        }
        if input.sha256.as_ref().is_some_and(|sha| {
            sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Err(invalid("sha256"));
        }
        let metadata = input.metadata.as_ref().map(canonical).transpose()?;
        if metadata.as_ref().is_some_and(|s| s.len() > 16384)
            || input.metadata.as_ref().is_some_and(|v| !v.is_object())
        {
            return Err(limit("metadata"));
        }
        let mut safe = json!({});
        if let Some(meta) = metadata {
            safe["reported_metadata_sha256"] = Value::String(digest(meta.as_bytes()));
        }
        if let Some(uri) = &input.uri {
            bounded_nonempty(uri, 4096, "uri")?;
            safe["reported_uri_sha256"] = Value::String(digest(uri.as_bytes()));
        }
        let external_ref = input
            .external_ref
            .as_ref()
            .map(|r| format!("unverified-sha256:{}", digest(r.as_bytes())));
        let row = EvidenceRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id,
            execution_id: Some(execution.id),
            candidate_epoch: execution.candidate_epoch,
            candidate_sha: execution.candidate_sha,
            kind: enum_text(input.kind)?,
            source: input.source,
            check_key: input.check_key,
            external_ref,
            uri: None,
            sha256: input.sha256,
            conclusion: enum_text(input.conclusion)?,
            metadata_json: canonical(&safe)?,
            verification: "REPORTED".into(),
            source_check_ref: None,
            provider_subject: None,
            provider_revision: None,
            verified_by: None,
            verified_at_ms: None,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        tx.insert_evidence(&row).await?;
        let result = evidence_dto(&row)?;
        let event=context.event(&project.id,"EVIDENCE",&row.id,"EVIDENCE_REPORTED",json!({"work_item_id":row.work_item_id,"kind":row.kind,"candidate_sha":row.candidate_sha,"verification":"REPORTED"}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
