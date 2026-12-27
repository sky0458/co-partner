WITH permitted AS (
 SELECT DISTINCT project_id FROM project_members WHERE principal_id=?1 AND revoked_at_ms IS NULL AND (?4 IS NULL OR project_id=?4)
),
latest_runs AS MATERIALIZED (
 SELECT r.id AS req_id, r.project_id, p.name AS project_name, v.title AS req_title,
  run.id AS run_id, run.revision AS run_revision, run.state AS run_state, run.updated_at_ms AS run_updated
 -- 从成员可见项目的活跃运行索引出发，不为没有运行的草稿逐条查最新轮次。
 FROM permitted pm
 CROSS JOIN requirement_runs run ON run.project_id=pm.project_id AND run.state IN ('ACTIVE','PAUSED','CANCELLING')
 CROSS JOIN requirements r ON r.id=run.requirement_id AND r.project_id=pm.project_id AND r.head_version=run.requirement_version AND r.archived_at_ms IS NULL
 CROSS JOIN projects p ON p.id=r.project_id
 CROSS JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version)
 WHERE run.id=(
  SELECT u.id FROM requirement_runs u
  WHERE u.project_id=r.project_id AND u.requirement_id=r.id AND u.requirement_version=r.head_version
  ORDER BY run_no DESC LIMIT 1
 )
),
entries(priority, kind, at_ms, row_id, payload) AS (
 SELECT 1, 'reconcile', coalesce(e.ended_at_ms, e.leased_at_ms), 'rec:'||e.id, json_object(
  'id','rec:'||e.id,'kind','reconcile','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,'itemId',wi.id,
  'executionId',e.id,'phase',wi.phase,'state',e.state,'agentLabel',pr.display_name,
  'candidateEpoch',CAST(e.candidate_epoch AS TEXT),'candidateSha',e.candidate_sha,
  'external',e.external_ref IS NOT NULL,'at',coalesce(e.ended_at_ms,e.leased_at_ms)
 )
 FROM latest_runs lr
 JOIN work_items wi ON wi.project_id=lr.project_id AND wi.run_id=lr.run_id
 JOIN executions e ON e.project_id=wi.project_id AND e.work_item_id=wi.id AND e.reconciliation_state='PENDING'
 JOIN principals pr ON pr.id=e.principal_id

 UNION ALL
 SELECT 2, 'decision', d.created_at_ms, 'dec:'||d.id, json_object(
  'id','dec:'||d.id,'kind','decision','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,'itemId',d.work_item_id,
  'decisionId',d.id,'revision',CAST(d.revision AS TEXT),'question',d.question,
  'options',json(d.options_json),'allowFreeText',d.allow_free_text,'at',d.created_at_ms
 )
 FROM latest_runs lr
 JOIN decisions d ON d.project_id=lr.project_id AND d.run_id=lr.run_id AND d.state='OPEN'

 UNION ALL
 SELECT 3, 'blocked', wi.updated_at_ms, 'blk:'||wi.id, json_object(
  'id','blk:'||wi.id,'kind','blocked','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,'itemId',wi.id,
  'revision',CAST(wi.revision AS TEXT),'phase',wi.phase,'blockReason',wi.block_reason,'at',wi.updated_at_ms
 )
 FROM latest_runs lr
 JOIN work_items wi ON wi.project_id=lr.project_id AND wi.run_id=lr.run_id AND wi.state='BLOCKED'
 WHERE NOT EXISTS(SELECT 1 FROM executions e WHERE e.project_id=wi.project_id AND e.work_item_id=wi.id AND e.reconciliation_state='PENDING')

 UNION ALL
 SELECT 4, 'review', wi.updated_at_ms, 'rev:'||wi.id, json_object(
  'id','rev:'||wi.id,'kind','review','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,'itemId',wi.id,
  'candidateSha',wi.candidate_sha,'at',wi.updated_at_ms
 )
 FROM latest_runs lr
 JOIN work_items wi ON wi.project_id=lr.project_id AND wi.run_id=lr.run_id
 WHERE lr.run_state='ACTIVE' AND wi.phase='REVIEW' AND wi.state='QUEUED' AND wi.candidate_sha IS NOT NULL

 UNION ALL
 SELECT 5, 'paused', lr.run_updated, 'pau:run:'||lr.run_id, json_object(
  'id','pau:run:'||lr.run_id,'kind','paused','scope','run','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,
  'runRevision',CAST(lr.run_revision AS TEXT),'at',lr.run_updated
 )
 FROM latest_runs lr
 WHERE lr.run_state='PAUSED'

 UNION ALL
 SELECT 5, 'paused', wi.updated_at_ms, 'pau:item:'||wi.id, json_object(
  'id','pau:item:'||wi.id,'kind','paused','scope','item','projectId',lr.project_id,'projectName',lr.project_name,
  'requirementId',lr.req_id,'requirementTitle',lr.req_title,'runId',lr.run_id,'itemId',wi.id,
  'itemRevision',CAST(wi.revision AS TEXT),'phase',wi.phase,'at',wi.updated_at_ms
 )
 FROM latest_runs lr
 JOIN work_items wi ON wi.project_id=lr.project_id AND wi.run_id=lr.run_id
 WHERE lr.run_state='ACTIVE' AND wi.state='PAUSED'
),
picked AS (
 SELECT payload FROM entries ORDER BY priority ASC, at_ms DESC, row_id ASC LIMIT ?2 OFFSET ?3
)
SELECT json_object(
 'rows',json((SELECT json_group_array(json(payload)) FROM picked)),
 'meta',json_object(
  'total',(SELECT count(*) FROM entries),
  'counts',json((SELECT json_group_object(kind,n) FROM (SELECT kind,count(*) n FROM entries GROUP BY kind)))
 )
)
