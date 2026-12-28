use super::*;
use crate::contracts::web_admin::WebEnrollment;
#[tokio::test]
async fn signed_web_sessions_have_absolute_life_revocation_and_atomic_identity_binding() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = dir.path().join("synthetic.db");
    let repo = SqliteRepository::open(&path).await.unwrap();
    let origin = "https://web-fixture.example.invalid";
    let auth = LocalIdentityStore::connect(repo.clone(), origin, true)
        .await
        .unwrap();
    let setup = auth.issue_web_setup().await.unwrap();
    let pw = "a synthetic long fixture password";
    let enrolled = auth
        .web_enroll(WebEnrollment {
            code: setup,
            csrf: "transport-check".into(),
            login: "fixture".into(),
            display: "Synthetic fixture".into(),
            password: pw.into(),
        })
        .await
        .unwrap();
    let a = auth.web_login("fixture", pw.into(), None).await.unwrap();
    let b = auth.web_login("fixture", pw.into(), None).await.unwrap();
    assert_ne!(a.info.session_id, b.info.session_id);
    assert!(auth.web_validate(&a.token).await.unwrap().admin);
    assert!(auth.verify_key(&a.token).await.is_err());
    assert!(auth.web_validate("cpac_fixture").await.is_err());
    let (kid, key): (String, Vec<u8>) =
        sqlx::query_as("SELECT key_id,signing_key FROM web_jwt_signing")
            .fetch_one(&repo.pool)
            .await
            .unwrap();
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_aud = false;
    let mut c = decode::<Claims>(&a.token, &DecodingKey::from_secret(&key), &validation)
        .unwrap()
        .claims;
    assert_eq!(c.exp - c.iat, LIFE);
    let mut header = Header::new(Algorithm::HS256);
    header.typ = Some(KIND.into());
    header.kid = Some(kid.clone());
    let old_aud = c.aud.clone();
    c.aud = "https://wrong.invalid/ui".into();
    let bad = encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap();
    assert!(auth.web_validate(&bad).await.is_err());
    c.aud = old_aud;
    c.iat += 86400;
    c.exp += 86400;
    assert!(auth
        .web_validate(&encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap())
        .await
        .is_err());
    c.iat = time().unwrap() - LIFE - 1;
    c.exp = c.iat + LIFE;
    assert!(auth
        .web_validate(&encode(&header, &c, &EncodingKey::from_secret(&key)).unwrap())
        .await
        .is_err());
    let row: (String, String) =
        sqlx::query_as("SELECT jti_digest,csrf_digest FROM web_jwt_sessions WHERE id=?")
            .bind(&a.info.session_id)
            .fetch_one(&repo.pool)
            .await
            .unwrap();
    assert_eq!((row.0, row.1), (digest(&c.jti), digest(&c.csrf)));
    assert!(!auth.web_revoke(&a.token, &b.info.session_id).await.unwrap());
    assert!(auth.web_validate(&b.token).await.is_err());
    let revoked: Option<i64> =
        sqlx::query_scalar("SELECT revoked_sec FROM web_jwt_sessions WHERE id=?")
            .bind(&b.info.session_id)
            .fetch_one(&repo.pool)
            .await
            .unwrap();
    assert!(revoked.is_some());
    let reopened = LocalIdentityStore::connect(repo.clone(), origin, false)
        .await
        .unwrap();
    assert!(reopened.web_validate(&a.token).await.is_ok());
    assert!(reopened.web_validate(&b.token).await.is_err());
    assert!(reopened
        .web_rotate(&a.token, "wrong fixture password".into())
        .await
        .is_err());
    assert!(reopened.web_validate(&a.token).await.is_ok());
    reopened.web_rotate(&a.token, pw.into()).await.unwrap();
    assert!(reopened.web_validate(&a.token).await.is_err());
    let new_key: String = sqlx::query_scalar("SELECT key_id FROM web_jwt_signing")
        .fetch_one(&repo.pool)
        .await
        .unwrap();
    assert_ne!(kid, new_key);
    let c = reopened
        .web_login("fixture", pw.into(), None)
        .await
        .unwrap();
    assert_eq!(c.info.principal_id, enrolled.principal_id);
    reopened
        .change_authenticated(
            &enrolled.principal_id,
            &c.info.session_id,
            pw.into(),
            "a different fixture password".into(),
        )
        .await
        .unwrap();
    assert!(reopened.web_validate(&c.token).await.is_err());
    assert!(reopened
        .change_authenticated(
            &enrolled.principal_id,
            &c.info.session_id,
            "a different fixture password".into(),
            "another fixture password".into()
        )
        .await
        .is_err());
    assert!(reopened
        .web_login("fixture", pw.into(), None)
        .await
        .is_err());
    let d = reopened
        .web_login("fixture", "a different fixture password".into(), None)
        .await
        .unwrap();
    reopened.restore_lock().await.unwrap();
    assert!(reopened.web_validate(&d.token).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM web_jwt_signing")
            .fetch_one(&repo.pool)
            .await
            .unwrap(),
        0
    );
}
