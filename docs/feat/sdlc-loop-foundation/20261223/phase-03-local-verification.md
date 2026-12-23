# 第三片：真实本地 MCP 入口

## 真实红绿证据

基线 2a1b018cd1ae1ea46f80f0ee34dcf3f7ff47def3。
- 独立审查指出 LIKE 下划线通配漏检合法 sqliteX_audit 触发器。在实现修复之前运行新增真实文件回归 reopened_file_rejects_lookalike_system_trigger，确实失败（错误接受被篡改文件）；精准过滤元数据对象后，5 个 SQLite 回归全绿。
- 新增 durable_receipt_retains_response_metadata 验证原响应元数据，unchanged_criterion_id_cannot_change 验证未修改条目身份；实现前分别运行并失败，完整 envelope 同事务入库、稳定 ID 校验后，6 个持久化业务回归全绿。
- 独立协议脚本先于 bootstrap 实现编写。cargo build -p co-partner-bootstrap --offline 红（目标包不存在）；引入真实 RMCP 服务、相邻层调用、可信本地身份配置后编译成功，独立客户端实际握手和调用均通过。
- 生成实际 tools/list schema 快照后，用正常模式重复运行独立测试，快照一致。

## 全量本地结果

Rust 1.100.1，rmcp 3.17.0，SQLx 0.8.6，独立 Python SQLite 3.55.0。
- cargo test --workspace --offline：21/21（6 持久化业务，5 SQLite，10 既有内存领域基线）。
- cargo clippy --workspace --all-targets --offline -- -D warnings：通过。
- cargo build --locked --offline -p co-partner-bootstrap：通过。
- python3 scripts/mcp_stdio_smoke.py target/debug/co-partner：通过；2025-11-25 JSON-RPC initialize、tools/list、五真实工具、跨进程重放完整 envelope、CAS、伪造 actor 拒绝、项目越权拒绝、未知工具拒绝。
- python3 -m unittest discover -s scripts -p 'test_*.py'：8/8。
- python3 scripts/architecture_gate.py，python3 scripts/data_dictionary.py --check，python3 docs/feat/sdlc-loop-foundation/20261223/verify-schema-design.py：通过。
- CI 已配置同一真实协议测试，尚未执行远程 CI。

五项真实可调用工具/41；本切片只在真实 OS 可信本地 stdio 模式验证，尚无远程 Streamable HTTP 认证，项目剩余工具、任务租约、完整生命周期、外部可信 Git/CI 证据和交付均未完成。旧内存 activation 测试不视为实际服务能力。尚无生产发布。
