use super::*;

/// Audit invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct AuditDomain {
    pub(super) store: Arc<dyn ControlStore>,
}
impl AuditDomain {
    pub async fn audit_list(
        &self,
        actor: &AuthContext,
        input: AuditList,
    ) -> ControlResult<ListPage<AuditEvent>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let after = input
            .after_seq
            .as_ref()
            .map(|v| {
                let n = v.parse::<i64>().map_err(|_| invalid("after_seq"))?;
                if n < 0 || n.to_string() != *v {
                    return Err(invalid("after_seq"));
                }
                Ok(n)
            })
            .transpose()?
            .unwrap_or(0);
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "audit_list",
            &(
                &input.project_id,
                &input.aggregate_type,
                &input.aggregate_id,
                after,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .audit_page(&input, after.max(cursor.position.time), cursor.limit + 1)
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.seq,
                id: String::new(),
            },
            |r| {
                Ok(AuditEvent {
                    seq: r.seq.to_string(),
                    project_id: r.project_id.clone(),
                    aggregate_type: r.aggregate_type.clone(),
                    aggregate_id: r.aggregate_id.clone(),
                    event_type: r.event_type.clone(),
                    actor_id: r.actor_id.clone(),
                    request_id: r.request_id.clone(),
                    occurred_at: dt(r.occurred_at_ms)?,
                    payload: serde_json::from_str(&r.payload_json).map_err(|_| internal())?,
                })
            },
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
