//! Isolated real repository, no remote network or user checkout.
#![cfg(target_os = "linux")]
use co_partner_infrastructure::{LocalGitManager, TrustedGit};
use std::{path::Path, process::Command};
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap().trim().into()
}
#[tokio::test]
async fn verifies_actual_commit_and_ref_and_rejects_wrong_repo() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    git(dir.path(), &["init", "--initial-branch=main"]);
    git(
        dir.path(),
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
    let base = git(dir.path(), &["rev-parse", "HEAD"]);
    git(
        dir.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "head",
        ],
    );
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/project.git",
        ],
    );
    let manager = LocalGitManager::new(
        "https://example.invalid/project.git".into(),
        dir.path().into(),
    )
    .unwrap();
    let proof = manager
        .verify_base(
            "https://example.invalid/project.git",
            "refs/heads/main",
            &base,
        )
        .await
        .unwrap();
    assert_eq!(proof.base_sha, base);
    assert_eq!(proof.target_sha, head);
    let trusted_head = manager
        .head_commit("https://example.invalid/project.git", "refs/heads/main")
        .await
        .unwrap();
    assert_eq!(trusted_head.sha, head);
    assert_eq!(trusted_head.subject, "head");
    assert!(manager
        .head_commit("https://example.invalid/other.git", "refs/heads/main")
        .await
        .is_err());
    assert!(manager
        .head_commit("https://example.invalid/project.git", "refs/heads/missing")
        .await
        .is_err());
    assert!(manager
        .verify_base(
            "https://example.invalid/other.git",
            "refs/heads/main",
            &base
        )
        .await
        .is_err());
    assert!(manager
        .verify_base(
            "https://example.invalid/project.git",
            "refs/heads/missing",
            &base
        )
        .await
        .is_err());
    assert!(manager
        .verify_base(
            "https://example.invalid/project.git",
            "refs/heads/main",
            &"f".repeat(40)
        )
        .await
        .is_err());
    git(dir.path(), &["checkout", "--orphan", "unrelated"]);
    git(
        dir.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "different history",
        ],
    );
    let other = git(dir.path(), &["rev-parse", "HEAD"]);
    assert!(manager
        .verify_base(
            "https://example.invalid/project.git",
            "refs/heads/main",
            &other
        )
        .await
        .is_err());
}

#[tokio::test]
async fn rejects_grafts_ambiguous_origin_wrong_exact_ref_and_unsafe_gitdir() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = dir.path();
    git(path, &["init", "--initial-branch=main"]);
    git(
        path,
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
    let base = git(path, &["rev-parse", "HEAD"]);
    let url = "https://example.invalid/project.git";
    git(path, &["remote", "add", "origin", url]);
    let manager = LocalGitManager::new(url.into(), path.into()).unwrap();
    fs::write(path.join(".git/info/grafts"), format!("{base}\n")).unwrap();
    assert!(manager
        .verify_base(url, "refs/heads/main", &base)
        .await
        .is_err());
    fs::remove_file(path.join(".git/info/grafts")).unwrap();
    git(path, &["config", "--add", "remote.origin.url", url]);
    assert!(manager
        .verify_base(url, "refs/heads/main", &base)
        .await
        .is_err());
    git(path, &["config", "--unset-all", "remote.origin.url"]);
    git(path, &["config", "--add", "remote.origin.url", url]);
    git(path, &["config", "remote.origin.promisor", "true"]);
    git(path, &["config", "protocol.https.allow", "always"]);
    assert!(manager
        .verify_base(url, "refs/heads/main", &base)
        .await
        .is_err());
    git(path, &["config", "--unset", "remote.origin.promisor"]);
    git(path, &["config", "--unset", "protocol.https.allow"]);
    fs::set_permissions(path.join(".git/objects"), fs::Permissions::from_mode(0o777)).unwrap();
    assert!(manager
        .verify_base(url, "refs/heads/main", &base)
        .await
        .is_err());
    fs::set_permissions(path.join(".git/objects"), fs::Permissions::from_mode(0o700)).unwrap();
    git(path, &["checkout", "--detach"]);
    git(path, &["tag", "refs/heads/main", &base]);
    git(path, &["branch", "-D", "main"]);
    assert!(manager
        .verify_base(url, "refs/heads/main", &base)
        .await
        .is_err());
}

#[tokio::test]
async fn candidate_diff_cannot_hide_gitlink_with_ignore_config() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = dir.path();
    git(path, &["init", "--initial-branch=main"]);
    git(
        path,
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
    let base = git(path, &["rev-parse", "HEAD"]);
    let url = "https://example.invalid/submodule.git";
    git(path, &["remote", "add", "origin", url]);
    git(path, &["config", "diff.ignoreSubmodules", "all"]);
    git(path, &["checkout", "--detach", &base]);
    git(
        path,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{base},forbidden-submodule"),
        ],
    );
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "gitlink",
        ],
    );
    let candidate = git(path, &["rev-parse", "HEAD"]);
    let work_ref = "refs/heads/co-partner/test/test/test";
    git(path, &["update-ref", work_ref, &candidate]);
    let manager = LocalGitManager::new(url.into(), path.into()).unwrap();
    let proof = manager
        .verify_candidate(url, "refs/heads/main", &base, work_ref, &candidate, &[])
        .await
        .unwrap();
    assert_eq!(proof.changed_paths, vec!["forbidden-submodule".to_string()]);
}

#[tokio::test]
async fn approved_dependency_entries_are_inherited_only_when_exactly_unchanged() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = dir.path();
    git(path, &["init", "--initial-branch=main"]);
    git(
        path,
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
    let base = git(path, &["rev-parse", "HEAD"]);
    let url = "https://example.invalid/anchor.git";
    git(path, &["remote", "add", "origin", url]);
    git(path, &["checkout", "--detach", &base]);
    fs::write(path.join("dependency.txt"), "approved dependency").unwrap();
    git(path, &["add", "dependency.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "dependency",
        ],
    );
    let dependency = git(path, &["rev-parse", "HEAD"]);
    fs::write(path.join("anchor.txt"), "anchor change").unwrap();
    git(path, &["add", "anchor.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "anchor",
        ],
    );
    let candidate = git(path, &["rev-parse", "HEAD"]);
    let work_ref = "refs/heads/co-partner/test/test/anchor";
    git(path, &["update-ref", work_ref, &candidate]);
    let manager = LocalGitManager::new(url.into(), path.into()).unwrap();
    let proof = manager
        .verify_candidate(
            url,
            "refs/heads/main",
            &base,
            work_ref,
            &candidate,
            std::slice::from_ref(&dependency),
        )
        .await
        .unwrap();
    assert_eq!(proof.changed_paths, vec!["anchor.txt", "dependency.txt"]);
    assert_eq!(proof.inherited_paths, vec!["dependency.txt"]);
    fs::write(path.join("dependency.txt"), "unauthorized replacement").unwrap();
    git(path, &["add", "dependency.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "tamper",
        ],
    );
    let candidate = git(path, &["rev-parse", "HEAD"]);
    git(path, &["update-ref", work_ref, &candidate]);
    let proof = manager
        .verify_candidate(
            url,
            "refs/heads/main",
            &base,
            work_ref,
            &candidate,
            std::slice::from_ref(&dependency),
        )
        .await
        .unwrap();
    assert!(proof.inherited_paths.is_empty());
    // A descendant that restores the base (deletes dependency output) must not
    // disappear from changed_paths merely because base-to-anchor diff is empty.
    git(path, &["rm", "dependency.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "restore base",
        ],
    );
    let reverted = git(path, &["rev-parse", "HEAD"]);
    git(path, &["update-ref", work_ref, &reverted]);
    let proof = manager
        .verify_candidate(
            url,
            "refs/heads/main",
            &base,
            work_ref,
            &reverted,
            &[dependency],
        )
        .await
        .unwrap();
    assert!(proof.changed_paths.contains(&"dependency.txt".to_owned()));
    assert!(!proof.inherited_paths.contains(&"dependency.txt".to_owned()));
}

#[tokio::test]
async fn trusted_local_no_effect_proof_rejects_move_then_revert_and_missing_log() {
    use co_partner_infrastructure::TrustedDelivery;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let url = "https://example.invalid/local";
    git(dir.path(), &["init", "--initial-branch=main"]);
    git(
        dir.path(),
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
    let base = git(dir.path(), &["rev-parse", "HEAD"]);
    git(dir.path(), &["checkout", "--detach", &base]);
    git(
        dir.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "candidate",
        ],
    );
    let candidate = git(dir.path(), &["rev-parse", "HEAD"]);
    git(dir.path(), &["remote", "add", "origin", url]);
    let m = LocalGitManager::new(url.into(), dir.path().into()).unwrap();
    let token = m
        .capture_no_effect_token(url, "refs/heads/main", &base, &candidate)
        .await
        .unwrap()
        .unwrap();
    assert!(m
        .verify_no_effect(url, "refs/heads/main", &base, &candidate, &token)
        .await
        .is_ok());
    git(
        dir.path(),
        &["update-ref", "refs/heads/main", &candidate, &base],
    );
    assert!(m
        .verify_no_effect(url, "refs/heads/main", &base, &candidate, &token)
        .await
        .is_err());
    git(
        dir.path(),
        &["update-ref", "refs/heads/main", &base, &candidate],
    );
    assert!(m
        .verify_no_effect(url, "refs/heads/main", &base, &candidate, &token)
        .await
        .is_err());
    std::fs::remove_file(dir.path().join(".git/logs/refs/heads/main")).unwrap();
    assert!(m
        .verify_no_effect(url, "refs/heads/main", &base, &candidate, &token)
        .await
        .is_err());
}
