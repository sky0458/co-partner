-- 字典：项目全局稳定创建时间与标识分页
CREATE INDEX ix_project_page ON projects(created_at_ms,id);
-- 字典：认证主体创建时间与标识分页
CREATE INDEX ix_principal_page ON principals(created_at_ms,id);
-- 字典：需求按项目与创建时间稳定分页
CREATE INDEX ix_requirement_page ON requirements(project_id,created_at_ms,id);
-- 字典：工作项按项目与创建时间稳定分页
CREATE INDEX ix_work_page ON work_items(project_id,created_at_ms,id);
-- 字典：执行记录按项目修订租约授予时间及标识分页
CREATE INDEX ix_execution_page ON executions(project_id,leased_at_ms,id);
-- 字典：任务最近执行按租约时间及栅栏顺序读取
CREATE INDEX ix_execution_latest ON executions(project_id,work_item_id,leased_at_ms DESC,fence DESC);
-- 字典：证据按项目创建时间与标识分页
CREATE INDEX ix_evidence_page ON evidence(project_id,created_at_ms,id);
-- 字典：审查按项目创建时间与标识分页
CREATE INDEX ix_review_page ON reviews(project_id,created_at_ms,id);
-- 字典：缺陷按项目创建时间与标识分页
CREATE INDEX ix_finding_page ON findings(project_id,created_at_ms,id);
-- 字典：决策按项目创建时间与标识分页
CREATE INDEX ix_decision_page ON decisions(project_id,created_at_ms,id);
-- 字典：交付按项目、运行、创建时间与标识分页
CREATE INDEX ix_delivery_page ON deliveries(project_id,run_id,created_at_ms,id);
