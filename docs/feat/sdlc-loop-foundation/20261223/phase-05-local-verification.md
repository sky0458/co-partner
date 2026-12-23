# 第五片：独立审查修正，可信本地根与审计

基线 48d4afa4c8db6d90b2ac383ef85ed006fded2620。

- 先真实执行 unsafe_ancestor_hardlink_and_sidecars_rejected，失败于 0777 祖先下的私有叶目录仍被错误接受；修复从完整规范路径逐级校验可信 owner(root/euid)、禁止可由其他 UID 修改/重命名的非 sticky 祖先、拒绝链接别名，7/7 SQLite 文件回归通过。主文件硬链接、三类 SQLite sidecar 链接、父目录链接均实际拒绝。仅 Linux POSIX mode/ACL 模型为当前受验证平台，其他系统拒绝启动直至有等效 ACL 校验；不声称 macOS 已验证。假设可信本地 Unix 账户和 root，不隔离同 UID 恶意进程。
- 增强 project_policy_and_enabled_cas_are_durable，先真实失败于缺少正常原因摘要；现验证同项目 EDITOR 拒绝、旧策略 v1 内容、审计 3 条/回执 2 条、启停原因，以及含 URL 明文凭据/token 的自由文本不进入审计。允许预定义常用中英文运维原因类别和固定摘要；其他文本整体打码，保存规范化原因 SHA-256。不能泄漏任意秘密，也不把自由文本当日志指令。
- cargo test --offline -p co-partner-infrastructure --test sqlite：7/7；cargo test --offline -p co-partner-domain --test durable_requirement project_policy_and_enabled_cas_are_durable：通过；全 workspace clippy -D warnings 通过。
- 真实 MCP 仍 7/41，未远程 CI，未发布。
