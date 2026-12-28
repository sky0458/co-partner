//! Native identity writes through the same domain used by the Web controller.
use co_partner::{
    contracts::{
        identity::{ClientRegistration, IdentityError as E},
        observer::Observation,
        web_admin::*,
    },
    domain::DomainConfig,
    repository::{LocalIdentityStore, SqliteRepository},
};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

#[tokio::test]
async fn rotate_key_with_grace_period_keeps_old_key_valid_until_deadline() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let repo = SqliteRepository::open(&dir.path().join("grace.sqlite"))
        .await
        .unwrap();
    let auth = LocalIdentityStore::connect(repo.clone(), "https://grace.example.invalid", true)
        .await
        .unwrap();
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("grace.sqlite")),
    )
    .await
    .unwrap();
    let identity = DomainConfig::new(Arc::new(repo))
        .with_identity(Arc::new(auth.clone()))
        .identity();
    let setup = auth.issue_web_setup().await.unwrap();
    auth.web_enroll(WebEnrollment {
        code: setup,
        csrf: "test".into(),
        login: "admin".into(),
        display: "Admin".into(),
        password: "fixture-long-random-password".into(),
    })
    .await
    .unwrap();
    let login = auth
        .web_login("admin", "fixture-long-random-password".into(), None)
        .await
        .unwrap();
    let exec = identity
        .identity_mutate(
            &login.token,
            IdentityEnvelope {
                operation_id: Uuid::new_v4().to_string(),
                command: IdentityMutation::CreateExecutor {
                    display: "Dev Agent".into(),
                },
            },
        )
        .await
        .unwrap();
    let actor_id = exec["id"].as_str().unwrap().to_string();
    let inv = identity
        .identity_mutate(
            &login.token,
            IdentityEnvelope {
                operation_id: Uuid::new_v4().to_string(),
                command: IdentityMutation::InviteClient {
                    actor_id: actor_id.clone(),
                    read_only: false,
                },
            },
        )
        .await
        .unwrap();
    let raw_inv = inv["invitation_url"]
        .as_str()
        .unwrap()
        .split("#invite=")
        .nth(1)
        .unwrap()
        .to_string();
    let reg = auth
        .register_access_client(ClientRegistration {
            invitation: raw_inv,
            name: "Dev CLI".into(),
            version: "1.0".into(),
            defer_key: false,
        })
        .await
        .unwrap();
    let client_id = reg["client_id"].as_str().unwrap().to_string();
    let old_key_id = reg["key"]["id"].as_str().unwrap().to_string();
    let old_secret = reg["key"]["access_key"].as_str().unwrap().to_string();

    // Reject negative or >7d grace period.
    assert!(matches!(
        identity
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: Uuid::new_v4().to_string(),
                    command: IdentityMutation::RotateKey {
                        client_id: client_id.clone(),
                        id: old_key_id.clone(),
                        label: "Rotated".into(),
                        expires_sec: None,
                        grace_seconds: Some(-10),
                    },
                },
            )
            .await,
        Err(E::InvalidRequest)
    ));

    // If the replacement fails after revocation, the old key and receipt must roll back.
    let operation_id = Uuid::new_v4().to_string();
    assert!(matches!(
        identity
            .identity_mutate(
                &login.token,
                IdentityEnvelope {
                    operation_id: operation_id.clone(),
                    command: IdentityMutation::RotateKey {
                        client_id: client_id.clone(),
                        id: old_key_id.clone(),
                        label: "".into(),
                        expires_sec: None,
                        grace_seconds: None,
                    },
                }
            )
            .await,
        Err(E::InvalidRequest)
    ));
    assert!(auth.verify_key(&old_secret).await.is_ok());

    // Rotate with 1 hour grace period.
    let rotated = identity
        .identity_mutate(
            &login.token,
            IdentityEnvelope {
                operation_id,
                command: IdentityMutation::RotateKey {
                    client_id: client_id.clone(),
                    id: old_key_id.clone(),
                    label: "Rotated 90d".into(),
                    expires_sec: Some(chrono::Utc::now().timestamp() + 90 * 86400),
                    grace_seconds: Some(3600),
                },
            },
        )
        .await
        .unwrap();
    let new_key_id = rotated["id"].as_str().unwrap().to_string();
    let new_secret = rotated["access_key"].as_str().unwrap().to_string();

    // Both old (in grace) and new keys authenticate during grace window.
    assert_eq!(
        auth.verify_key(&old_secret).await.unwrap().principal_id,
        actor_id
    );
    assert_eq!(
        auth.verify_key(&new_secret).await.unwrap().principal_id,
        actor_id
    );

    // ManageKeys flags old key as inGrace=true and new key as inGrace=false.
    let keys_q: Observation = serde_json::from_value(json!({"topic":"manageKeys"})).unwrap();
    let keys_page = auth
        .management_read(
            &login.info.session_id,
            &login.info.principal_id,
            true,
            &keys_q,
        )
        .await
        .unwrap();
    let old_row = keys_page
        .rows
        .iter()
        .find(|r| r["id"] == old_key_id)
        .unwrap();
    let new_row = keys_page
        .rows
        .iter()
        .find(|r| r["id"] == new_key_id)
        .unwrap();
    assert_eq!(old_row["inGrace"], json!(1));
    assert_eq!(new_row["inGrace"], json!(0));

    // Old key in grace does NOT trigger expiring_keys_inbox warning.
    let (inbox_keys, _) = auth
        .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 100, 0)
        .await
        .unwrap();
    assert!(inbox_keys.is_empty());

    // Simulate grace expiry: old key fails authentication immediately.
    sqlx::query("UPDATE mcp_access_keys SET created_sec=1, expires_sec=2 WHERE id=?")
        .bind(&old_key_id)
        .execute(&db)
        .await
        .unwrap();
    assert!(auth.verify_key(&old_secret).await.is_err());
    assert_eq!(
        auth.verify_key(&new_secret).await.unwrap().principal_id,
        actor_id
    );

    // Rotate new key with grace_seconds = Some(0) revokes immediately.
    let rotated2 = identity
        .identity_mutate(
            &login.token,
            IdentityEnvelope {
                operation_id: Uuid::new_v4().to_string(),
                command: IdentityMutation::RotateKey {
                    client_id: client_id.clone(),
                    id: new_key_id,
                    label: "Immediate".into(),
                    expires_sec: Some(chrono::Utc::now().timestamp() + 3 * 86400),
                    grace_seconds: Some(0),
                },
            },
        )
        .await
        .unwrap();
    assert!(auth.verify_key(&new_secret).await.is_err());
    assert!(auth
        .verify_key(rotated2["access_key"].as_str().unwrap())
        .await
        .is_ok());
    // Expiring within 3 days appears in expiring_keys_inbox.
    let (inbox_keys, _) = auth
        .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 100, 0)
        .await
        .unwrap();
    assert_eq!(inbox_keys.len(), 1);
    assert_eq!(inbox_keys[0]["keyId"], rotated2["id"]);
    // Synthetic public IDs and test-only digests in the isolated file database.
    for n in 0..53 {
        sqlx::query("INSERT INTO mcp_access_keys(id,client_id,digest,label,created_sec,expires_sec) VALUES(?,?,?,?,?,?)")
                .bind(format!("warn-{n:02}")).bind(&client_id).bind(format!("{n:064x}")).bind("Fixture").bind(1).bind(chrono::Utc::now().timestamp()+3600)
                .execute(&db).await.unwrap();
    }
    let mut ids = std::collections::BTreeSet::new();
    for offset in [0, 20, 40, 60] {
        let (rows, total) = auth
            .expiring_keys_page(&login.info.session_id, &login.info.principal_id, 20, offset)
            .await
            .unwrap();
        assert_eq!(total, 54);
        for row in rows {
            assert!(ids.insert(row["keyId"].as_str().unwrap().to_owned()));
        }
    }
    assert_eq!(ids.len(), 54);
}
