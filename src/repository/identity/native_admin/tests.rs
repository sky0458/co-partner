use super::*;
#[tokio::test]
async fn setup_rotates_only_before_use_and_atomic_first_administrator() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let repo = SqliteRepository::open(&dir.path().join("native.sqlite"))
        .await
        .unwrap();
    let auth = LocalIdentityStore::connect(repo.clone(), "https://setup.example.invalid", true)
        .await
        .unwrap();
    let expired = auth.issue_web_setup().await.unwrap();
    sqlx::query("UPDATE identity_web_setup SET expires_sec=0 WHERE singleton=1")
        .execute(&repo.pool)
        .await
        .unwrap();
    assert!(!auth.web_setup_status().await.unwrap().available);
    let old = auth.issue_web_setup().await.unwrap();
    assert_ne!(expired, old);
    let code = auth.issue_web_setup().await.unwrap();
    assert!(auth.web_setup_status().await.unwrap().available);
    let request = |value: String, login: &str| WebEnrollment {
        code: value,
        csrf: "transport-test-not-used-in-domain".into(),
        login: login.into(),
        display: "Synthetic independent person".into(),
        password: "fixture-long-random-password".into(),
    };
    assert!(matches!(
        auth.web_enroll(request(old, "expired")).await,
        Err(E::AccessDenied)
    ));
    let (a, b) = tokio::join!(
        auth.web_enroll(request(code.clone(), "first")),
        auth.web_enroll(request(code.clone(), "second"))
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(auth.web_setup_status().await.unwrap().initialized);
    assert!(!auth.web_setup_status().await.unwrap().available);
    assert!(matches!(auth.issue_web_setup().await, Err(E::AccessDenied)));
    assert!(matches!(
        auth.web_enroll(request(code, "third")).await,
        Err(E::AccessDenied)
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM identity_accounts WHERE is_admin=1")
        .fetch_one(&repo.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let consumed: Option<String> =
        sqlx::query_scalar("SELECT ticket_digest FROM identity_web_setup WHERE singleton=1")
            .fetch_one(&repo.pool)
            .await
            .unwrap();
    assert!(consumed.is_none());
}
