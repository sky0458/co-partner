# 22：真实跨进程/工作树并发，崩溃与自动到期恢复
- 内置LeaseReaperSchedule通过Entry→Service→Domain→Repository每秒有界扫描(最多128)，无过期行时只读；多进程并发在BEGIN IMMEDIATE重新检查。内部保留SYSTEM主体仅启动可信存储时预配，不能作为MCP caller。EXPIRED、work BLOCKED/fence失效、PENDING资源留待对账及审计原子提交，不自动释放未知外部副作用。
- 实际 `python scripts/mcp_concurrent_reaper.py target/debug/co-partner`：32个独立native MCP进程（同一EXECUTOR身份）完成初始化，同一线程barrier同时请求同任务，1真实lease及31 no-work。再实际领取第二任务，并创建两个真实独立Git worktree、在各自写不同文件，互不串写且work_ref不同。获胜进程被强制kill；所有server退出；真实时钟60秒到期，不篡改数据库/时钟；重新启动server，reaper使两个执行均EXPIRED、PENDING（初始fixture资源列表为空，本轮只证实状态，不宣称实际锁保留），任务BLOCKED且各恰好一条系统审计事件，旧heartbeat/report/evidence_add均拒。重复实测两轮（第二轮扩展真实worktree）。
- 统一retry delay逻辑；真实冲突修正后按最新已对账原attempt重算冻结/current窗口及原指数/有界抖动，不退化为首次base；新增第四attempt原生测试，冲突先无delay，兼容后80–96秒。
- 修正正式T01–18矩阵映射和当前证据；CI补真实跨进程/reaper smoke。全量Rust42/42、fmt/clippy、41真实MCP/82schema、架构8负例、原始DDL实际FK/唯一约束/重开验证、27表中文字典通过（此处仅本地，尚未远端CI）。
