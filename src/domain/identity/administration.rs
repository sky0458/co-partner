//! Web administration commands share a single authenticated write and one-shot receipt.
use super::*;
use crate::contracts::web_admin::{IdentityEnvelope, IdentityMutation};
use crate::repository::AdminCommand;

impl IdentityDomain {
    /// Authenticate before reading the receipt. A rotation succeeds only if both
    /// the old credential change and the replacement can be recorded together.
    pub async fn identity_mutate(
        &self,
        token: &str,
        cmd: IdentityEnvelope,
    ) -> IdentityResult<Value> {
        let store = self
            .identity
            .as_ref()
            .ok_or(IdentityError::TemporarilyUnavailable)?;
        let mut write = match store.begin_admin(token, &cmd).await? {
            AdminCommand::Replay(value) => return Ok(value),
            AdminCommand::Conflict => return Err(IdentityError::InvalidRequest),
            AdminCommand::New(write) => write,
        };
        let result = match cmd.command {
            IdentityMutation::CreateExecutor { display } => {
                let id = Uuid::new_v4().to_string();
                write.insert_executor(&id, &display).await?;
                json!({"id":id})
            }
            IdentityMutation::Rename { id, display } => {
                write.rename(&id, &display).await?;
                json!({"ok":true})
            }
            IdentityMutation::InviteClient {
                actor_id,
                read_only,
            } => write.invite(&actor_id, read_only).await?,
            IdentityMutation::RevokeClientInvitation { id } => {
                write.revoke_invitation(&id).await?;
                json!({"ok":true})
            }
            IdentityMutation::DisableClient { id } => {
                write.disable_client(&id).await?;
                json!({"ok":true})
            }
            IdentityMutation::CreateKey {
                client_id,
                label,
                expires_sec,
            } => {
                write
                    .issue_key(&client_id, &label, expires_sec, None)
                    .await?
            }
            IdentityMutation::RotateKey {
                client_id,
                id,
                label,
                expires_sec,
                grace_seconds,
            } => {
                match grace_seconds {
                    None | Some(0) => write.retire_key(&client_id, &id).await?,
                    Some(grace @ 1..=604_800) => write.shorten_key(&client_id, &id, grace).await?,
                    Some(_) => return Err(IdentityError::InvalidRequest),
                }
                write
                    .issue_key(&client_id, &label, expires_sec, Some(&id))
                    .await?
            }
            IdentityMutation::RevokeKey { client_id, id } => {
                write.retire_key(&client_id, &id).await?;
                write.record_revocation(&client_id, &id).await?;
                json!({"ok":true})
            }
            IdentityMutation::DeleteKey { client_id, id } => {
                write.delete_key(&client_id, &id).await?;
                json!({"ok":true})
            }
        };
        write.finish(&result).await?;
        Ok(result)
    }
}
