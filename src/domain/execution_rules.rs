use super::*;
pub(super) async fn assemble_work(
    tx: &mut SqliteTransaction,
    w: &WorkRow,
) -> ControlResult<WorkItem> {
    let deps = tx
        .dependency_outputs(&w.project_id, &w.run_id, &w.id)
        .await?
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let counts = attempt_counts(tx.attempt_facts(&w.project_id, &w.id).await?)?;
    let active = tx
        .live_executions(None, Some(&w.project_id))
        .await?
        .into_iter()
        .find(|e| e.work_item_id == w.id)
        .map(|e| e.id);
    work_dto(w, deps, counts, active)
}
pub(super) async fn cancel_work(
    tx: &mut SqliteTransaction,
    context: &WriteContext<'_>,
    w: &mut WorkRow,
) -> ControlResult<()> {
    let expected = w.revision;
    w.state = "CANCELLED".into();
    w.paused_from = None;
    w.block_reason = Some("CANCELLED_BY_OWNER".into());
    w.revision += 1;
    w.fence_seq += 1;
    if !tx
        .set_work_control(w, expected, context.now, Some(context.now))
        .await?
    {
        return Err(conflict(expected));
    }
    tx.cancel_item_decisions(&w.project_id, &w.id, context.now)
        .await?;
    tx.insert_event(&context.event(
        &w.project_id,
        "WORK_ITEM",
        &w.id,
        "WORK_ITEM_CANCELLED",
        json!({"state":w.state}),
    ))
    .await?;
    Ok(())
}
pub(super) fn attempt_counts(
    facts: Vec<(String, String, i64)>,
) -> ControlResult<BTreeMap<String, u64>> {
    let mut counts = BTreeMap::from([
        ("DEVELOP".into(), 0_u64),
        ("VALIDATE".into(), 0),
        ("REVIEW".into(), 0),
    ]);
    for (phase, _, n) in facts {
        *counts.entry(phase).or_default() += u64::try_from(n).map_err(|_| internal())?;
    }
    Ok(counts)
}
pub(super) fn enum_text<T: Serialize>(value: T) -> ControlResult<String> {
    serde_json::to_value(value)
        .map_err(|_| internal())?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(internal)
}
pub(super) async fn attempt_budget_exhausted(
    tx: &mut SqliteTransaction,
    item: &WorkRow,
    frozen: &Policy,
    current: &Policy,
) -> ControlResult<bool> {
    let facts = tx.attempt_facts(&item.project_id, &item.id).await?;
    let mut phase = 0i64;
    let mut failures = 0i64;
    for (p, state, n) in facts {
        if p == item.phase {
            phase = phase.checked_add(n).ok_or_else(internal)?;
        }
        if matches!(state.as_str(), "FAILED" | "ABORTED" | "EXPIRED" | "REVOKED") {
            failures = failures.checked_add(n).ok_or_else(internal)?;
        }
    }
    Ok(phase
        >= i64::from(
            frozen
                .max_attempts_per_phase
                .min(current.max_attempts_per_phase),
        )
        || failures
            >= i64::from(
                frozen
                    .max_failed_attempts_per_item
                    .min(current.max_failed_attempts_per_item),
            ))
}
pub(super) fn retry_delay(
    frozen: &RetryPolicy,
    current: &RetryPolicy,
    attempt: i64,
    execution_id: &str,
) -> Option<i64> {
    let base = i64::from(frozen.base_seconds.max(current.base_seconds)) * 1000;
    let cap = i64::from(frozen.max_seconds.min(current.max_seconds)) * 1000;
    if base > cap {
        return None;
    }
    let exponent = attempt.saturating_sub(1).clamp(0, 20) as u32;
    let scaled = base.saturating_mul(1_i64 << exponent).min(cap);
    let random = Sha256::digest(execution_id.as_bytes());
    let jitter = i64::from(u16::from_be_bytes([random[0], random[1]])) % (scaled / 5 + 1);
    Some(scaled.saturating_add(jitter).min(cap))
}
pub(super) fn safe_execution_summary(summary: &str) -> String {
    let safe = audit_reason(summary);
    // Unknown arbitrary strings may themselves be naked credentials. Store no raw
    // substrings; keep only predefined safe summaries and a normalized digest.
    format!(
        "{} [reason-sha256:{}]",
        safe["summary"].as_str().unwrap_or("redacted"),
        safe["reason_sha256"].as_str().unwrap_or("unavailable")
    )
}
pub(super) async fn expire_live_execution(
    tx: &mut SqliteTransaction,
    context: &WriteContext<'_>,
    execution: &ExecutionRow,
) -> ControlResult<()> {
    if !tx
        .mark_execution_expired(&execution.project_id, &execution.id, context.now)
        .await?
        || !tx
            .mark_item_reconciliation_blocked(
                &execution.project_id,
                &execution.work_item_id,
                context.now,
            )
            .await?
    {
        return Err(internal());
    }
    tx.insert_event(&context.event(
        &execution.project_id,
        "EXECUTION",
        &execution.id,
        "LEASE_EXPIRED",
        json!({"work_item_id":execution.work_item_id,"reconciliation":"PENDING"}),
    ))
    .await
}
pub(super) fn validate_candidate_paths(
    item: &WorkRow,
    current: &Policy,
    proof: &crate::manager::CandidateProof,
) -> ControlResult<()> {
    let allowed: Vec<String> =
        serde_json::from_str(&item.allowed_paths_json).map_err(|_| internal())?;
    if proof.dependency_shas.is_empty() && !proof.inherited_paths.is_empty()
        || proof
            .inherited_paths
            .iter()
            .any(|p| !proof.changed_paths.contains(p))
        || proof.changed_paths.iter().any(|p| {
            !normalized_path(p)
                || (!proof.inherited_paths.contains(p)
                    && !allowed.iter().any(|a| path_within(p, a)))
                || !current.allowed_paths.iter().any(|a| path_within(p, a))
        })
    {
        return Err(error(
            ErrorCode::CandidateMismatch,
            "Candidate changes paths outside the authorized scope.",
        ));
    }
    Ok(())
}
pub(super) fn validate_base_proof(
    expected: &str,
    proof: &crate::manager::BaseProof,
) -> ControlResult<()> {
    if expected != proof.base_sha
        || !matches!(expected.len(), 40 | 64)
        || proof.target_sha.len() != expected.len()
        || !proof
            .target_sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || !expected
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(error(
            ErrorCode::EvidenceUnverified,
            "Trusted Git proof does not match the requested object and algorithm.",
        ));
    }
    Ok(())
}
#[cfg(test)]
mod retry_window_tests {
    use super::*;
    #[test]
    fn corrected_policy_retains_attempt_exponential_and_jitter() {
        let frozen = RetryPolicy {
            base_seconds: 10,
            max_seconds: 300,
            max_reconciliation_seconds: 100,
        };
        let mut current = RetryPolicy {
            base_seconds: 1,
            max_seconds: 5,
            max_reconciliation_seconds: 100,
        };
        assert_eq!(retry_delay(&frozen, &current, 4, "test"), None);
        current.max_seconds = 300;
        let resumed = retry_delay(&frozen, &current, 4, "test").unwrap();
        assert!((80_000..=96_000).contains(&resumed));
        assert_eq!(resumed, retry_delay(&frozen, &current, 4, "test").unwrap());
    }
}
