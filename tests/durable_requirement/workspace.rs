use super::*;
#[tokio::test]
async fn scoped_multi_repository_claims_create_isolated_worktrees_and_conservatively_retire() {
    use co_partner::manager::LocalGitRegistry;
    const WORKER: &str = "00000000-0000-4000-8000-000000000095";
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let r = std::process::Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap().trim().into()
    }
    let (dir, store, d) = fixture().await;
    let project = d
        .project()
        .project_register(&auth(ADMIN, true), project_command(9100))
        .await
        .unwrap()
        .result
        .project;
    let conf = private_test_dir();
    let mut repos = Vec::new();
    let mut jsons = Vec::new();
    for i in 0..2 {
        let repo = private_test_dir();
        let wt = private_test_dir();
        let url = format!("https://git.example.invalid/team/rep{i}");
        git(
            repo.path(),
            &[
                "init",
                "--initial-branch=main",
                if i == 0 {
                    "--object-format=sha1"
                } else {
                    "--object-format=sha256"
                },
            ],
        );
        std::fs::write(repo.path().join("baseline.txt"), "original").unwrap();
        git(repo.path(), &["add", "baseline.txt"]);
        git(
            repo.path(),
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=f@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "baseline",
            ],
        );
        git(repo.path(), &["branch", "alt"]);
        git(repo.path(), &["remote", "add", "origin", &url]);
        let base = git(repo.path(), &["rev-parse", "HEAD"]);
        jsons.push(json!({"repository_url":url,"checkout":repo.path(),"workspace_root":wt.path(),"projects":[project.id]}));
        repos.push((repo, wt, url, base));
    }
    let file = conf.path().join("registry.json");
    std::fs::write(&file, serde_json::to_vec(&jsons).unwrap()).unwrap();
    let d = d.with_trusted_git(Arc::new(LocalGitRegistry::load(&file, None).unwrap()));
    // Independent service instance, separate same-repository mutex, shared actual
    // persisted authority and OS directory lock just as across processes.
    let peer = DomainConfig::new(Arc::new(store.clone()))
        .with_trusted_git(Arc::new(LocalGitRegistry::load(&file, None).unwrap()));
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    d.identity()
        .provision_local_executor(LocalExecutor {
            id: WORKER.into(),
            issuer: "test-issuer".into(),
            subject: "multi-repo-work".into(),
            display_name: "worker".into(),
        })
        .await
        .unwrap();
    d.project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: WORKER.into(),
                idempotency_key: key(9101),
                engine: "test-engine".into(),
                model_label: None,
                capabilities: vec!["develop".into()],
                enabled: true,
                expected_revision: None,
                reason: "qualification".into(),
            },
        )
        .await
        .unwrap();
    d.project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(9102),
                expected_revision: "1".into(),
                principal_id: WORKER.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "qualification".into(),
            },
        )
        .await
        .unwrap();
    let mut wrong = requirement_command(&project.id, 9103);
    wrong.repository_base = Some(RepositoryBase {
        repository_url: "https://git.example.invalid/other".into(),
        base_ref: "refs/heads/main".into(),
    });
    assert_eq!(
        d.requirement()
            .requirement_create(&auth(OWNER, false), wrong)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let mut cases = vec![];
    for (i, (repo, branch)) in [
        (0, "main"),
        (0, "main"),
        (0, "alt"),
        (1, "alt"),
        (1, "alt"),
        (0, "alt"),
        (1, "main"),
        (0, "alt"),
    ]
    .iter()
    .enumerate()
    {
        let idx = i as u32;
        let (_, _, url, base) = &repos[*repo];
        let mut draft = requirement_command(&project.id, 9110 + idx);
        draft.repository_base = Some(RepositoryBase {
            repository_url: url.clone(),
            base_ref: format!("refs/heads/{branch}"),
        });
        let req = d
            .requirement()
            .requirement_create(&auth(OWNER, false), draft)
            .await
            .unwrap()
            .result;
        let active = d
            .requirement()
            .requirement_activate(
                &auth(OWNER, false),
                RequirementActivate {
                    project_id: project.id.clone(),
                    idempotency_key: key(9120 + idx),
                    expected_revision: req.requirement.revision,
                    requirement_id: req.requirement.id,
                    version: "1".into(),
                    base_sha: base.clone(),
                    plan: None,
                    rerun_from: None,
                },
            )
            .await
            .unwrap()
            .result;
        assert_eq!(
            active.run.repository_base.as_ref().unwrap().base_ref,
            format!("refs/heads/{branch}")
        );
        cases.push((
            active.run,
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(9130 + idx),
                work_item_id: Some(active.work_items[0].id.clone()),
                phase: Some(WorkPhase::Develop),
                capabilities: None,
                lease_seconds: Some(60),
            },
        ));
    }
    // Observe real concurrent RPC-domain calls on two executions sharing a branch.
    let c1 = cases[0].1.clone();
    let c2 = cases[1].1.clone();
    let principal = auth(WORKER, false);
    let local_dispatch = d.dispatch();
    let peer_dispatch = peer.dispatch();
    let (first, second, duplicate) = tokio::join!(
        local_dispatch.work_item_claim(&principal, c1.clone()),
        peer_dispatch.work_item_claim(&principal, c2.clone()),
        peer_dispatch.work_item_claim(&principal, c1.clone())
    );
    let take = |v: ApiSuccess<ClaimResult>| match v.result {
        ClaimResult::Claimed { assignment, .. } => *assignment,
        _ => panic!("Expected physical checkout"),
    };
    let a = take(first.unwrap());
    let b = take(second.unwrap());
    let same = take(duplicate.unwrap());
    assert_eq!(a.execution.id, same.execution.id);
    assert_eq!(a.workspace_spec, same.workspace_spec);
    assert_ne!(
        a.workspace_spec.worktree_path,
        b.workspace_spec.worktree_path
    );
    assert_ne!(a.workspace_spec.work_ref, b.workspace_spec.work_ref);
    let replay = take(
        d.dispatch()
            .work_item_claim(&principal, c1.clone())
            .await
            .unwrap(),
    );
    assert_eq!(a.workspace_spec, replay.workspace_spec);
    assert_eq!(a.execution.fence, replay.execution.fence);
    let p0 = std::path::Path::new(a.workspace_spec.worktree_path.as_ref().unwrap());
    let p1 = std::path::Path::new(b.workspace_spec.worktree_path.as_ref().unwrap());
    assert_eq!(git(p0, &["rev-parse", "HEAD"]), repos[0].3);
    assert_eq!(
        git(p1, &["symbolic-ref", "HEAD"]),
        b.workspace_spec.work_ref
    );
    std::fs::write(p1.join("uncommitted.txt"), "keep").unwrap();
    let current = |r: &Run, n: u32| RunControl {
        project_id: project.id.clone(),
        idempotency_key: key(n),
        expected_revision: r.revision.clone(),
        run_id: r.id.clone(),
        reason: "cancel test".into(),
    };
    // A real external worker still owns the working directory when the
    // service revokes its lease. No fence can kill this OS process.
    let mut worker = std::process::Command::new("sleep")
        .arg("30")
        .current_dir(p0)
        .spawn()
        .unwrap();
    let r0 = d
        .run()
        .requirement_cancel(&auth(OWNER, false), current(&a.run, 9140))
        .await
        .unwrap();
    assert!(r0
        .result
        .outstanding_reconciliation_ids
        .contains(&a.execution.id));
    d.run()
        .requirement_cancel(&auth(OWNER, false), current(&b.run, 9141))
        .await
        .unwrap();
    let (one, two) = tokio::join!(local_dispatch.reap_expired(), peer_dispatch.reap_expired());
    one.unwrap();
    two.unwrap();
    assert!(worker.try_wait().unwrap().is_none());
    assert!(
        p0.exists(),
        "an unreconciled old worker retains its clean tree"
    );
    assert!(p1.join("uncommitted.txt").exists());
    assert!(d
        .dispatch()
        .work_item_claim(&principal, c1.clone())
        .await
        .is_err());
    let attest = |a: &Assignment, n: u32, outcome: &str| EvidenceAttest {
        project_id: project.id.clone(),
        idempotency_key: key(n),
        run_id: a.run.id.clone(),
        work_item_id: a.work_item.id.clone(),
        execution_id: Some(a.execution.id.clone()),
        candidate_epoch: a.work_item.candidate_epoch.clone(),
        candidate_sha: a.execution.candidate_sha.clone(),
        kind: EvidenceKind::Reconciliation,
        source: "MANUAL_ATTEST".into(),
        check_key: None,
        external_ref: None,
        uri: None,
        sha256: None,
        conclusion: EvidenceConclusion::Pass,
        source_check_ref: outcome.into(),
        reason: "independent operator verified the exact worker and terminal facts".into(),
    };
    assert_eq!(
        d.evidence()
            .evidence_attest(&principal, attest(&a, 9180, "STOPPED"))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    // The fixture operator actually terminates and reaps the independent OS
    // child before attesting STOPPED. The service has no remote kill ability.
    worker.kill().unwrap();
    worker.wait().unwrap();
    async fn reconcile(
        d: &DomainConfig,
        a: &Assignment,
        e: EvidenceAttest,
        n: u32,
        outcome: ReconcileOutcome,
    ) {
        let proof = d
            .evidence()
            .evidence_attest(&auth(OWNER, false), e)
            .await
            .unwrap()
            .result;
        let r = d
            .execution()
            .execution_reconcile(
                &auth(OWNER, false),
                ExecutionReconcile {
                    project_id: a.project.id.clone(),
                    idempotency_key: key(n),
                    execution_id: a.execution.id.clone(),
                    outcome,
                    evidence_ids: vec![proof.id],
                    reason: "independent terminal verification".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(r.result.reconciliation_state, "RESOLVED");
    }
    reconcile(
        &d,
        &a,
        attest(&a, 9181, "STOPPED"),
        9182,
        ReconcileOutcome::Stopped,
    )
    .await;
    reconcile(
        &d,
        &b,
        attest(&b, 9183, "STOPPED"),
        9184,
        ReconcileOutcome::Stopped,
    )
    .await;
    // A real OS directory lock acquired via a separate open handle simulates a
    // cooperating service instance. Defer retry from the actual failure time.
    let held = std::fs::File::open(repos[0].1.path()).unwrap();
    held.try_lock().unwrap();
    let started = chrono::Utc::now().timestamp_millis();
    local_dispatch.reap_expired().await.unwrap();
    // Both assignments share the locked root. Each failed attempt records its
    // own retry deadline, which can differ by more than one scheduler slice.
    let deadlines: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT id,workspace_cleanup_attempts,workspace_cleanup_after_ms
         FROM executions WHERE id IN (?,?)",
    )
    .bind(&a.execution.id)
    .bind(&b.execution.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(deadlines.len(), 2);
    assert!(p0.exists());
    assert!(p1.join("uncommitted.txt").exists());
    drop(held);
    let mut read = store.begin_read().await.unwrap();
    for (id, attempts, due) in &deadlines {
        assert_eq!(*attempts, 1);
        assert!(*due >= started + 1000);
        assert!(read
            .workspace_retirement(&project.id, id, due - 1)
            .await
            .unwrap()
            .is_none());
        assert!(read
            .workspace_retirement(&project.id, id, *due)
            .await
            .unwrap()
            .is_some());
    }
    read.commit().await.unwrap();
    let latest = deadlines.iter().map(|(_, _, due)| *due).max().unwrap();
    let wait = latest
        .saturating_sub(chrono::Utc::now().timestamp_millis())
        .max(0) as u64;
    tokio::time::sleep(std::time::Duration::from_millis(wait + 1)).await;
    let (one, two) = tokio::join!(local_dispatch.reap_expired(), peer_dispatch.reap_expired());
    one.unwrap();
    two.unwrap();
    assert!(!p0.exists());
    assert_eq!(
        git(
            repos[0].0.path(),
            &["rev-parse", &a.workspace_spec.work_ref]
        ),
        repos[0].3
    );
    assert_eq!(
        std::fs::read_to_string(p1.join("uncommitted.txt")).unwrap(),
        "keep"
    );
    assert!(local_dispatch
        .work_item_claim(&principal, c1)
        .await
        .is_err());
    assert!(local_dispatch
        .work_item_claim(&principal, c2)
        .await
        .is_err());
    let phase = |id: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("select workspace_phase from executions where id=?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(phase(a.execution.id.clone()).await, "RETIRED");
    assert_eq!(phase(b.execution.id.clone()).await, "RETAINED");
    let mut expiring = Vec::new();
    for (index, (run, cmd)) in cases.iter().enumerate().skip(2).take(2) {
        let a = take(
            d.dispatch()
                .work_item_claim(&principal, cmd.clone())
                .await
                .unwrap(),
        );
        let (_, _, url, base) = &repos[index - 2];
        assert_eq!(&a.workspace_spec.repository_url, url);
        let p = std::path::Path::new(a.workspace_spec.worktree_path.as_ref().unwrap());
        assert_eq!(&git(p, &["rev-parse", "HEAD"]), base);
        assert_eq!(a.run.id, run.id);
        expiring.push((p.to_path_buf(), cmd.clone(), a));
    }
    // A validly ended failure is also pending until actual independent stop
    // evidence. NO_EFFECT alone does not prove stopped local input.
    let failed = take(
        d.dispatch()
            .work_item_claim(&principal, cases[4].1.clone())
            .await
            .unwrap(),
    );
    let failpath = std::path::PathBuf::from(failed.workspace_spec.worktree_path.as_ref().unwrap());
    d.execution()
        .execution_report(
            &principal,
            ExecutionReport {
                project_id: project.id.clone(),
                idempotency_key: key(9190),
                execution_id: failed.execution.id.clone(),
                fence: failed.execution.fence.clone(),
                outcome: ReportOutcome::Failed,
                summary: "failure requires independent stop".into(),
                candidate_sha: None,
                external_ref: None,
                evidence_ids: vec![],
                failure_code: Some(FailureCode::Transient),
                decision_request: None,
            },
        )
        .await
        .unwrap();
    local_dispatch.reap_expired().await.unwrap();
    assert!(failpath.exists());
    reconcile(
        &d,
        &failed,
        attest(&failed, 9191, "STOPPED"),
        9192,
        ReconcileOutcome::Stopped,
    )
    .await;
    local_dispatch.reap_expired().await.unwrap();
    assert!(!failpath.exists());
    let noeff = take(
        d.dispatch()
            .work_item_claim(&principal, cases[5].1.clone())
            .await
            .unwrap(),
    );
    let noeffpath = std::path::PathBuf::from(noeff.workspace_spec.worktree_path.as_ref().unwrap());
    d.run()
        .requirement_cancel(&auth(OWNER, false), current(&noeff.run, 9193))
        .await
        .unwrap();
    reconcile(
        &d,
        &noeff,
        attest(&noeff, 9194, "NO_EFFECT"),
        9195,
        ReconcileOutcome::NoEffect,
    )
    .await;
    local_dispatch.reap_expired().await.unwrap();
    assert!(noeffpath.exists());
    let succeeded = take(
        d.dispatch()
            .work_item_claim(&principal, cases[6].1.clone())
            .await
            .unwrap(),
    );
    let done = std::path::PathBuf::from(succeeded.workspace_spec.worktree_path.as_ref().unwrap());
    git(
        &done,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=f@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "completed",
        ],
    );
    let candidate = git(&done, &["rev-parse", "HEAD"]);
    d.execution()
        .execution_report(
            &principal,
            ExecutionReport {
                project_id: project.id.clone(),
                idempotency_key: key(9196),
                execution_id: succeeded.execution.id.clone(),
                fence: succeeded.execution.fence.clone(),
                outcome: ReportOutcome::Succeeded,
                summary: "worker finished all child processes".into(),
                candidate_sha: Some(candidate.clone()),
                external_ref: None,
                evidence_ids: vec![],
                failure_code: None,
                decision_request: None,
            },
        )
        .await
        .unwrap();
    local_dispatch.reap_expired().await.unwrap();
    assert!(!done.exists());
    assert_eq!(
        git(
            repos[1].0.path(),
            &["rev-parse", &succeeded.workspace_spec.work_ref]
        ),
        candidate
    );
    // Git status can hide tracked modifications under index flags; never
    // let a verified STOPPED authorise deletion of that obscured local data.
    let hidden = take(
        d.dispatch()
            .work_item_claim(&principal, cases[7].1.clone())
            .await
            .unwrap(),
    );
    let obscure = std::path::PathBuf::from(hidden.workspace_spec.worktree_path.as_ref().unwrap());
    git(
        &obscure,
        &["update-index", "--assume-unchanged", "baseline.txt"],
    );
    std::fs::write(obscure.join("baseline.txt"), "local modifications").unwrap();
    assert!(git(&obscure, &["status", "--porcelain"]).is_empty());
    d.run()
        .requirement_cancel(&auth(OWNER, false), current(&hidden.run, 9197))
        .await
        .unwrap();
    reconcile(
        &d,
        &hidden,
        attest(&hidden, 9198, "STOPPED"),
        9199,
        ReconcileOutcome::Stopped,
    )
    .await;
    local_dispatch.reap_expired().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(obscure.join("baseline.txt")).unwrap(),
        "local modifications"
    );
    assert_eq!(phase(hidden.execution.id.clone()).await, "RETAINED");
    // Include ignored files explicitly; they must also survive.
    std::fs::write(
        repos[1].0.path().join(".git/info/exclude"),
        "ignored.cache\n",
    )
    .unwrap();
    std::fs::write(
        expiring[1].0.join("ignored.cache"),
        "do not discard ignored data",
    )
    .unwrap();
    // A new activation cannot silently adopt a branch that advanced since review.
    git(
        repos[0].0.path(),
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=f@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "legitimate main progression",
        ],
    );
    let mut draft = requirement_command(&project.id, 9170);
    draft.repository_base = Some(RepositoryBase {
        repository_url: repos[0].2.clone(),
        base_ref: "refs/heads/main".into(),
    });
    let ready = d
        .requirement()
        .requirement_create(&auth(OWNER, false), draft)
        .await
        .unwrap()
        .result;
    let stale = d
        .requirement()
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(9171),
                expected_revision: ready.requirement.revision,
                requirement_id: ready.requirement.id,
                version: "1".into(),
                base_sha: repos[0].3.clone(),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::RevisionConflict);
    // Real elapsed time: old fences fail while unreconciled worktrees are
    // retained, then an actual independent STOPPED decision allows cleanup.
    tokio::time::sleep(std::time::Duration::from_secs(61)).await;
    local_dispatch.reap_expired().await.unwrap();
    for (i, (path, cmd, a)) in expiring.iter().enumerate() {
        assert!(path.exists());
        assert!(d
            .dispatch()
            .work_item_claim(&principal, cmd.clone())
            .await
            .is_err());
        let ex = d
            .execution()
            .execution_get(
                &auth(OWNER, false),
                ExecutionGet {
                    project_id: project.id.clone(),
                    execution_id: a.execution.id.clone(),
                },
            )
            .await
            .unwrap();
        assert_eq!(ex.execution.state, ExecutionState::Expired);
        assert_eq!(ex.reconciliation_state, "PENDING");
        reconcile(
            &d,
            a,
            attest(a, 9200 + i as u32 * 2, "STOPPED"),
            9201 + i as u32 * 2,
            ReconcileOutcome::Stopped,
        )
        .await;
    }
    local_dispatch.reap_expired().await.unwrap();
    assert!(!expiring[0].0.exists());
    assert_eq!(
        std::fs::read_to_string(expiring[1].0.join("ignored.cache")).unwrap(),
        "do not discard ignored data"
    );
    assert_eq!(phase(expiring[0].2.execution.id.clone()).await, "RETIRED");
    assert_eq!(phase(expiring[1].2.execution.id.clone()).await, "RETAINED");
    assert!(noeffpath.exists());
}
