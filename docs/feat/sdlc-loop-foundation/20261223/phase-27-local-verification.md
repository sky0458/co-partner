# Phase 27 — 原生代理交接与 Release/No-effect 门禁
- 真实原生 Dot 隔离合成项目 4744eb2a-1540-41e8-87cc-a41cc98bfb83、Run 3ab81700-2f6f-48d0-8668-2d4bbd6c81f7。子龙通过真实MCP stdio领取开发（主体尾号0005/fence1），冻结需求canonical ASCII TCP port parser；实际TDD red 1失败1通过、green2/2（穷举65535合法端口），Clippy通过，合成Git commit 81a04361e1b7c2330158e9c814206126c697a8bc。独立fixture validator（主体尾号0006/fence3）实际Cargo test，VERIFIER（尾号0007）真实核验证据 8dc82121-8c02-4de2-ad4f-c66d46a1963d。
- 张飞作为真实独立原生Dot（主体尾号0009/fence5）从MCP领取Review、独立checkout实际Cargo2/2，额外独立oracle4/4（0..99999、前导0、ASCII非数字、Unicode/NUL）。Review e4544ffb-33dc-405c-8f6f-c57aab30a7dd，两个criterion PASS、APPROVED/DELIVER。
- 关闭全部服务后，独立隔离Git目标CAS更新，新OWNER进程confirm。delivery 2e9c0012-58b7-4343-a30d-0f2903af39cf ACCEPTED，Run DONE，同回执重放 request adc0b681-d9bf-408e-a1e3-a2d64a42c8dc。31真实MCP调用，22回执、24审计事件含独立EXTERNAL_FACT_RECORDED；BASE_UNVERIFIED、STALE_FENCE及开发者独立审查领取拒绝。
- 复现入口 scripts/mcp_native_agent_handoff.py；专用新fixture路径，真实不同角色执行。现场保存wire、audit、receipt、TDD及独立审查日志。不能自动脚本冒充真实独立代理，不将临时DB/真实用户数据/凭据写源码仓库。
- RELEASE仅接受冻结+当前显式ARTIFACT scope、可信最新独立核验证据及review水位；私有产物文件实际流式SHA256核验。GitHub CI-only manager不提供build artifact证明。
- 可信本地no-effect采用授权前完整reflog摘要及当前目标两次重读；目标已移动再撤回必拒。仅适用受信本地操作员独占ref控制、外部操作方已停止的边界；无可信远端否定证明则保持hold。
- 未使用Codex、真实用户Git仓库、真实凭据或远端发布；GitHub公网和真实IdP/TLS尚未验收。
