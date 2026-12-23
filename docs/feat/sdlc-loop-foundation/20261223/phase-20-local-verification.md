# 20：41项MCP本地真实入口全部接通
- 补最后九项 executor_list、requirement_list/history、work_item_list/get、execution_get、review_list、finding_list、audit_list。独立真实JSON-RPC stdio客户端实际调用全部41工具，验证已持久化的项目/需求/版本/运行/任务/执行/证据/审查/缺陷/决策/交付/审计事实和当前真实状态；版本与运行双分支、筛选、分页、成员隔离、全局管理员无额外读权、审计seq增量、实际review/finding结果均有断言。
- 列表是签名keyset实时视图，不是事务快照；过滤后可能返回稀疏页和下一页游标，eligible_only仅提示，最终由claim重新验证。决策文本为项目敏感业务数据，禁止输入密钥/凭据，绝不视为外部授权。
- frozen/current重试窗口不兼容时进入明确 RETRY_POLICY_CONFLICT BLOCKED，不能静默缩短。后续需策略修正/显式恢复负例。
- 全部41名称实际实现且被独立MCP协议调用，不等同所有部署模式完成。远程HTTP认证、外部执行器管理/可信CI/merge/release、全局物理资源管理、外部副作用可信对账仍未集成；不可生产部署。未运行远端CI，也不合并/发布。
