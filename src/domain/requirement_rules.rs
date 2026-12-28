use super::*;

/// Exactly these unexecuted scopes may receive an Owner-attested external closure.
/// Shared by the command and read-only eligibility projection; the actual command
/// always repeats this proof under the write lock.
pub(super) enum ExternalClosureTarget {
    Draft,
    Ready {
        run: Box<RunRow>,
        items: Vec<WorkRow>,
    },
}

pub(super) async fn external_closure_target(
    tx: &mut SqliteTransaction,
    requirement: &RequirementRow,
    head_run: Option<&RunRow>,
    already_closed: bool,
) -> ControlResult<Option<ExternalClosureTarget>> {
    if already_closed
        || tx
            .requirement_archived(&requirement.project_id, &requirement.id)
            .await?
    {
        return Ok(None);
    }
    let Some(run) = head_run else {
        // A DRAFT can have old terminal versions, but not an orphaned live older Run.
        let latest = tx
            .latest_run(&requirement.project_id, &requirement.id, None)
            .await?;
        return Ok(
            if latest
                .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
            {
                None
            } else {
                Some(ExternalClosureTarget::Draft)
            },
        );
    };
    if run.state != "ACTIVE"
        || run.has_execution
        || run.requirement_version != requirement.head_version
    {
        return Ok(None);
    }
    let items = tx.run_items(&requirement.project_id, &run.id).await?;
    if items.is_empty()
        || items.iter().any(|w| {
            w.phase != "DEVELOP"
                || w.state != "QUEUED"
                || w.candidate_epoch != 0
                || w.candidate_sha.is_some()
                || w.fence_seq != 0
                || w.paused_from.is_some()
                || w.block_reason.is_some()
        })
        || !tx
            .pending_run_reconciliation(&requirement.project_id, &run.id)
            .await?
            .is_empty()
        || tx
            .open_delivery(&requirement.project_id, &run.id)
            .await?
            .is_some()
    {
        return Ok(None);
    }
    Ok(Some(ExternalClosureTarget::Ready {
        run: Box::new(run.clone()),
        items,
    }))
}
