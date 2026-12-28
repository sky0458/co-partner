-- 普通最近列表：先固定授权范围内的实际页面，只给页面及当前版本有运行的需求计算完整状态。
recent_page AS MATERIALIZED (
 SELECT r.project_id,r.id FROM permitted pm CROSS JOIN requirements r ON r.project_id=pm.project_id
 WHERE (?10 OR r.archived_at_ms IS NULL) ORDER BY r.updated_at_ms DESC,r.id LIMIT ?7 OFFSET ?8
),
candidate_keys AS MATERIALIZED (
 SELECT project_id,id FROM recent_page
 UNION
 SELECT r.project_id,r.id FROM permitted pm CROSS JOIN requirements r ON r.project_id=pm.project_id
 WHERE (?10 OR r.archived_at_ms IS NULL)
 AND EXISTS(SELECT 1 FROM requirement_runs u WHERE u.project_id=r.project_id AND u.requirement_id=r.id AND u.requirement_version=r.head_version)
 UNION
 SELECT r.project_id,r.id FROM permitted pm
 CROSS JOIN requirement_external_closures c ON c.project_id=pm.project_id
 JOIN requirements r ON (r.project_id,r.id,r.head_version)=(c.project_id,c.requirement_id,c.requirement_version)
 WHERE (?10 OR r.archived_at_ms IS NULL)
),
visible_total AS (
 SELECT count(*) AS n FROM permitted pm CROSS JOIN requirements r ON pm.project_id=r.project_id WHERE (?10 OR r.archived_at_ms IS NULL)
),
