WITH RECURSIVE subject AS (
 SELECT r.id,r.project_id,r.head_version,v.title,v.acceptance_json,v.priority FROM requirements r
 JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version)
 WHERE r.project_id=?1 AND r.id=?2
), runs AS (SELECT * FROM requirement_runs WHERE project_id=?1 AND requirement_id=?2), items AS (SELECT i.* FROM work_items i JOIN runs r ON i.run_id=r.id AND i.project_id=r.project_id),
execs AS (SELECT e.* FROM executions e JOIN items w ON w.project_id=e.project_id AND w.id=e.work_item_id),
delivery_rows AS (SELECT d.* FROM deliveries d JOIN runs r ON (r.id,r.project_id)=(d.run_id,d.project_id)),
delivery_ref_pages AS (
 SELECT id,length(target_ref) AS chars,updated_at_ms,1 AS part FROM delivery_rows WHERE length(target_ref)>4096
 UNION ALL SELECT id,chars,updated_at_ms,part+1 FROM delivery_ref_pages WHERE part*4096<chars
),
facts(kind,record_id,at_ms,data) AS (
 SELECT 'requirement',id,0,json_object('title',title,'优先级',priority,'当前版本',head_version) FROM subject
 UNION ALL SELECT 'criterion',cast(j.key AS TEXT),0,j.value FROM subject s,json_each(s.acceptance_json) j
 UNION ALL SELECT 'version',cast(version AS TEXT),created_at_ms,json_object('版本',version,'标题',title,'优先级',priority) FROM requirement_versions WHERE project_id=?1 AND requirement_id=?2
 UNION ALL SELECT 'run',id,updated_at_ms,json_object('状态',state,'基线',base_sha,'基线分支',json_extract(repository_base_json,'$.base_ref'),'仓库',json_extract(repository_base_json,'$.repository_url'),'内容版本',requirement_version,'轮次',run_no) FROM runs
 UNION ALL SELECT 'item',id,updated_at_ms,json_object('标题',title,'阶段',phase,'状态',state,'阻塞原因',block_reason,'候选提交',candidate_sha) FROM items
 UNION ALL SELECT 'execution',e.id,coalesce(e.ended_at_ms,e.last_heartbeat_at_ms,e.leased_at_ms),json_object('工作分支',e.work_ref,'工作区',e.workspace_path,'工作区状态',e.workspace_phase,'代理',p.display_name,'引擎',e.engine,'状态',CASE WHEN e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)<=?3 THEN 'LEASE_EXPIRED' ELSE e.state END,'尝试',e.attempt_no,'原因',e.outcome_code,'摘要',e.summary,'提交',e.candidate_sha) FROM execs e JOIN principals p ON p.id=e.principal_id
 UNION ALL SELECT 'evidence',e.id,e.created_at_ms,json_object('类型',e.kind,'来源',e.source,'检查',e.check_key,'结论',e.conclusion,'验证',e.verification,'提交',e.candidate_sha) FROM evidence e JOIN items i ON (i.id,i.project_id)=(e.work_item_id,e.project_id)
 UNION ALL SELECT 'candidate',c.work_item_id||':'||c.epoch,c.created_at_ms,json_object('提交',c.sha,'候选序号',c.epoch) FROM candidates c JOIN items i ON (i.id,i.project_id)=(c.work_item_id,c.project_id)
 UNION ALL SELECT 'finding',f.id,f.created_at_ms,json_object('严重度',f.severity,'状态',f.status,'说明',f.description,'解决提交',f.resolution_sha) FROM findings f JOIN items i ON (i.id,i.project_id)=(f.work_item_id,f.project_id)
 UNION ALL SELECT 'review',v.id,v.created_at_ms,json_object('裁定',v.verdict,'提交',v.target_sha,'摘要',v.summary) FROM reviews v JOIN items i ON (i.id,i.project_id)=(v.work_item_id,v.project_id)
 UNION ALL SELECT 'delivery',d.id,d.updated_at_ms,json_object('状态',d.state,'目标',CASE WHEN length(d.target_ref)<=4096 THEN d.target_ref ELSE '见完整目标引用分片' END,'提交',d.candidate_sha,'观测',d.observed_sha) FROM delivery_rows d
 UNION ALL SELECT 'delivery_ref',f.id||':'||printf('%012d',f.part),f.updated_at_ms,json_object('分片',f.part,'完整目标引用',substr(d.target_ref,(f.part-1)*4096+1,4096)) FROM delivery_ref_pages f JOIN delivery_rows d ON d.id=f.id
 UNION ALL SELECT 'decision',d.id,d.created_at_ms,json_object('状态',d.state,'问题',d.question) FROM decisions d JOIN runs r ON (r.id,r.project_id)=(d.run_id,d.project_id)
), timeline AS (
 SELECT 'audit' kind,cast(a.seq AS TEXT) record_id,a.occurred_at_ms at_ms,json_object('事件',a.event_type,'对象',a.aggregate_type) data FROM audit_events a
 WHERE a.project_id=?1 AND a.aggregate_id IN (SELECT record_id FROM facts)
), all_facts AS (SELECT * FROM facts UNION ALL SELECT * FROM timeline),
encoded AS MATERIALIZED (
 SELECT json_object('id',kind||':'||record_id,'kind',kind,'at',at_ms,'data',json(data)) AS payload,
 ROW_NUMBER() OVER(ORDER BY CASE WHEN kind='requirement' THEN 0 WHEN kind='item' AND json_extract(data,'$.阶段')='REVIEW' AND json_extract(data,'$.状态') IN ('QUEUED','RUNNING','LEASED') AND json_extract(data,'$.候选提交') IS NOT NULL THEN 1 WHEN kind='criterion' THEN 2 ELSE 3 END,at_ms DESC,kind,record_id) AS ordinal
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
