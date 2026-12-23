# 第四片：项目策略、启停与本地边界

基线 d87b523010870e1f2c2fff02e55fa198af802808。

- 实现前新增 project_policy_and_enabled_cas_are_durable 测试，执行 cargo test --offline -p co-partner-domain --test durable_requirement project_policy_and_enabled_cas_are_durable，实际因接口和 DTO 尚不存在编译失败。实现后该测试通过，所有者限定、跨项目拒绝、不可变新策略版本、启停 CAS、原 envelope 重放及读回。禁用不会直接终止在途 lease；后续真实激活、claim、delivery 必须使用此字段门禁（尚未实现相关接口）。
- 新增 database_requires_private_directory_and_file，实际先失败（接受 0777 目录）；受控目录/文件权限与链接检查修复后，6/6 真实 SQLite 文件测试全绿。目录所有者必须是当前有效 UID；既有宽权限文件、链接、异常 sidecar 拒绝，新文件 0600。非 Unix 不声称具备等效 ACL 支持。
- MCP schema 补中文字段释义、priority 0–100、UUID、revision、idempotency key、body/criteria/reference 上限；字节长度、空白、唯一性和其他复合约束仍由 Domain 实际验证。
- cargo test --locked --offline --workspace：23/23（7 持久化、6 SQLite、10旧内存领域基线）；fmt/clippy -D warnings、架构和数据字典检查通过。
- cargo build --offline -p co-partner-bootstrap；python3 scripts/mcp_stdio_smoke.py target/debug/co-partner --validate-schema：通过。真实 stdio 共七个工具，Draft202012Validator 独立 check_schema 和逐次实际 structuredContent 验证，priority 101/短 idempotency key 负例也通过；更新策略与禁用跨进程读回成功。
- CI 配置新增独立 schema 验证依赖（jsonschema 4.26.0），远端未执行。7/41 真实实现，未完成远程身份认证、工作项领取和 SDLC 闭环，非生产交付版本。
