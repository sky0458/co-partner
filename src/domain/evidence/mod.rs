use super::*;

/// Evidence invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct EvidenceDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod attest;
mod list;
mod report;
mod verify;

// Generic agents may REQUEST verification of candidate-bound facts proved by the
// trusted provider. They cannot attest arbitrary data or self-certify rejection.
struct ProviderRequest<'a> {
    candidate_epoch: i64,
    candidate_sha: Option<&'a str>,
    kind: &'a str,
    source: &'a str,
    check_key: Option<&'a str>,
    allows_provider: bool,
    replay: bool,
}
async fn provider_request_authorization(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    item: &WorkRow,
    request: ProviderRequest<'_>,
) -> ControlResult<bool> {
    authorize(tx, actor, &item.project_id, &[]).await?;
    let roles = tx.roles(&item.project_id, &actor.principal_id).await?;
    let dedicated = roles.iter().any(|r| r == "VERIFIER");
    let project = tx.project(&item.project_id).await?.ok_or_else(not_found)?;
    let run = tx
        .run_by_id(&item.project_id, &item.run_id)
        .await?
        .ok_or_else(not_found)?;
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
    // A replay may return an already recorded, exact actor-bound receipt even
    // after phase transition. It never executes a new provider request or grants
    // revoked project/profile authority. New requests require current candidate
    // and phase, explicit independent gates, and a policy-allowed external check.
    let phase_permitted = if request.replay {
        ["REVIEW", "VALIDATE"]
            .iter()
            .any(|phase| phase_authorized(&roles, phase, &frozen, &current))
    } else {
        item.candidate_epoch == request.candidate_epoch
            && request.candidate_sha == item.candidate_sha.as_deref()
            && matches!(item.phase.as_str(), "REVIEW" | "VALIDATE")
            && matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            && project.enabled
            && phase_authorized(&roles, &item.phase, &frozen, &current)
            && independence_ok(tx, item, &actor.principal_id, &frozen, &current).await?
    };
    let generic = request.allows_provider
        && frozen.workflow.is_some()
        && current.workflow.is_some()
        && matches!(request.kind, "TEST" | "CI" | "ARTIFACT" | "BUILD")
        && request.source != "MANUAL_ATTEST"
        && request.candidate_epoch > 0
        && request.candidate_sha.is_some()
        && phase_permitted
        && (request.replay
            || frozen
                .validation
                .required
                .iter()
                .chain(&current.validation.required)
                .any(|c| {
                    enum_text(c.kind).ok().as_deref() == Some(request.kind)
                        && Some(c.check_key.as_str()) == request.check_key
                        && c.allowed_sources.iter().any(|s| s == request.source)
                }))
        && tx
            .executor_profile(&actor.principal_id)
            .await?
            .is_some_and(|p| {
                p.enabled
                    && p.engine != HUMAN_REVIEW
                    && frozen.allowed_engines.contains(&p.engine)
                    && current.allowed_engines.contains(&p.engine)
            });
    if generic || dedicated {
        return Ok(generic);
    }
    Err(error(
        ErrorCode::Forbidden,
        "A current verifier or authorized provider request agent is required.",
    ))
}
