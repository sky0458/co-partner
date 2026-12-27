WITH permitted AS (
 SELECT DISTINCT project_id FROM project_members WHERE principal_id=?1 AND revoked_at_ms IS NULL AND (?2 IS NULL OR project_id=?2)
), __MATCHES__ records AS MATERIALIZED (
 SELECT r.id,r.project_id,p.name AS project,v.title,v.priority,r.head_version,r.updated_at_ms,run.id AS run_id,
 run.id IS NOT NULL AND (EXISTS(SELECT 1 FROM work_items wi WHERE wi.run_id=run.id AND wi.project_id=r.project_id AND (wi.state IN ('BLOCKED','NEEDS_INPUT') OR wi.block_reason IS NOT NULL)) OR EXISTS(SELECT 1 FROM decisions d WHERE d.run_id=run.id AND d.project_id=r.project_id AND d.state='OPEN')) AS attention,
 CASE WHEN run.id IS NULL THEN 'DRAFT' WHEN run.state='ACTIVE' AND NOT EXISTS(
  SELECT 1 FROM work_items wi JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id WHERE wi.run_id=run.id AND wi.project_id=r.project_id
 ) THEN 'READY' ELSE run.state END AS status
 FROM __SOURCE__ CROSS JOIN projects p ON p.id=r.project_id
 CROSS JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version)
 LEFT JOIN requirement_runs run ON run.id=(SELECT u.id FROM requirement_runs u WHERE u.project_id=r.project_id AND u.requirement_id=r.id AND u.requirement_version=r.head_version ORDER BY run_no DESC LIMIT 1)
 WHERE r.archived_at_ms IS NULL AND (?3 IS NULL OR v.priority=?3)
 AND (?5 IS NULL OR EXISTS(SELECT 1 FROM work_items wi JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id WHERE wi.run_id=run.id AND wi.project_id=r.project_id AND e.principal_id=?5))
), filtered AS MATERIALIZED (SELECT * FROM records WHERE (?6 IS NULL OR status=?6 OR (?6='ATTENTION' AND attention)))
,
picked AS MATERIALIZED(SELECT * FROM filtered ORDER BY __ORDER__ LIMIT ?7 OFFSET ?8),
display AS (SELECT picked.*,
(SELECT group_concat(phase,' / ') FROM (SELECT DISTINCT wi.phase FROM work_items wi WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id AND wi.state NOT IN ('DONE','CANCELLED') ORDER BY wi.phase)) AS phases,
 (SELECT json_object('first',MIN(p2.display_name),'count',COUNT(DISTINCT p2.id)) FROM work_items wi JOIN executions e ON e.work_item_id=wi.id AND e.project_id=wi.project_id JOIN principals p2 ON p2.id=e.principal_id WHERE wi.run_id=picked.run_id AND wi.project_id=picked.project_id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?9) AS active_agents FROM picked)
SELECT json_object('rows',json((SELECT json_group_array(json_object('id',id,'projectId',project_id,'project',project,'title',title,'priority',priority,'status',status,'version',head_version,'updated',updated_at_ms,'run',run_id,'attention',attention,'phases',phases,'agents',json_extract(active_agents,'$.first'),'agentCount',json_extract(active_agents,'$.count'))) FROM display)), 'meta',json_object('total',(SELECT count(*) FROM filtered),'attention',(SELECT count(*) FROM records WHERE attention),'counts',json((SELECT json_group_object(status,n) FROM (SELECT status,count(*) n FROM records GROUP BY status)))))
