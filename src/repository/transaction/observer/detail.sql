WITH RECURSIVE subject AS (
 SELECT r.id,r.project_id,p.name AS project_name,p.slug AS project_slug,p.repository_url,p.target_ref,r.external_ref,r.head_version,r.revision,r.archived_at_ms IS NOT NULL AS archived,v.title,v.acceptance_json,v.priority
 FROM requirements r
 JOIN projects p ON p.id=r.project_id
 JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version)
 WHERE r.project_id=?1 AND r.id=?2
), runs AS (SELECT * FROM requirement_runs WHERE project_id=?1 AND requirement_id=?2),
items AS (SELECT i.* FROM work_items i JOIN runs r ON i.run_id=r.id AND i.project_id=r.project_id),
execs AS (SELECT e.* FROM executions e JOIN items w ON w.project_id=e.project_id AND w.id=e.work_item_id),
delivery_rows AS (SELECT d.* FROM deliveries d JOIN runs r ON (r.id,r.project_id)=(d.run_id,d.project_id)),
delivery_ref_pages AS (
 SELECT id,length(target_ref) AS chars,updated_at_ms,1 AS part FROM delivery_rows WHERE length(target_ref)>4096
 UNION ALL SELECT id,chars,updated_at_ms,part+1 FROM delivery_ref_pages WHERE part*4096<chars
),
facts(kind,record_id,at_ms,data) AS (
 SELECT 'requirement',id,0,json_object(
  'id',id,'title',title,'priority',priority,'version',head_version,'revision',CAST(revision AS TEXT),
  'archived',archived,'projectId',project_id,'projectName',project_name,'projectSlug',project_slug,
  'repository',repository_url,'baseRef',CASE WHEN length(CAST(target_ref AS BLOB))<=4096 THEN target_ref ELSE substr(target_ref,1,4096) END,
  'externalRef',external_ref
 ) FROM subject
 UNION ALL SELECT 'criterion',cast(j.key AS TEXT),0,j.value FROM subject s,json_each(s.acceptance_json) j
 UNION ALL SELECT 'version',cast(version AS TEXT),created_at_ms,json_object('version',version,'title',title,'priority',priority) FROM requirement_versions WHERE project_id=?1 AND requirement_id=?2
 UNION ALL SELECT 'externalClosure',c.id,c.recorded_at_ms,json_object(
  'id',c.id,'version',c.requirement_version,'disposition',c.disposition,'reason',c.reason,
  'evidenceRefs',json(c.evidence_refs_json),'occurredAt',c.occurred_at_ms,'recordedAt',c.recorded_at_ms,
  'recordedBy',c.recorded_by,'recordedByLabel',p.display_name,'cancelledRunId',c.cancelled_run_id
 ) FROM requirement_external_closures c JOIN principals p ON p.id=c.recorded_by
 WHERE c.project_id=?1 AND c.requirement_id=?2
 UNION ALL SELECT 'run',r.id,r.updated_at_ms,json_object(
  'id',r.id,'revision',CAST(r.revision AS TEXT),'state',r.state,'baseSha',r.base_sha,
  'baseRef',json_extract(r.repository_base_json,'$.base_ref'),'repository',json_extract(r.repository_base_json,'$.repository_url'),
  'version',r.requirement_version,'runNo',r.run_no,'policyVersion',r.policy_version,
  'workflow',json_extract(p.policy_json,'$.workflow'),'reviewPolicy',json_extract(p.policy_json,'$.review')
 ) FROM runs r JOIN project_policies p ON p.project_id=r.project_id AND p.version=r.policy_version
 UNION ALL SELECT 'item',i.id,i.updated_at_ms,json_object(
  'id',i.id,'revision',CAST(i.revision AS TEXT),'runId',i.run_id,'title',i.title,'phase',i.phase,'state',i.state,
  'blockReason',i.block_reason,'candidateSha',i.candidate_sha,'candidateEpoch',CAST(i.candidate_epoch AS TEXT),
  'attempts',(SELECT count(*) FROM executions e WHERE e.project_id=i.project_id AND e.work_item_id=i.id),
  'agentId',(SELECT e.principal_id FROM executions e WHERE e.project_id=i.project_id AND e.work_item_id=i.id ORDER BY e.leased_at_ms DESC,e.fence DESC LIMIT 1),
  'agentLabel',(SELECT p.display_name FROM executions e JOIN principals p ON p.id=e.principal_id WHERE e.project_id=i.project_id AND e.work_item_id=i.id ORDER BY e.leased_at_ms DESC,e.fence DESC LIMIT 1)
 ) FROM items i
 UNION ALL SELECT 'execution',e.id,coalesce(e.ended_at_ms,e.last_heartbeat_at_ms,e.leased_at_ms),json_object(
  'id',e.id,'itemId',e.work_item_id,'phase',e.phase,'workRef',e.work_ref,'workspacePath',e.workspace_path,
  'workspacePhase',e.workspace_phase,'agentId',e.principal_id,'agent',p.display_name,'engine',e.engine,
  'state',CASE WHEN e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)<=?3 THEN 'LEASE_EXPIRED' ELSE e.state END,
  'attempt',e.attempt_no,'outcome',e.outcome_code,'summary',e.summary,'candidateSha',e.candidate_sha,
  'candidateEpoch',CAST(e.candidate_epoch AS TEXT),'reconciliationState',e.reconciliation_state,'external',e.external_ref IS NOT NULL
 ) FROM execs e JOIN principals p ON p.id=e.principal_id
 UNION ALL SELECT 'evidence',e.id,e.created_at_ms,json_object(
  'id',e.id,'itemId',e.work_item_id,'kind',e.kind,'source',e.source,'checkKey',e.check_key,
  'conclusion',e.conclusion,'verification',e.verification,'candidateSha',e.candidate_sha,
  'candidateEpoch',CAST(e.candidate_epoch AS TEXT),'verifiedBy',e.verified_by,'createdBy',e.created_by
 ) FROM evidence e JOIN items i ON (i.id,i.project_id)=(e.work_item_id,e.project_id)
 UNION ALL SELECT 'candidate',c.work_item_id||':'||c.epoch,c.created_at_ms,json_object(
  'workItemId',c.work_item_id,'sha',c.sha,'epoch',c.epoch
 ) FROM candidates c JOIN items i ON (i.id,i.project_id)=(c.work_item_id,c.project_id)
 UNION ALL SELECT 'finding',f.id,f.created_at_ms,json_object(
  'id',f.id,'severity',f.severity,'status',f.status,'description',f.description,'resolutionSha',f.resolution_sha
 ) FROM findings f JOIN items i ON (i.id,i.project_id)=(f.work_item_id,f.project_id)
 UNION ALL SELECT 'review',v.id,v.created_at_ms,json_object(
  'id',v.id,'verdict',v.verdict,'targetSha',v.target_sha,'summary',v.summary,'reviewerId',v.reviewer_id,'reviewer',p.display_name
 ) FROM reviews v JOIN items i ON (i.id,i.project_id)=(v.work_item_id,v.project_id) JOIN principals p ON p.id=v.reviewer_id
 UNION ALL SELECT 'delivery',d.id,d.updated_at_ms,json_object(
  'id',d.id,'revision',CAST(d.revision AS TEXT),'runId',d.run_id,'state',d.state,'mode',d.mode,
  'targetRef',CASE WHEN length(d.target_ref)<=4096 THEN d.target_ref ELSE NULL END,'refPaged',length(d.target_ref)>4096,
  'expectedTargetSha',d.expected_target_sha,'candidateSha',d.candidate_sha,'observedSha',d.observed_sha,'externalRef',d.external_ref
 ) FROM delivery_rows d
 UNION ALL SELECT 'delivery_ref',f.id||':'||printf('%012d',f.part),f.updated_at_ms,json_object(
  'part',f.part,'targetRef',substr(d.target_ref,(f.part-1)*4096+1,4096)
 ) FROM delivery_ref_pages f JOIN delivery_rows d ON d.id=f.id
 UNION ALL SELECT 'decision',d.id,d.created_at_ms,json_object(
  'id',d.id,'revision',CAST(d.revision AS TEXT),'runId',d.run_id,'itemId',d.work_item_id,
  'state',d.state,'question',d.question,'options',json(d.options_json),'allowFreeText',d.allow_free_text
 ) FROM decisions d JOIN runs r ON (r.id,r.project_id)=(d.run_id,d.project_id)
), timeline AS (
 SELECT 'audit' kind,cast(a.seq AS TEXT) record_id,a.occurred_at_ms at_ms,json_object(
  'event',a.event_type,'aggregate',a.aggregate_type,'aggregateId',a.aggregate_id,
  'actor',coalesce(p.display_name,a.actor_id),'requestId',a.request_id
 ) data FROM audit_events a LEFT JOIN principals p ON p.id=a.actor_id
 WHERE a.project_id=?1 AND a.aggregate_id IN (SELECT record_id FROM facts)
), all_facts AS (SELECT * FROM facts UNION ALL SELECT * FROM timeline),
encoded AS MATERIALIZED (
 SELECT json_object('id',kind||':'||record_id,'kind',kind,'recordId',record_id,'at',at_ms,'data',json(data)) AS payload,
 ROW_NUMBER() OVER(ORDER BY
  CASE kind
   WHEN 'requirement' THEN 0
   WHEN 'externalClosure' THEN 1
   WHEN 'run' THEN 2
   WHEN 'item' THEN 3
   WHEN 'decision' THEN 4
   WHEN 'delivery' THEN 5
   WHEN 'criterion' THEN 6
   ELSE 7
  END,
  at_ms DESC, kind, record_id
 ) AS ordinal
 FROM all_facts
), sized AS (
 SELECT *, SUM(length(CAST(payload AS BLOB))+1) OVER(ORDER BY ordinal ROWS UNBOUNDED PRECEDING) AS through_bytes
 FROM encoded
), pages AS MATERIALIZED (
 SELECT *,DENSE_RANK() OVER(ORDER BY (ordinal-1)/?4,(through_bytes-1)/?6)-1 AS page_no
 FROM sized
)
SELECT payload, EXISTS(SELECT 1 FROM pages WHERE page_no>?5) AS has_more
FROM pages WHERE page_no=?5 ORDER BY ordinal
