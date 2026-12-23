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
