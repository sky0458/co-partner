WITH permitted AS (
 SELECT DISTINCT project_id FROM project_members WHERE principal_id=?1 AND revoked_at_ms IS NULL AND (?2 IS NULL OR project_id=?2)
), __MATCHES__ records AS MATERIALIZED (
 SELECT r.id,r.project_id,p.name AS project,p.slug AS project_slug,v.title,v.priority,r.head_version,r.revision,r.updated_at_ms,r.archived_at_ms IS NOT NULL AS archived,
 run.id AS run_id,run.revision AS run_revision,run.state AS run_state,
 json_type(fp.policy_json,'$.workflow') IS 'object' AS native_flow,
 c.id IS NULL AND run.id IS NOT NULL AND (
  run.state='PAUSED'
  OR EXISTS(SELECT 1 FROM work_items wi WHERE wi.run_id=run.id AND wi.project_id=r.project_id AND (wi.state IN ('BLOCKED','NEEDS_INPUT','PAUSED','RETRY_WAIT') OR wi.block_reason IS NOT NULL))
  OR EXISTS(SELECT 1 FROM decisions d WHERE d.run_id=run.id AND d.project_id=r.project_id AND d.state='OPEN')
  OR EXISTS(SELECT 1 FROM executions e JOIN work_items wi ON wi.project_id=e.project_id AND wi.id=e.work_item_id WHERE wi.run_id=run.id AND e.project_id=r.project_id AND e.reconciliation_state='PENDING')
 ) AS attention,
 CASE WHEN c.id IS NOT NULL THEN c.disposition WHEN run.id IS NULL THEN 'DRAFT' WHEN run.state='ACTIVE' AND NOT EXISTS(
  SELECT 1 FROM work_items wi JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id WHERE wi.run_id=run.id AND wi.project_id=r.project_id
 ) THEN 'READY' ELSE run.state END AS status,
 CASE
  WHEN c.id IS NOT NULL THEN 'DONE'
  WHEN run.id IS NULL OR run.state='CANCELLED' THEN 'TODO'
  WHEN run.state='DONE' THEN 'DONE'
  ELSE coalesce((
   SELECT phase FROM (
    SELECT wi.phase,wi.id,
     CASE wi.phase WHEN 'DEVELOP' THEN 1
      WHEN 'VALIDATE' THEN 2 + (json_type(fp.policy_json,'$.workflow') IS 'object')
      WHEN 'REVIEW' THEN 3 - (json_type(fp.policy_json,'$.workflow') IS 'object')
      WHEN 'DELIVER' THEN 4 ELSE 5 END AS phase_rank
    FROM work_items wi
    WHERE wi.project_id=r.project_id AND wi.run_id=run.id AND wi.state NOT IN ('DONE','CANCELLED')
    ORDER BY phase_rank,wi.id LIMIT 1
   )
  ),'DELIVER')
 END AS stage
 FROM __SOURCE__ CROSS JOIN projects p ON p.id=r.project_id
 CROSS JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version)
 LEFT JOIN requirement_runs run ON run.id=(SELECT u.id FROM requirement_runs u WHERE u.project_id=r.project_id AND u.requirement_id=r.id AND u.requirement_version=r.head_version ORDER BY run_no DESC LIMIT 1)
 LEFT JOIN project_policies fp ON fp.project_id=run.project_id AND fp.version=run.policy_version
 LEFT JOIN requirement_external_closures c ON (c.project_id,c.requirement_id,c.requirement_version)=(r.project_id,r.id,r.head_version)
 WHERE (?10 OR r.archived_at_ms IS NULL)
 AND (?3 IS NULL OR v.priority=?3)
 AND (?11 IS NULL OR (?11='HIGH' AND v.priority>=70) OR (?11='MEDIUM' AND v.priority>=40 AND v.priority<70) OR (?11='LOW' AND v.priority<40))
 AND (?5 IS NULL OR EXISTS(SELECT 1 FROM work_items wi JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id WHERE wi.run_id=run.id AND wi.project_id=r.project_id AND e.principal_id=?5))
), filtered AS MATERIALIZED (
 SELECT * FROM records
 WHERE __FACET_FILTER__
),
__PICK__,
facets AS MATERIALIZED (
 SELECT status,stage,attention,count(*) n FROM records GROUP BY status,stage,attention
 __DRAFT_SUPPLEMENT__
),
selected_facets AS (SELECT * FROM facets WHERE __FACET_FILTER__),
display AS (
 SELECT picked.*,
 (SELECT group_concat(phase,' / ') FROM (
   SELECT DISTINCT wi.phase,CASE wi.phase WHEN 'DEVELOP' THEN 1
     WHEN 'VALIDATE' THEN 2 + picked.native_flow WHEN 'REVIEW' THEN 3 - picked.native_flow
     WHEN 'DELIVER' THEN 4 ELSE 5 END AS phase_rank
   FROM work_items wi WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id AND wi.state NOT IN ('DONE','CANCELLED')
   ORDER BY phase_rank
 )) AS phases,
 (SELECT wi.state FROM work_items wi WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id AND wi.phase=picked.stage ORDER BY CASE wi.state WHEN 'BLOCKED' THEN 1 WHEN 'NEEDS_INPUT' THEN 2 WHEN 'PAUSED' THEN 3 WHEN 'RETRY_WAIT' THEN 4 WHEN 'RUNNING' THEN 5 WHEN 'QUEUED' THEN 6 WHEN 'APPROVED' THEN 7 ELSE 8 END, wi.id LIMIT 1) AS work_state,
 (picked.run_id IS NOT NULL AND EXISTS(SELECT 1 FROM work_items wi JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id WHERE wi.project_id=picked.project_id AND wi.run_id=picked.run_id AND e.reconciliation_state='PENDING')) AS reconcile,
 (SELECT count(*) FROM decisions d WHERE d.project_id=picked.project_id AND d.run_id=picked.run_id AND d.state='OPEN') AS open_decisions,
 coalesce((SELECT json_group_array(json_object('id',aid,'label',alabel,'active',aactive)) FROM (
  SELECT p2.id AS aid, p2.display_name AS alabel,
   MAX(e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?9) AS aactive
  FROM work_items wi
  JOIN executions e ON e.work_item_id=wi.id AND e.project_id=wi.project_id
  JOIN principals p2 ON p2.id=e.principal_id
  WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id
  GROUP BY p2.id, p2.display_name
  ORDER BY aactive DESC, p2.display_name, p2.id LIMIT 5
 )),'[]') AS agent_list,
 (SELECT COUNT(DISTINCT e.principal_id) FROM work_items wi JOIN executions e ON e.work_item_id=wi.id AND e.project_id=wi.project_id WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?9) AS active_count
 FROM picked
)
SELECT json_object(
 'rows',json((SELECT json_group_array(json_object(
  'id',id,'projectId',project_id,'project',project,'projectSlug',project_slug,'title',title,
  'priority',priority,'status',status,'stage',stage,'workState',work_state,
  'revision',CAST(revision AS TEXT),'version',head_version,'updated',updated_at_ms,'archived',archived,
  'run',run_id,'runRevision',CAST(run_revision AS TEXT),'attention',attention,'reconcile',reconcile,
  'openDecisions',open_decisions,'phases',phases,'agents',json(agent_list),'agentCount',active_count
 )) FROM display)),
 'meta',json_object(
  'total',coalesce((SELECT sum(n) FROM selected_facets),0),
  'attention',coalesce((SELECT sum(n) FROM facets WHERE attention),0),
  'counts',json((SELECT json_group_object(status,n) FROM (SELECT status,sum(n) n FROM facets GROUP BY status))),
  'stageCounts',json((SELECT json_group_object(stage,n) FROM (SELECT stage,sum(n) n FROM selected_facets GROUP BY stage)))
 )
)
