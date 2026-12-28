use super::*;

/// Membership access on the caller’s existing SQLite transaction.
#[async_trait]
pub trait MembershipRepository: Send {
    async fn principal_by_subject(
        &mut self,
        issuer: &str,
        subject: &str,
    ) -> ControlResult<Option<Principal>>;
    async fn executor_page(
        &mut self,
        f: &crate::contracts::v1::ExecutorList,
        role: Option<&str>,
        generic_agent: bool,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutorListRow>>;
    async fn principal(&mut self, id: &str) -> ControlResult<Option<Principal>>;
    async fn roles(&mut self, project: &str, principal: &str) -> ControlResult<Vec<String>>;
    async fn executor_profile(
        &mut self,
        principal: &str,
    ) -> ControlResult<Option<ExecutorProfileRow>>;
    async fn insert_executor_profile(&mut self, row: &ExecutorProfileRow) -> ControlResult<()>;
    async fn replace_executor_profile(
        &mut self,
        row: &ExecutorProfileRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn count_enabled_owners(&mut self, project: &str) -> ControlResult<i64>;
    async fn web_native_initialized(&mut self) -> ControlResult<bool>;
    async fn native_login_active(&mut self, principal: &str) -> ControlResult<bool>;
    async fn count_enabled_native_owners(&mut self, project: &str) -> ControlResult<i64>;
    async fn set_member_roles(
        &mut self,
        project: &str,
        principal: &str,
        removed: &[String],
        added: &[String],
        now: i64,
    ) -> ControlResult<()>;
}

#[async_trait]
impl MembershipRepository for SqliteTransaction {
    async fn principal_by_subject(
        &mut self,
        issuer: &str,
        subject: &str,
    ) -> ControlResult<Option<Principal>> {
        sqlx::query(
            "SELECT id,kind,display_name,enabled FROM principals WHERE issuer=? AND subject=?",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(storage)?
        .map(principal_row)
        .transpose()
    }
    async fn executor_page(
        &mut self,
        f: &crate::contracts::v1::ExecutorList,
        role: Option<&str>,
        generic_agent: bool,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutorListRow>> {
        sqlx::query("SELECT p.id AS principal_id,p.display_name,e.engine,e.model_label,e.capabilities_json,(p.enabled AND e.enabled) AS enabled,e.revision,p.created_at_ms FROM principals p JOIN executor_profiles e ON e.principal_id=p.id WHERE p.kind='EXECUTOR' AND EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=? AND m.principal_id=p.id AND m.revoked_at_ms IS NULL AND m.role IN ('DEVELOPER','VALIDATOR','REVIEWER') AND (? IS NULL OR m.role=? OR (? AND m.role='DEVELOPER'))) AND (? IS NULL OR (p.enabled AND e.enabled)=?) AND (p.created_at_ms,p.id)>(?,?) ORDER BY p.created_at_ms,p.id LIMIT ?").bind(&f.project_id).bind(role).bind(role).bind(generic_agent).bind(f.enabled).bind(f.enabled).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ExecutorListRow,principal_id,display_name,engine,model_label,capabilities_json,enabled,revision,created_at_ms)).collect()
    }
    async fn principal(&mut self, id: &str) -> ControlResult<Option<Principal>> {
        sqlx::query("SELECT id,kind,display_name,enabled FROM principals WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(principal_row)
            .transpose()
    }
    async fn roles(&mut self, project: &str, principal: &str) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT role FROM project_members WHERE project_id=? AND principal_id=? AND revoked_at_ms IS NULL ORDER BY role")
            .bind(project).bind(principal).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn executor_profile(
        &mut self,
        principal: &str,
    ) -> ControlResult<Option<ExecutorProfileRow>> {
        sqlx::query("SELECT * FROM executor_profiles WHERE principal_id=?")
            .bind(principal)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|row| {
                record!(
                    row,
                    ExecutorProfileRow,
                    principal_id,
                    engine,
                    model_label,
                    capabilities_json,
                    enabled,
                    revision,
                    updated_at_ms
                )
            })
            .transpose()
    }
    async fn insert_executor_profile(&mut self, r: &ExecutorProfileRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO executor_profiles(principal_id,engine,model_label,capabilities_json,enabled,revision,updated_at_ms) VALUES (?,?,?,?,?,?,?)").bind(&r.principal_id).bind(&r.engine).bind(&r.model_label).bind(&r.capabilities_json).bind(r.enabled).bind(r.revision).bind(r.updated_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn replace_executor_profile(
        &mut self,
        r: &ExecutorProfileRow,
        expected: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executor_profiles SET engine=?,model_label=?,capabilities_json=?,enabled=?,revision=?,updated_at_ms=? WHERE principal_id=? AND revision=?").bind(&r.engine).bind(&r.model_label).bind(&r.capabilities_json).bind(r.enabled).bind(r.revision).bind(r.updated_at_ms).bind(&r.principal_id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn count_enabled_owners(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM project_members m JOIN principals p ON m.principal_id=p.id WHERE m.project_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND p.enabled=1 AND p.kind='HUMAN'").bind(project).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn web_native_initialized(&mut self) -> ControlResult<bool> {
        sqlx::query_scalar(
            "SELECT consumed_sec IS NOT NULL FROM identity_web_setup WHERE singleton=1",
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn native_login_active(&mut self, principal: &str) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM principals p JOIN identity_accounts a ON a.principal_id=p.id WHERE p.id=? AND p.enabled=1 AND p.kind='HUMAN' AND a.enabled=1 AND a.restore_locked=0)").bind(principal).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn count_enabled_native_owners(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM project_members m JOIN principals p ON m.principal_id=p.id JOIN identity_accounts a ON a.principal_id=p.id WHERE m.project_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND p.enabled=1 AND p.kind='HUMAN' AND a.enabled=1 AND a.restore_locked=0").bind(project).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn set_member_roles(
        &mut self,
        project: &str,
        principal: &str,
        removed: &[String],
        added: &[String],
        now: i64,
    ) -> ControlResult<()> {
        for role in removed {
            sqlx::query("UPDATE project_members SET revoked_at_ms=? WHERE project_id=? AND principal_id=? AND role=? AND revoked_at_ms IS NULL").bind(now).bind(project).bind(principal).bind(role).execute(&mut *self.tx).await.map_err(storage)?;
        }
        for role in added {
            sqlx::query("INSERT INTO project_members(project_id,principal_id,role,created_at_ms) VALUES (?,?,?,?) ON CONFLICT(project_id,principal_id,role) DO UPDATE SET revoked_at_ms=NULL").bind(project).bind(principal).bind(role).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        }
        Ok(())
    }
}
