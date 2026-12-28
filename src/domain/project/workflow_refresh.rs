//! Reapply tightened project policy to undelivered native anchors, never rewrite
//! historical completed nodes or override unknown external delivery effects.
use super::*;

pub(super) async fn refresh_undelivered(
    resources: Option<&TrustedResourceManager>,
    tx: &mut SqliteTransaction,
    context: &WriteContext<'_>,
    project: &str,
    current: &Policy,
) -> ControlResult<()> {
    for item in tx.pending_native_anchors(project).await? {
        if tx.open_delivery(project, &item.run_id).await?.is_some() {
            continue;
        }
        let run = tx
            .run_by_id(project, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let frozen = policy_dto(
            &tx.policy(project, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
        let phase = if blocking_findings(tx, &item, &frozen, current).await?
            || !approval_quorum(resources, tx, &item, &frozen, current, sha).await?
        {
            "REVIEW"
        } else if !final_test_satisfies(resources, tx, &item, &frozen, current).await? {
            "VALIDATE"
        } else {
            continue;
        };
        if !tx
            .reopen_approved_review(project, &item.id, item.revision, context.now, phase)
            .await?
        {
            return Err(conflict(item.revision));
        }
        tx.insert_event(&context.event(
            project,
            "WORK_ITEM",
            &item.id,
            "WORKFLOW_GATE_REFRESH_REQUIRED",
            json!({"phase":phase,"candidate_epoch":item.candidate_epoch,"candidate_sha":sha}),
        ))
        .await?;
    }
    Ok(())
}
