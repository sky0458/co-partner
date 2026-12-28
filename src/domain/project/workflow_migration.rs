//! Explicit owner-controlled upgrade of a quiescent legacy run. A new policy
//! version and every phase change share the project command's transaction.
use super::*;

pub(super) struct PreparedMigration {
    run: RunRow,
    old: Policy,
    next: Policy,
    items: Vec<WorkRow>,
}

fn unsafe_migration(message: &str) -> ControlError {
    error(ErrorCode::InvalidTransition, message)
}

pub(super) async fn prepare(
    tx: &mut SqliteTransaction,
    project: &ProjectRow,
    next: &Policy,
    request: &WorkflowRunMigration,
) -> ControlResult<PreparedMigration> {
    if !canonical_uuid(&request.run_id) {
        return Err(not_found());
    }
    let run = tx
        .run_by_id(&project.id, &request.run_id)
        .await?
        .ok_or_else(not_found)?;
    let expected = positive_integer(&request.expected_run_revision, "expected_run_revision")?;
    if run.revision != expected {
        return Err(conflict(run.revision));
    }
    let old = policy_dto(
        &tx.policy(&project.id, run.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    if old.workflow.is_some() || next.workflow.is_none() || run.state != "ACTIVE" {
        return Err(unsafe_migration(
            "Only an active legacy run can be migrated.",
        ));
    }
    // Never widen the immutable technical scope or silently change another gate.
    let mut wanted = old.clone();
    wanted.workflow = next.workflow.clone();
    wanted.review.independent = next.review.independent;
    wanted.review.min_distinct_approvals = next.review.min_distinct_approvals;
    // A run migration is not permission to roll back unrelated current scope or gates.
    let mut current = policy_dto(
        &tx.policy(&project.id, project.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    current.workflow = next.workflow.clone();
    current.review.independent = next.review.independent;
    current.review.min_distinct_approvals = next.review.min_distinct_approvals;
    if &current != next {
        return Err(unsafe_migration("Current project policy differs from the frozen run. Resolve other policy changes explicitly before migration."));
    }
    if &wanted != next {
        return Err(unsafe_migration("Preserve the run's frozen policy except explicit workflow and reviewer separation/count."));
    }
    if tx.run_has_live_execution(&project.id, &run.id).await?
        || !tx
            .pending_run_reconciliation(&project.id, &run.id)
            .await?
            .is_empty()
        || tx.open_delivery(&project.id, &run.id).await?.is_some()
    {
        return Err(unsafe_migration(
            "Active leases, pending reconciliation or an open delivery must settle first.",
        ));
    }
    let mut items = Vec::new();
    for item in tx.run_items(&project.id, &run.id).await? {
        if matches!(item.state.as_str(), "DONE" | "CANCELLED") {
            continue; // Never rewrite completed facts.
        }
        if item.phase == "DEVELOP" && matches!(item.state.as_str(), "QUEUED" | "RETRY_WAIT") {
            continue; // The next genuine candidate enters the new order.
        }
        if item.phase != "VALIDATE"
            || !matches!(item.state.as_str(), "QUEUED" | "RETRY_WAIT")
            || item.candidate_epoch <= 0
            || item.candidate_sha.is_none()
            || tx.candidate_has_post_develop_attempt(&item).await?
        {
            return Err(unsafe_migration("This run has an unfinished later-stage attempt or control state. Continue the frozen legacy flow instead."));
        }
        let source = tx
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        if item.candidate_sha.as_ref() != Some(&source.sha) {
            return Err(unsafe_migration(
                "Candidate changed; migration requires its exact settled development result.",
            ));
        }
        let execution = tx
            .execution_row(&project.id, &source.development_execution_id)
            .await?
            .ok_or_else(internal)?;
        if execution.state != "SUCCEEDED"
            || execution.phase != "DEVELOP"
            || execution.work_item_id != item.id
            || execution.candidate_epoch != item.candidate_epoch
            || execution.candidate_sha.as_ref() != Some(&source.sha)
        {
            return Err(unsafe_migration(
                "Candidate does not have a real successful development execution.",
            ));
        }
        items.push(item);
    }
    Ok(PreparedMigration {
        run,
        old,
        next: next.clone(),
        items,
    })
}

pub(super) async fn apply(
    tx: &mut SqliteTransaction,
    ctx: &WriteContext<'_>,
    policy: &PolicyRow,
    migration: PreparedMigration,
) -> ControlResult<()> {
    let run = migration.run;
    if !tx.migrate_run_policy(&run, policy.version, ctx.now).await? {
        return Err(conflict(run.revision));
    }
    let mut converted = Vec::new();
    for mut item in migration.items {
        let old_revision = item.revision;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        item.phase = "REVIEW".into();
        // Preserve retry timing and other immutable facts.
        if !tx
            .set_work_control(&item, old_revision, ctx.now, None)
            .await?
        {
            return Err(conflict(old_revision));
        }
        converted.push(item.id.clone());
        tx.insert_event(&ctx.event(&run.project_id,"WORK_ITEM",&item.id,"WORKFLOW_PHASE_MIGRATED",
            json!({"run_id":run.id,"candidate_sha":item.candidate_sha,"candidate_epoch":item.candidate_epoch.to_string(),"from":"VALIDATE","to":"REVIEW"}))).await?;
    }
    tx.insert_event(&ctx.event(&run.project_id,"RUN",&run.id,"WORKFLOW_RUN_MIGRATED",
        json!({"from_policy_version":run.policy_version.to_string(),"from_policy_digest":run.policy_digest,
            "to_policy_version":policy.version.to_string(),"to_policy_digest":policy.digest,
            "previous_review":migration.old.review,"new_review":migration.next.review,
            "workflow":migration.next.workflow,"converted_work_items":converted}))).await?;
    Ok(())
}
