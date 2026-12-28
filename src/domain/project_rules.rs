use super::*;
pub(super) async fn register_project_rows(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    input: &ProjectRegister,
    id: String,
    now: i64,
) -> ControlResult<ProjectResult> {
    validate_project(input)?;
    let policy = new_workflow_policy(&input.policy);
    validate_policy(&policy)?;
    let policy_json = canonical(&policy)?;
    let row = ProjectRow {
        id,
        slug: input.slug.clone(),
        name: input.name.clone(),
        repository_url: input.repository_url.clone(),
        target_ref: input.target_ref.clone(),
        enabled: true,
        policy_version: 1,
        revision: 1,
        created_at_ms: now,
        updated_at_ms: now,
    };
    let policy_row = PolicyRow {
        project_id: row.id.clone(),
        version: 1,
        digest: digest(policy_json.as_bytes()),
        policy_json,
        created_by: actor.principal_id.clone(),
        created_at_ms: now,
    };
    let result = ProjectResult {
        project: project_dto(&row)?,
        policy: policy_dto(&policy_row)?,
    };
    tx.insert_project(&row).await?;
    tx.insert_policy(&policy_row).await?;
    tx.insert_owner(&row.id, &input.owner_principal_id, now)
        .await?;
    Ok(result)
}
/// Apply the current default only to new immutable policy writes. Old stored snapshots
/// keep an absent workflow marker and preserve their original order and independence.
pub(super) fn new_workflow_policy(input: &Policy) -> Policy {
    let mut next = input.clone();
    next.workflow.get_or_insert_with(WorkflowPolicy::default);
    next
}
pub(super) fn validate_project(input: &ProjectRegister) -> ControlResult<()> {
    bounded_nonempty(&input.name, 1024, "name")?;
    bounded_nonempty(&input.slug, 128, "slug")?;
    if !input
        .slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(invalid("slug"));
    }
    validate_repository_ref(&input.repository_url, &input.target_ref)
}
pub(super) fn validate_repository_ref(repository_url: &str, target: &str) -> ControlResult<()> {
    let url = url::Url::parse(repository_url).map_err(|_| invalid("repository_url"))?;
    if !matches!(url.scheme(), "https" | "ssh")
        || url.host_str().is_none()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() == "https" && !url.username().is_empty())
    {
        return Err(invalid("repository_url"));
    }

    if !target.starts_with("refs/heads/")
        || target.len() <= 11
        || target.contains("..")
        || target.contains("@{")
        || target.contains('\\')
        || target.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[')
        })
        || target
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return Err(invalid("target_ref"));
    }
    Ok(())
}
pub(super) async fn invalidate_manual_authorizations(
    tx: &mut SqliteTransaction,
    ctx: &WriteContext<'_>,
    project: Option<&str>,
    principal: Option<&str>,
) -> ControlResult<()> {
    for (p, d) in tx
        .invalidate_manual_authorizations(project, principal, ctx.now)
        .await?
    {
        tx.insert_event(&ctx.event(
            &p,
            "DELIVERY",
            &d,
            "DELIVERY_AUTHORIZATION_REVOKED",
            json!({"reason":"SECURITY_POLICY_CHANGED"}),
        ))
        .await?;
    }
    Ok(())
}
pub(super) async fn revoke_executions(
    tx: &mut SqliteTransaction,
    context: &WriteContext<'_>,
    executions: Vec<LiveExecutionRow>,
) -> ControlResult<()> {
    for execution in executions {
        if !tx
            .mark_execution_revoked(&execution.project_id, &execution.id, context.now)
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
        tx.insert_event(&context.event(&execution.project_id,"EXECUTION",&execution.id,"EXECUTION_REVOKED",json!({"work_item_id":execution.work_item_id,"reason":"AUTHORIZATION_REVOKED","reconciliation":"PENDING"}))).await?;
    }
    Ok(())
}
