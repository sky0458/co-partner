-- 工作区生命周期和实际路径只记录新绑定的执行，历史记录原样保留。
ALTER TABLE executions ADD COLUMN workspace_phase TEXT CHECK(workspace_phase IS NULL OR workspace_phase IN ('PENDING','ACTIVE','RETIRED','RETAINED'));
ALTER TABLE executions ADD COLUMN workspace_path TEXT;
CREATE INDEX idx_execution_worktree_retirement ON executions(workspace_phase,state,id) WHERE workspace_phase IN ('PENDING','ACTIVE');
