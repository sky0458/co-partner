# 第九片：真实首次 DEVELOP 领取、心跳和可信 Git 加固

基线 035f7438c2d9f63559f10be134e940ac7154163e。

- TDD Red：real_claim_32_concurrent_and_member_revocation 先运行实际因 WorkItemClaim/方法不存在失败；实现后真实临时 Git + SQLite 32 并发异步任务同步起步、8连接池，真实领取唯一成功/31 no-work，5分钟未过期 lease、fence=1、真实资源占用、原 assignment 重放，真实成员撤权 REVOKED/PENDING、资源保持、重新授权后旧 key 和新 claim 仍不能复活。
- 在上述实际领取测试上新加 ExecutionHeartbeat 先实际红（接口不存在）；实现后 RUNNING 续租、严格递增 seq、同 key 原回执、旧 fence 拒绝、撤权后心跳拒绝。
- actual_live_profile_and_policy_revocation_and_current_resource：真实领取故障审计注入（回滚执行、fence、工作项状态，恢复后同 key 成功），有效 lease profile 禁用/重授权、当前策略新增强制资源触发撤权，另一个旧冻结策略工作项领取时同时应用当前新增资源；通过临时 SQL 调整实际已领取 lease 的到期时间模拟时间前进（不是实际等五分钟），旧心跳返回 LEASE_EXPIRED，数据库 EXPIRED/PENDING 且资源未释放。
- 可信 Git 改 exact show-ref --verify --hash，确认 ref 原始对象 commit；拒 grafts/alternates、重复origin、假标签同名ref、外部可写 gitdir/对象、链接/硬链接，明确仅独立受信本地 checkout、外部 executor 不可同 UID 修改；实际 stdout/stderr有界且整体20秒授权期限。2个实际 Git测试通过。Domain独立错误manager负例：返回不匹配的base及算法则拒绝且不创建Run。
- 实际 MCP stdio 12/41，新 claim/heartbeat：无可信 Git 不发授权，真实配置 Git 后实际 claim，跨进程原回执重放、再领 no-work、heartbeat 原回执/旧fence/撤权拒绝，独立 Draft202012Validator 验证真实响应。
- 当前首轮 DEVELOP 仅限当前与冻结安全范围均满足、项目私有资源，未可信规范共享全局资源时拒绝；VALIDATE/REVIEW、后续开发重试、实际外部开发工具执行、自动过期扫描、对账、远程认证及其余工具未完成，不是完整工作流或正式发布。
- 最终全量：cargo test --workspace --locked --offline 36/36（16持久化领域、8 SQLite、2真实Git、10旧基线），fmt、clippy -D warnings、cargo build、实际12工具独立MCP与JSON Schema、架构和中文字典检查通过。非Linux条件拒绝测试在本Linux不执行。
