# 15：人工交付授权和确认（本地受信环境）
- 18/41 MCP，新增 delivery_prepare / delivery_confirm。真实端到端流程以 Git 候选、两位独立 reviewer、当前可信证据及显式 OWNER 认可结束 Run；只认定 MANUAL_ACCEPT，不更改任何 Git 引用、不宣称合并或发布。未配置可信外部操作/发布提供方时拒绝 VERIFIED_MERGE / VERIFIED_RELEASE。
- 两次操作均核冻结/current 策略、当前项目/Run/anchor/依赖完整状态、当前证据水位/审批集合/贡献者排除、路径和可信Git target 最新精确SHA；事务内重核身份及所有快照，回执和事件与状态同事务。确认错误SHA、错误target、重复不同授权、其他成员角色及错误revision均拒绝，精确重放原响应；实际 fixture target 临时变化后拒绝，恢复后正确认可并完成 Run，验收操作本身未改 Git 目标引用。
- 审查 SQL 关系除法补全最新PASS head集合；自动调度在权威刷新后跳过已批准当前水位的任务，继续扫描。完整新provider场景与后发FAIL后无执行证据attest/重新审核恢复路径仍需下一片针对性实测；不得声称已完全验收。
- TDD：未新增工具时独立协议 tools/list 断言失败；实现后18个真实工具及各请求响应独立 schema 验证通过。全量 Rust 41/41、fmt、clippy、build、架构、架构负例8/8、中文字典检查通过。
- 无远程CI，无实际外部副作用，无合并、发布。
