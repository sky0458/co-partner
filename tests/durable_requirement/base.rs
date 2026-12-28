use super::*;
#[tokio::test]
async fn manager_proof_must_match_requested_base_and_algorithm() {
    #[derive(Clone)]
    struct WrongManager;
    #[async_trait::async_trait]
    impl co_partner::manager::TrustedGit for WrongManager {
        async fn verify_base(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> ControlResult<co_partner::manager::BaseProof> {
            Ok(co_partner::manager::BaseProof {
                base_sha: "b".repeat(40),
                target_sha: "c".repeat(64),
            })
        }
    }
    let (_dir, _store, domain) = fixture().await;
    let domain = domain.with_trusted_git(Arc::new(WrongManager));
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(600))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 601))
        .await
        .unwrap()
        .result
        .requirement;
    let result = domain
        .requirement()
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(602),
                expected_revision: "1".into(),
                requirement_id: req.id.clone(),
                version: "1".into(),
                base_sha: "a".repeat(40),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(result.code, ErrorCode::EvidenceUnverified);
    let current = domain
        .requirement()
        .requirement_get(
            &auth(OWNER, false),
            RequirementGet {
                project_id: project.id,
                requirement_id: req.id,
                version: None,
                run_id: None,
            },
        )
        .await
        .unwrap();
    assert!(current.run.is_none());
}

#[tokio::test]
async fn claim_keyset_skips_more_than_one_page_of_ineligible_work() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (_dir, _store, domain) = fixture().await;
    let repo = private_test_dir();
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    git(repo.path(), &["init", "--initial-branch=main"]);
    git(
        repo.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "base",
        ],
    );
    let base = git(repo.path(), &["rev-parse", "HEAD"]);
    let mut p = project_command(800);
    p.policy
        .allowed_capabilities
        .push("hardware-specialist".into());
    git(repo.path(), &["remote", "add", "origin", &p.repository_url]);
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "paged-worker".into(),
            display_name: "paged-worker".into(),
        })
        .await
        .unwrap();
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: EXECUTOR.into(),
                idempotency_key: key(801),
                engine: "test-engine".into(),
                model_label: None,
                capabilities: vec!["develop".into()],
                enabled: true,
                expected_revision: None,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), p.clone())
        .await
        .unwrap()
        .result
        .project;
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(802),
                expected_revision: "1".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let mut low = String::new();
    for n in 0..102u32 {
        let mut draft = requirement_command(&project.id, 1000 + n);
        draft.priority = Some(if n == 101 { 1 } else { 100 });
        let req = domain
            .requirement()
            .requirement_create(&auth(OWNER, false), draft)
            .await
            .unwrap()
            .result
            .requirement;
        let plan = PlanInput {
            delivery_key: "main".into(),
            items: vec![PlanItemInput {
                key: "main".into(),
                title: "work".into(),
                instructions: "work".into(),
                criterion_ids: vec!["criterion-1".into()],
                depends_on: vec![],
                phase_required_capabilities: None,
                required_capabilities: vec![if n == 101 {
                    "review".into() // ordinary phase marker is not a technical capability
                } else {
                    "hardware-specialist".into()
                }],
                allowed_paths: vec!["**".into()],
                resource_keys: vec![],
            }],
        };
        let activated = domain
            .requirement()
            .requirement_activate(
                &auth(OWNER, false),
                RequirementActivate {
                    project_id: project.id.clone(),
                    idempotency_key: key(2000 + n),
                    expected_revision: "1".into(),
                    requirement_id: req.id,
                    version: "1".into(),
                    base_sha: base.clone(),
                    plan: Some(plan),
                    rerun_from: None,
                },
            )
            .await
            .unwrap()
            .result;
        if n == 101 {
            low = activated.work_items[0].id.clone();
        }
    }
    let domain = domain.with_trusted_git(Arc::new(
        co_partner::manager::LocalGitManager::new(p.repository_url, repo.path().into()).unwrap(),
    ));
    let result = domain
        .dispatch()
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                project_id: project.id,
                idempotency_key: key(999),
                work_item_id: None,
                phase: None,
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    let ClaimResult::Claimed { assignment, .. } = result else {
        panic!("eligible work on second page must not starve");
    };
    assert_eq!(assignment.work_item.id, low);
}
