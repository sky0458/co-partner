//! Regression scenarios from the former in-memory draft model, using real commands.
use super::*;

async fn setup() -> (
    TempDir,
    co_partner::domain::RequirementDomain,
    RequirementCreate,
) {
    let (dir, _, config) = fixture().await;
    let project = config
        .project()
        .project_register(&auth(ADMIN, true), project_command(40))
        .await
        .unwrap()
        .result
        .project;
    (
        dir,
        config.requirement(),
        requirement_command(&project.id, 41),
    )
}

pub(super) fn activation(req: &Requirement) -> RequirementActivate {
    RequirementActivate {
        project_id: req.project_id.clone(),
        idempotency_key: key(42),
        expected_revision: req.revision.clone(),
        requirement_id: req.id.clone(),
        version: req.head_version.clone(),
        base_sha: "a".repeat(40),
        plan: None,
        rerun_from: None,
    }
}

#[tokio::test]
async fn create_starts_as_draft() {
    let (_dir, domain, input) = setup().await;
    let req = domain
        .requirement_create(&auth(OWNER, false), input)
        .await
        .unwrap()
        .result
        .requirement;
    assert_eq!(req.derived_status, RequirementStatus::Draft);
    assert_eq!(req.head_version, "1");
    assert_eq!(req.revision, "1");
}

#[tokio::test]
async fn create_rejects_blank_title() {
    let (_dir, domain, mut input) = setup().await;
    input.title = " ".into();
    assert_eq!(
        domain
            .requirement_create(&auth(OWNER, false), input)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[tokio::test]
async fn create_rejects_duplicate_external_ref() {
    let (_dir, domain, mut input) = setup().await;
    domain
        .requirement_create(&auth(OWNER, false), input.clone())
        .await
        .unwrap();
    input.idempotency_key = key(43);
    assert_eq!(
        domain
            .requirement_create(&auth(OWNER, false), input)
            .await
            .unwrap_err()
            .code,
        ErrorCode::AlreadyExists
    );
}

#[tokio::test]
async fn create_rejects_blank_external_ref() {
    let (_dir, domain, mut input) = setup().await;
    input.external_ref = Some("  ".into());
    assert_eq!(
        domain
            .requirement_create(&auth(OWNER, false), input)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[tokio::test]
async fn activate_freezes_complete_draft() {
    let (_dir, domain, input) = setup().await;
    let actor = auth(OWNER, false);
    let draft = domain
        .requirement_create(&actor, input)
        .await
        .unwrap()
        .result
        .requirement;
    let ready = domain
        .requirement_activate(&actor, activation(&draft))
        .await
        .unwrap()
        .result
        .requirement;
    assert_eq!(ready.derived_status, RequirementStatus::Ready);
    assert_eq!(ready.head_version, draft.head_version);
    assert_eq!(ready.revision, "2");
}

#[tokio::test]
async fn activate_is_idempotent() {
    let (_dir, domain, input) = setup().await;
    let actor = auth(OWNER, false);
    let draft = domain
        .requirement_create(&actor, input)
        .await
        .unwrap()
        .result
        .requirement;
    let first = domain
        .requirement_activate(&actor, activation(&draft))
        .await
        .unwrap();
    assert_eq!(
        domain
            .requirement_activate(&actor, activation(&draft))
            .await
            .unwrap(),
        first
    );
}

#[tokio::test]
async fn activate_reports_missing_requirement() {
    let (_dir, domain, input) = setup().await;
    let actor = auth(OWNER, false);
    let draft = domain
        .requirement_create(&actor, input)
        .await
        .unwrap()
        .result
        .requirement;
    let mut cmd = activation(&draft);
    cmd.requirement_id = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        domain
            .requirement_activate(&actor, cmd)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

async fn reject_incomplete(change: fn(&mut RequirementCreate)) {
    let (_dir, domain, mut input) = setup().await;
    change(&mut input);
    let actor = auth(OWNER, false);
    let draft = domain
        .requirement_create(&actor, input)
        .await
        .unwrap()
        .result
        .requirement;
    assert_eq!(
        domain
            .requirement_activate(&actor, activation(&draft))
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanInvalid
    );
}

#[tokio::test]
async fn activate_rejects_missing_criteria() {
    reject_incomplete(|cmd| cmd.acceptance_criteria.clear()).await
}

#[tokio::test]
async fn activate_rejects_blank_description() {
    reject_incomplete(|cmd| cmd.body_markdown = "  ".into()).await
}

#[tokio::test]
async fn activate_rejects_blank_criterion() {
    reject_incomplete(|cmd| cmd.acceptance_criteria[0].text = " ".into()).await
}
