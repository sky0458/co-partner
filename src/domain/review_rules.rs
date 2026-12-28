use super::*;
pub(super) async fn reviewer_eligible(
    resources: Option<&TrustedResourceManager>,
    tx: &mut SqliteTransaction,
    project: &str,
    item: &WorkRow,
    frozen: &Policy,
    current: &Policy,
    reviewer: &str,
) -> ControlResult<bool> {
    let Some(profile) = tx.executor_profile(reviewer).await?.filter(|p| p.enabled) else {
        return Ok(false);
    };
    if !tx.principal(reviewer).await?.is_some_and(|p| p.enabled)
        || !tx
            .roles(project, reviewer)
            .await?
            .iter()
            .any(|r| r == "REVIEWER")
    {
        return Ok(false);
    }
    let input = WorkItemClaim {
        project_id: project.into(),
        idempotency_key: String::new(),
        work_item_id: Some(item.id.clone()),
        phase: None,
        capabilities: None,
        lease_seconds: None,
    };
    // Revalidate the *review* authorization even after the work item has advanced to delivery.
    let mut review = item.clone();
    review.phase = "REVIEW".into();
    Ok(claim_security(resources, &review, &profile, frozen, current, &input)?.is_some())
}
pub(super) fn head_matches(row: &EvidenceRow, heads: &[ProviderHeadRow]) -> bool {
    row.conclusion == "PASS"
        && heads.iter().any(|h| {
            h.conclusion == "PASS"
                && row.provider_subject.as_ref() == Some(&h.provider_subject)
                && row.provider_revision == Some(h.provider_revision)
                && row.source == h.source
                && row.kind == h.kind
                && row.check_key.as_ref() == Some(&h.check_key)
                && row.sha256 == h.sha256
        })
}
pub(super) fn severity_rank(severity: &str) -> u8 {
    match severity {
        "BLOCKER" => 0,
        "HIGH" => 1,
        "MEDIUM" => 2,
        "LOW" => 3,
        "INFO" => 4,
        _ => u8::MAX,
    }
}
pub(super) fn validate_finding(f: &FindingInput) -> ControlResult<()> {
    if f.fingerprint.len() != 64
        || !f
            .fingerprint
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid("findings.fingerprint"));
    }
    bounded_nonempty(&f.description, 8192, "findings.description")?;
    if let Some(location) = &f.location {
        bounded_nonempty(location, 2048, "findings.location")?;
        if !normalized_path(location) {
            return Err(invalid("findings.location"));
        }
    }
    if let Some(steps) = &f.reproduction {
        bounded_nonempty(steps, 8192, "findings.reproduction")?;
    }
    Ok(())
}
pub(super) fn evidence_gate(
    rows: &[EvidenceRow],
    policy: &Policy,
    authority: &[crate::manager::EvidenceProof],
    heads: &[ProviderHeadRow],
) -> ControlResult<()> {
    for required in &policy.validation.required {
        let kind = enum_text(required.kind)?;
        let current: Vec<_> = authority
            .iter()
            .filter(|p| {
                p.expectation.kind == kind
                    && p.expectation.check_key == required.check_key
                    && required.allowed_sources.contains(&p.expectation.source)
            })
            .collect();
        if current.is_empty() || current.iter().any(|p| p.expectation.conclusion != "PASS") {
            return Err(error(
                ErrorCode::EvidenceRequired,
                "The authoritative latest check result is not PASS.",
            ));
        }
        for p in current {
            let provider = format!(
                "trusted-provider-sha256:{}",
                digest(p.provider_subject.as_bytes())
            );
            if !rows.iter().any(|r| {
                r.verification == "VERIFIED"
                    && r.conclusion == "PASS"
                    && r.provider_subject.as_ref() == Some(&provider)
                    && r.provider_revision == Some(p.provider_revision)
                    && r.kind == kind
                    && r.check_key.as_ref() == Some(&required.check_key)
                    && r.source == p.expectation.source
                    && r.sha256 == p.expectation.sha256
            }) {
                return Err(error(ErrorCode::EvidenceRequired,"The authoritative latest result has not been independently verified and persisted."));
            }
        }
        // Durable observations never regress if a provider record disappears or rolls back.
        for head in heads.iter().filter(|h| {
            h.kind == kind
                && h.check_key == required.check_key
                && required.allowed_sources.contains(&h.source)
        }) {
            let latest = authority.iter().find(|p| {
                format!(
                    "trusted-provider-sha256:{}",
                    digest(p.provider_subject.as_bytes())
                ) == head.provider_subject
                    && p.expectation.source == head.source
                    && p.expectation.kind == head.kind
                    && p.expectation.check_key == head.check_key
            });
            if head.conclusion != "PASS"
                || !latest.is_some_and(|p| {
                    p.provider_revision == head.provider_revision
                        && p.expectation.conclusion == head.conclusion
                        && p.expectation.sha256 == head.sha256
                })
            {
                return Err(error(
                    ErrorCode::EvidenceRequired,
                    "Authoritative provider watermark is failed, missing, conflicting or newer.",
                ));
            }
        }
        let mut latest: BTreeMap<&str, (i64, bool)> = BTreeMap::new();
        for row in rows.iter().filter(|r| {
            r.verification == "VERIFIED"
                && r.kind == kind
                && r.check_key.as_ref() == Some(&required.check_key)
                && required.allowed_sources.contains(&r.source)
        }) {
            let subject = row.provider_subject.as_deref().ok_or_else(internal)?;
            let rev = row.provider_revision.ok_or_else(internal)?;
            let pass = row.conclusion == "PASS";
            match latest.get_mut(subject) {
                None => {
                    latest.insert(subject, (rev, pass));
                }
                Some((previous, previous_pass)) if rev > *previous => {
                    *previous = rev;
                    *previous_pass = pass;
                }
                Some((previous, previous_pass)) if rev == *previous => {
                    *previous_pass &= pass;
                }
                _ => {}
            }
        }
        if latest.is_empty() || latest.values().any(|(_, pass)| !*pass) {
            return Err(error(
                ErrorCode::EvidenceRequired,
                "Latest independently verified checks do not satisfy the frozen policy.",
            ));
        }
    }
    Ok(())
}
pub(super) async fn refresh_authority(
    store: &dyn ControlStore,
    evidence_manager: Option<&dyn TrustedEvidence>,
    actor: &AuthContext,
    project: &ProjectRow,
    item: &WorkRow,
    policy: &Policy,
) -> ControlResult<Vec<crate::manager::EvidenceProof>> {
    let manager = evidence_manager.ok_or_else(|| {
        error(
            ErrorCode::EvidenceUnverified,
            "Trusted provider latest-state manager required.",
        )
    })?;
    let sha = item
        .candidate_sha
        .as_ref()
        .ok_or_else(|| invalid("candidate_sha"))?;
    let mut scopes = Vec::new();
    for check in &policy.validation.required {
        for source in &check.allowed_sources {
            scopes.push(crate::manager::EvidenceScope {
                repository_url: project.repository_url.clone(),
                project_id: project.id.clone(),
                work_item_id: item.id.clone(),
                candidate_sha: sha.clone(),
                candidate_epoch: item.candidate_epoch,
                kind: enum_text(check.kind)?,
                source: source.clone(),
                check_key: check.check_key.clone(),
            });
        }
    }
    if scopes.len() > 1000 {
        return Err(limit("validation.required"));
    }
    let mut read = store.begin_read().await?;
    let source = read
        .candidate_source(&project.id, &item.id, item.candidate_epoch)
        .await?
        .ok_or_else(internal)?;
    read.commit().await?;
    if source.sha != *sha {
        return Err(error(
            ErrorCode::CandidateMismatch,
            "Candidate source changed.",
        ));
    }
    let fresh = crate::manager::CandidateFreshness {
        created_at_ms: source.created_at_ms,
        work_ref: source.work_ref,
    };
    let observations = manager.latest_fresh(&scopes, &fresh).await?;
    let mut seen = BTreeSet::new();
    for proof in &observations {
        let scope = crate::manager::EvidenceScope::from(&proof.expectation);
        if !scopes.contains(&scope)
            || !seen.insert(scope)
            || proof.provider_revision <= 0
            || proof.provider_subject.is_empty()
            || proof.provider_subject.len() > 4096
        {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Latest provider response does not match requested checks.",
            ));
        }
    }
    // Persist observed latest facts independently before the requested transition.
    // A rejected gate still retains a newly observed FAIL or conflict across restart.
    let mut tx = store.begin_write().await?;
    authorize(&mut tx, actor, &project.id, &[]).await?;
    let current = tx
        .work_row(&project.id, &item.id)
        .await?
        .ok_or_else(not_found)?;
    if current.candidate_epoch != item.candidate_epoch
        || current.candidate_sha != item.candidate_sha
    {
        return Err(error(
            ErrorCode::CandidateMismatch,
            "Candidate changed during provider refresh.",
        ));
    }
    let now = Utc::now().timestamp_millis();
    for proof in &observations {
        let e = &proof.expectation;
        let head = ProviderHeadRow {
            project_id: project.id.clone(),
            work_item_id: item.id.clone(),
            candidate_epoch: item.candidate_epoch,
            candidate_sha: e.candidate_sha.clone(),
            kind: e.kind.clone(),
            source: e.source.clone(),
            check_key: e.check_key.clone(),
            provider_subject: format!(
                "trusted-provider-sha256:{}",
                digest(proof.provider_subject.as_bytes())
            ),
            provider_revision: proof.provider_revision,
            conclusion: e.conclusion.clone(),
            sha256: e.sha256.clone(),
            verified_at_ms: now,
        };
        if tx.observe_provider_head(&head).await? {
            tx.insert_event(&EventRow{project_id:Some(project.id.clone()),aggregate_type:"WORK_ITEM".into(),aggregate_id:item.id.clone(),event_type:"PROVIDER_HEAD_OBSERVED".into(),actor_id:actor.principal_id.clone(),request_id:actor.request_id.clone(),payload:json!({"provider_subject":head.provider_subject,"revision":head.provider_revision.to_string(),"conclusion":head.conclusion}),occurred_at_ms:now}).await?;
        }
    }
    tx.commit().await?;
    Ok(observations)
}
