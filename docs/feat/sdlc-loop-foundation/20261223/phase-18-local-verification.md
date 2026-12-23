# 18：运行/任务控制与明确人工安全对账
- 30/41实际MCP。新增requirement_pause/resume/cancel、work_item_pause/resume/cancel和execution_reconcile。CAS、原始幂等回执、授权、审计及状态变更同一事务；run暂停仍允许原有效lease心跳，禁止新领取；活动任务单项暂停拒绝；单项取消或run取消不把已完成依赖伪装取消，不自动释放未确认副作用资源。
- 真实stdio：Run ACTIVE→PAUSED→ACTIVE、真实lease保持并正常续租，暂停期间无新claim；Work QUEUED→PAUSED→QUEUED→CANCELLED，无待对账Run直接CANCELLED。真实有效lease撤权后Run cancel进入CANCELLING并返回原执行ID，UNKNOWN对账保持，缺证据/错误人工结果拒绝；OWNER明确STOPPED人工证据绑定原真实执行（未伪装provider VERIFIED），且无待处理外部operation，之后记录RESOLVED、释放本地资源、Run/CANCELLED、保留旧fence/旧执行。未实现可信外部provider对账，不自动释放未知或观察副作用。
- 通过对账确认非终态任务后，明确授权原阶段RETRY_WAIT（代码缺陷回DEVELOP、致命问题继续BLOCKED），下次claim必须重新通过全部安全门禁；基础重试延迟已实现，抖动/指数及实际重试场景仍需后续TDD。
- 全量Rust和真实MCP/schema检查；未远端写/未合并/发布，生产认证与外部提供方仍不可用。
