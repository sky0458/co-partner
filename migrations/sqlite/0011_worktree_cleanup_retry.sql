-- 有限重试只针对已结束执行上的临时故障；未知身份、脏工作区绝不删除。
ALTER TABLE executions ADD COLUMN workspace_cleanup_attempts INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_attempts BETWEEN 0 AND 6);
ALTER TABLE executions ADD COLUMN workspace_cleanup_after_ms INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_after_ms>=0);
CREATE INDEX idx_execution_worktree_next_cleanup ON executions(workspace_cleanup_after_ms,id)
    WHERE workspace_phase IN ('PENDING','ACTIVE') AND state NOT IN ('LEASED','RUNNING');
