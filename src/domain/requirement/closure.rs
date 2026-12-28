//! External results are human-attested facts, never simulated platform executions.
use super::*;

fn validate_pointers(refs: &[RequirementReference]) -> ControlResult<()> {
    if refs.is_empty() || refs.len() > 20 {
        return Err(invalid("evidence_refs"));
    }
    let mut seen = BTreeSet::new();
    for r in refs {
        bounded_nonempty(&r.label, 512, "evidence_refs.label")?;
        bounded_nonempty(&r.uri, 2048, "evidence_refs.uri")?;
        let u = url::Url::parse(&r.uri).map_err(|_| invalid("evidence_refs.uri"))?;
        // Links are exact source pointers, never fetched, and do not carry URL credentials.
        if u.scheme() != "https"
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || !seen.insert(u.to_string())
        {
            return Err(invalid("evidence_refs.uri"));
        }
        if r.sha256.as_ref().is_some_and(|s| {
            s.len() != 64
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Err(invalid("evidence_refs.sha256"));
        }
    }
    if canonical(&refs)?.len() > 65536 {
        return Err(limit("evidence_refs"));
    }
    Ok(())
}

impl RequirementDomain {
    /// Atomically record an explicitly confirmed Owner conclusion, only for a DRAFT
    /// or a completely unexecuted READY plan. Keep the closed Run truthfully CANCELLED.
    pub async fn requirement_close_external(
        &self,
        actor: &AuthContext,
        input: RequirementCloseExternal,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        if !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "External closure requires the actual human Owner.",
            ));
        }
        key(&input.idempotency_key)?;
        let cx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_close_external",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        if !canonical_uuid(&input.requirement_id) {
            return Err(not_found());
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        validate_pointers(&input.evidence_refs)?;
        let occurred_at_ms = input
            .occurred_at
            .as_deref()
            .map(|s| {
                bounded_nonempty(s, 64, "occurred_at")?;
                DateTime::parse_from_rfc3339(s)
                    .map(|d| d.timestamp_millis())
                    .map_err(|_| invalid("occurred_at"))
            })
            .transpose()?;
        if occurred_at_ms.is_some_and(|t| t < 0 || t > cx.now) {
            return Err(invalid("occurred_at"));
        }
        let mut requirement = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let version = positive_integer(&input.expected_version, "expected_version")?;
        if expected != requirement.revision || version != requirement.head_version {
            return Err(conflict(requirement.revision));
        }
        let head = tx
            .version(&input.project_id, &requirement.id, version)
            .await?
            .ok_or_else(internal)?;
        let previous = tx
            .latest_run(&input.project_id, &requirement.id, Some(version))
            .await?;
        let closed = tx
            .external_closure(&input.project_id, &requirement.id, version)
            .await?
            .is_some();
        let target=external_closure_target(&mut tx,&requirement,previous.as_ref(),closed).await?
            .ok_or_else(||error(ErrorCode::InvalidTransition,"Only an unclosed, unarchived DRAFT or completely unexecuted READY plan can receive external closure."))?;
        let closure_id = new_id();
        let cancelled = match target {
            ExternalClosureTarget::Draft => {
                if input.expected_run_revision.is_some() {
                    return Err(invalid("expected_run_revision"));
                }
                None
            }
            ExternalClosureTarget::Ready { mut run, mut items } => {
                let supplied = input
                    .expected_run_revision
                    .as_deref()
                    .ok_or_else(|| invalid("expected_run_revision"))?;
                let before = positive_integer(supplied, "expected_run_revision")?;
                if before != run.revision {
                    return Err(conflict(run.revision));
                }
                for w in &mut items {
                    cancel_work(&mut tx, &cx, w).await?;
                }
                run.state = "CANCELLED".into();
                run.revision = run.revision.checked_add(1).ok_or_else(internal)?;
                run.ended_at_ms = Some(cx.now);
                if !tx.set_run_control(&run, before, cx.now).await? {
                    return Err(conflict(before));
                }
                tx.insert_event(&cx.event(&requirement.project_id,"RUN",&run.id,"RUN_CANCELLED_FOR_EXTERNAL_CLOSURE",
                    json!({"closure_id":closure_id,"requirement_version":version.to_string(),"state":"CANCELLED"}))).await?;
                Some(*run)
            }
        };
        let closure = ExternalClosureRow {
            id: closure_id,
            project_id: requirement.project_id.clone(),
            requirement_id: requirement.id.clone(),
            requirement_version: version,
            disposition: enum_text(input.disposition)?,
            reason: input.reason.clone(),
            evidence_refs_json: canonical(&input.evidence_refs)?,
            occurred_at_ms,
            recorded_at_ms: cx.now,
            recorded_by: actor.principal_id.clone(),
            cancelled_run_id: cancelled.as_ref().map(|r| r.id.clone()),
        };
        tx.insert_external_closure(&closure).await?;
        requirement.revision = requirement.revision.checked_add(1).ok_or_else(internal)?;
        requirement.updated_at_ms = cx.now;
        if !tx.replace_requirement_head(&requirement, expected).await? {
            return Err(conflict(expected));
        }
        let result = requirement_result_with_closure(
            &requirement,
            &head,
            &head,
            cancelled.as_ref(),
            cancelled.as_ref(),
            Some(derived(&closure.disposition, false)?),
            Some(&closure),
        )?;
        let event=cx.event(&requirement.project_id,"REQUIREMENT",&requirement.id,"REQUIREMENT_EXTERNAL_CLOSURE_RECORDED",
            json!({"closure_id":closure.id,"version":version.to_string(),"revision":requirement.revision.to_string(),
                "disposition":closure.disposition,"cancelled_run_id":closure.cancelled_run_id,"evidence_refs_count":input.evidence_refs.len(),
                "reason":audit_reason(&input.reason)}));
        let response = cx.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
