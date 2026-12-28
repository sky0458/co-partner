use super::*;

/// Session access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait SessionRepository: Send {
    async fn web_session_current(
        &mut self,
        sid: &str,
        principal: &str,
        admin: bool,
        now: i64,
    ) -> ControlResult<bool>;
    async fn revoke_web_sessions(
        &mut self,
        target: &str,
        actor: &str,
        reason: &str,
        now: i64,
    ) -> ControlResult<()>;

    async fn native_admin_current(
        &mut self,
        principal: &str,
        issuer: &str,
    ) -> ControlResult<Option<bool>>;
    async fn principal_disable_facts(
        &mut self,
        administrator: &str,
        target: &str,
    ) -> ControlResult<PrincipalDisableFacts>;
    async fn web_principal_disable(&mut self, target: &str, now: i64) -> ControlResult<bool>;
}

#[async_trait]
impl SessionRepository for SqliteTransaction {
    async fn web_session_current(
        &mut self,
        sid: &str,
        principal: &str,
        admin: bool,
        now: i64,
    ) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM web_jwt_sessions s JOIN identity_accounts a ON a.principal_id=s.principal_id JOIN principals p ON p.id=a.principal_id JOIN web_jwt_signing k ON k.singleton=1 AND k.key_id=s.key_id WHERE s.id=? AND s.principal_id=? AND p.kind='HUMAN' AND p.enabled=1 AND a.enabled=1 AND a.restore_locked=0 AND (p.issuer=(SELECT issuer FROM identity_configuration WHERE singleton=1) OR (a.is_admin=0 AND EXISTS(SELECT 1 FROM identity_admin_events e WHERE e.principal_id=p.id AND e.event_name='OWNER_BIND') AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=p.id AND m.role='OWNER' AND m.revoked_at_ms IS NULL))) AND a.credential_revision=s.credential_revision AND a.is_admin=s.is_admin AND s.is_admin=? AND s.revoked_sec IS NULL AND s.created_sec<=? AND s.expires_sec>?)").bind(sid).bind(principal).bind(admin).bind(now).bind(now).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn revoke_web_sessions(
        &mut self,
        target: &str,
        actor: &str,
        reason: &str,
        now: i64,
    ) -> ControlResult<()> {
        let n=sqlx::query("UPDATE web_jwt_sessions SET revoked_sec=?,revoke_reason=? WHERE principal_id=? AND revoked_sec IS NULL").bind(now).bind(reason).bind(target).execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        if n > 0 {
            // SQLite randomblob is unnecessary for authentication; this is a unique audit id.
            sqlx::query("INSERT INTO web_jwt_events(id,actor_id,target_id,event_name,created_at_ms) VALUES(?,?,?,?,?)").bind(uuid::Uuid::new_v4().to_string()).bind(actor).bind(target).bind(reason).bind(now*1000).execute(&mut *self.tx).await.map_err(storage)?;
        }
        Ok(())
    }
    async fn native_admin_current(
        &mut self,
        principal: &str,
        issuer: &str,
    ) -> ControlResult<Option<bool>> {
        let state:Option<Option<bool>>=sqlx::query_scalar("SELECT CASE WHEN p.issuer=? THEN EXISTS(SELECT 1 FROM identity_accounts a WHERE a.principal_id=p.id AND a.enabled=1 AND a.is_admin=1 AND a.restore_locked=0) ELSE NULL END FROM principals p WHERE p.id=? AND p.kind='HUMAN' AND p.enabled=1").bind(issuer).bind(principal).fetch_optional(&mut *self.tx).await.map_err(storage)?;
        Ok(state.flatten())
    }

    async fn principal_disable_facts(
        &mut self,
        administrator: &str,
        target: &str,
    ) -> ControlResult<PrincipalDisableFacts> {
        let row = sqlx::query(
            "SELECT
                EXISTS(SELECT 1 FROM identity_accounts a JOIN principals p ON p.id=a.principal_id
                       WHERE a.principal_id=?1 AND a.is_admin=1 AND a.enabled=1 AND a.restore_locked=0
                         AND p.enabled=1 AND p.kind='HUMAN') AS administrator_active,
                EXISTS(SELECT 1 FROM principals WHERE id=?2 AND kind IN ('HUMAN','EXECUTOR')
                         AND enabled=1) AS target_active,
                EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=?2
                         AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND NOT EXISTS(
                           SELECT 1 FROM project_members n JOIN principals u ON u.id=n.principal_id
                           JOIN identity_accounts oa ON oa.principal_id=u.id AND oa.enabled=1 AND oa.restore_locked=0
                           WHERE n.project_id=m.project_id AND n.role='OWNER' AND n.revoked_at_ms IS NULL
                             AND u.enabled=1 AND u.kind='HUMAN' AND u.id<>?2)) AS projects_without_other_owner,
                EXISTS(SELECT 1 FROM identity_accounts a WHERE a.principal_id=?2
                         AND a.is_admin=1 AND a.enabled=1 AND NOT EXISTS(
                           SELECT 1 FROM identity_accounts n JOIN principals p ON p.id=n.principal_id
                           WHERE n.is_admin=1 AND n.enabled=1 AND n.restore_locked=0
                             AND p.enabled=1 AND p.kind='HUMAN' AND n.principal_id<>?2)) AS last_administrator"
        ).bind(administrator).bind(target).fetch_one(&mut *self.tx).await.map_err(storage)?;
        record!(
            row,
            PrincipalDisableFacts,
            administrator_active,
            target_active,
            projects_without_other_owner,
            last_administrator
        )
    }
    async fn web_principal_disable(&mut self, target: &str, now: i64) -> ControlResult<bool> {
        let n=sqlx::query("UPDATE principals SET enabled=0 WHERE id=? AND enabled=1 AND kind IN ('HUMAN','EXECUTOR')").bind(target).execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        if n != 1 {
            return Ok(false);
        }
        sqlx::query("UPDATE identity_accounts SET enabled=0 WHERE principal_id=?")
            .bind(target)
            .execute(&mut *self.tx)
            .await
            .map_err(storage)?;
        sqlx::query("UPDATE mcp_clients SET revoked_sec=?,receipt_digest=NULL,receipt_expires_sec=NULL WHERE invitation_id IN(SELECT id FROM mcp_invitations WHERE actor_id=? OR grantor_id=?) AND revoked_sec IS NULL")
        .bind(now/1000).bind(target).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        sqlx::query("UPDATE mcp_invitations SET revoked_sec=? WHERE (actor_id=? OR grantor_id=?) AND revoked_sec IS NULL").bind(now/1000).bind(target).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        sqlx::query("UPDATE identity_web_invites SET revoked_sec=? WHERE invited_by=? AND revoked_sec IS NULL AND consumed_sec IS NULL").bind(now/1000).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(true)
    }
}
