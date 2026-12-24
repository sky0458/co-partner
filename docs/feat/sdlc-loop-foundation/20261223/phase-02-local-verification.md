# 本地 TDD 与验证记录：真实 SQLite、初始业务命令、schema 漂移

基线：本地提交 `7135aea341f285ef6cea435cd9d4116801231894`；远端分支此前仍为 `b242a60623b154e692c50eb29ff72074556e9259`。开发使用隔离云工作目录、官方 Rust stable 1.100.1、SQLx 0.8.6、Python SQLite 3.55.0。无生产数据库、无真实 Git/CI 外部副作用。本记录对应包含此文件的后续本地提交（自身 SHA 由 Git 记录）。

## Schema 漂移 Red → Green

- Red：`cargo test -p co-partner-infrastructure --test sqlite`，旧生产实现、新增两项真实文件回归。2 passed/2 failed：`reopened_file_rejects_missing_unique_index`、`reopened_file_rejects_changed_index_predicate` 均断言失败（错误接受修改后的 DB）。
- Green：生产启动/health 对实际 sqlite_schema 记录做长度前缀 SHA-256（含真实表约束、完整索引定义及谓词、自动索引、触发器等）；完整迁移链独立生成期望 fingerprint，迁移 SQL 不回改。相同命令 4 passed/0 failed（含两项原回归，真实 SQLx 文件）。
- `python3 scripts/data_dictionary.py --check` 由完整版本化 migration 链创建真实临时库，和 DDL 中文注释、生成字典、catalog fingerprint 对齐；非仅比较第一份 SQL 文本。

## 业务命令 Red → Green

- Red：`cargo test -p co-partner-domain --test durable_requirement --offline`，基线加业务测试但尚无 v1 命令，编译失败：`co_partner_contracts::v1` 与 `ControlDomain` 不存在，`provision_human` 不存在。该测试红态是中间未提交快照，未声称存在独立 Git SHA。
- Green：真实 SQLx `BEGIN IMMEDIATE`、权限及幂等回执检查、版本/审计/回执同事务；4 passed/0 failed。
- `register_and_replay_without_membership_bypass`：非管理员不能注册；同键重放一致，异参冲突，注册管理员非成员不能读。
- `draft_persists_and_replay_survives_restart`：实际数据库关闭重开后仍可查询原始中文 Markdown，幂等回执保留，跨项目身份拒绝。
- `rollback_if_audit_write_fails`：独立连接注入 SQLite trigger，真实审计写失败使需求/版本/回执全部回滚，移除故障后原 key 仍可成功。
- `version_cas_has_one_winner`：32 个异步任务同步 barrier、池至多 8 个连接，操作同一 revision 恰一成功，其余 RevisionConflict；旧版本内容逐字不变。此项是版本 CAS，不是 32 独立连接的真实领取测试。

## 全量门禁和限界

`cargo test --workspace --offline`：18 tests（10 基线、4 durable requirements、4 SQLite）；`cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets --offline -- -D warnings` 通过；架构负例 8/8、依赖方向、原生设计 DDL、中文数据字典校验均通过。
旧基础切片仍保留作原先回归，未作为真实 MCP 命令使用；在持久化激活替换后统一删去旧入口，不保留历史兼容逻辑。当前仅 5 个真实域命令；未完成实际 MCP 传输、任务领取/租约、外部执行、独立审查与交付。待后续准确本地 SHA 复审及实际 CI。
