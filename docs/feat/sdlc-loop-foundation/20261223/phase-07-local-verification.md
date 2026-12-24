# 第七片：真实执行主体登记、成员角色和计划约束

基线 be64aadf962398ade619b6b85c186b53ec4b8dff。

- 新增 executor_identity_registration_and_membership_protect_last_owner 后真实运行 cargo test --offline -p co-partner-domain --test durable_requirement executor_identity_registration_and_membership_protect_last_owner，先因未实现 LocalExecutor/工具DTO/领域方法真实编译失败；实现后真实 SQLite 通过。可信 operator 预配独立执行主体，仅人类全局管理员登记/更新执行档案、CAS、完整回执；项目 OWNER 可修改角色，最后 OWNER 不能撤销；普通 OWNER 无全局注册权限。模型标签不证明身份。
- revoke_member_preserves_pending_resource_and_fence：真实 SQLite 中明确预置合成在途执行及资源事实触发撤权，验证执行 REVOKED/PENDING、工作项 BLOCKED/RECONCILIATION_REQUIRED、fence 增加，资源仍占用。此不是实际 claim 或实际外部执行；后续必须通过真正 claim 复验。档案禁用/安全范围缩减及项目当前安全策略撤权也接入此事务机制，尚未有独立真实 claim 覆盖。
- policy_resources_are_mandatory_and_plan_bounds_apply：真实 65,537 字节单项说明拒绝、46节点合计1035边拒绝；完整256KiB合法正文默认 anchor 用短指引和冻结需求单独供给，未截断内容。策略排他键无论节点是否提交均强制应用，项目键加项目UUID、共享全局键需可信 manager 验证实际目标映射；没有可信 manager 不应发放执行授权。
- 全量编译一度由于本代理可重建 target 累积5.2GiB触发磁盘满，未伪称通过。仅 cargo clean 本隔离项目 target，释放5.2GiB，设置 CARGO_INCREMENTAL=0/CARGO_PROFILE_DEV_DEBUG=0 后从头 cargo test --locked --offline --workspace，30/30（13持久化、7 SQLite、10旧基线），cargo build、fmt/clippy -D warnings、架构和数据字典全通过。现云盘约4.5GiB可用。
- 真实 RMCP stdio 10/41，新增 trusted CLI provision-executor、executor_register、project_member_set，独立项目成员权限读回、最后OWNER拒绝、回执重放, JSON Schema 逐响应验证。远程身份认证、签名分页、可信 Git/资源 manager、实际领取和其余完整工作流尚未完成；无远端写或正式发布。
