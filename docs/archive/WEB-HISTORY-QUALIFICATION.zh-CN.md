> 历史版本验收记录，仅供审计，不是当前客户端接入步骤。当前说明见 [访问密钥](../access-keys.zh-CN.md)。

# Web JWT / 历史补录一体化升级验收记录

基线：已部署的 `520f7ab64d51f94504305448611dd86bdd56d22f`。本次是独立增量候选，不清库、不给机器人额外授权、不自动领取执行。最终精确源码 SHA、ARM64 包 SHA256 和独立审阅结果应以外部封存清单为准。

## 原 GitHub 红灯的根因与复证

真实旧远端 engineering workflow 51792441075 / job 160116725194：`verify-schema-design.py:31 project_fixture` 使用没有列名的 8 值 INSERT；旧候选已增两列。真实旧 workbench workflow 51792441119 / job 160116724901：`observer_browser_e2e.py:361` 同一问题。再前 b475104 的 workbench run 51775414410 / job 160062291449：`requirement_versions` 从 SELECT * 获12列，INSERT 只明确11列。

以 Git 中上述真实旧 SQL 原文搭配 520 原 DDL，在独立 SQLite 中实际复现：
- architecture: table requirements has 10 columns but 8 values were supplied
- observer: table requirements has 10 columns but 8 values were supplied
- b475 version fixture: 12 values for 11 columns

修复只调整测试数据生成 SQL 的明确列名；对版本按真实12列明确读取/写入，保留 repository_base_json。既有数据字典、业务不变量、合法测试矩阵和性能阈值没有减弱。本地真实 `verify-schema-design.py` 经48表、DDL/FK/CHECK/Unique、重开及32竞争写入验证通过，`observer_browser_e2e.py --performance` 的真实Release/Chrome/TLS双scope、10,000行、完整最大正文及宽页分片、权限与实际MCP→WS更新全部通过。一次无ARM编译争用的本地样本热P95 93.1ms、提交→可见P95 126.7ms、峰值HWM 87184KiB；最大真实逻辑宽页1,017,001B仍有界传输。不是104现场响应SLA。远端旧运行不会自动变绿，最终候选尚需正式Git提交后的实际远端门禁。

## 真正可复跑的本地门禁

1. 真实 **原520可执行程序** 独立初始化、登记真实合成用户/OWNER/代理、创建原项目和草稿以及OAuth access/refresh/service，停止旧进程后实际升级。升级前后全部旧表所有列的旧值完全一致，原机器access、标准refresh仍有效；不接受旧OAuth bearer为Web管理员。
2. 真实 Chromium + HTTPS + Rust 登录：固定7天 JWT、Secure/HttpOnly/SameSite、无JS持久原始JWT、重启保留未撤销会话、跨浏览器由合法管理员按受信公开会话ID搜索撤销、被撤会话及活WSS失效；算法none/HS384、签名、issuer/audience/type/kid、过期/未来时间、重复Cookie、错误CSRF/Origin均拒绝。真实UI紧急轮换：错误密码拒绝；正确当前密码且实际admin本人确认后所有旧Web会话失效，原机器OAuth继续有效。改密、停用、管理员/项目角色撤销及灾备路径原门禁仍通过。
3. 真实Chrome历史批次文件上传、人工实际OWNER搜索、metadata/匹配existing/可信create三类关联、预览不写历史事实、真实本人确认、详情及归档/恢复、并发相同批次不重复、冲突/变更/过期预览拒绝。重新打开浏览器选择完全相同的批次时，普通完整回执与受限委托回执均直接显示已经提交，不进行第二次确认或写入。实际选择不同OWNER委托的新项目，只返回自身原批次的成功与摘要不含项目/任务数据；另一真正OWNER浏览器可见，原全局管理员不能归档或查询，之后获权再撤权也不得重放该受限回执。原要求/Run/Lease/Review/Delivery计数与实际Git工作树完全不变。
4. `scripts/web_admin_e2e.py` 原完整真实管理流程保留：受控TTY一次性初始化、独立真人邀请、角色/项目/代理/需求CRUD，可信仓库新UUID绑定、独立执行器实际Git claim，原角色/禁用/并发降权/邀请/最后OWNER/admin防护。实际选另一个HUMAN作授权人，独立新EXECUTOR遵守一actor一有效client限制；实际原admin越权consent拒绝，所选真人允许标准PKCE、真实MCP tools/list+有READER的project_get；禁用真人使对应OAuth失效，错误主体及SERVICE附真人grantor均拒绝。
5. 原完整 `native_oauth_e2e.py` 与 `--credentials`：真实标准发现、PKCE、资源/角色/redirect负例、刷新与重放、官方MCP Python SDK 41工具、既有明确旧RSA入口、已TTY证明确实绑定的旧OWNER兼容、恢复锁和不同主体的真实恢复证明、实际另一WSS/旧access/refresh/unconsumed code撤销、不误伤独立SERVICE。Web与OAuth现在共享真实8次/分钟账号限速；测试等待实际自然窗口，生产限制不修改。
6. 原独立真实 V3 源 `d1311fd` 编译 → 当前0016，28旧表/18旧行逐列值完整；原V3从一致性备份恢复重新查询相同任务。旧原生0012源码 `9ba70145` 独立编译→0016，先前NULL恢复摘要安全拒绝，由真正原本人当前口令通过TTY设置首次恢复及checkpoint，原 UUID/issuer/subject/角色不变。测试只用合成账户。
7. 原 `mcp_stdio_smoke --validate-schema`、现实32独立MCP进程并发仅一个租约、真实60秒到期/资源对账、独立Git两工作树，`mcp_http_smoke` 原资源/签名/受众/角色/Host/Origin门禁，`--human-browser` 明确旧合法UI候选显示及真实审核/证据/新fence，`--delivery-caps` 实际权限撤销拒绝旧回执和新尝试、合法重授后同一不可变回执，均保留并已在本轮独立合成环境实际执行。
8. 架构约束、数据字典、DDL、完整Rust 68项、Strict Clippy、Svelte check/lint/9单测与静态构建。真实观察主链WS，HTTP仅操作及建立连接。合成Chromium UI验收为补充，不替代真实Rust端到端。
9. ARM64静态跨编译, ELF64/AArch64、无INTERP及NEEDED动态依赖。仅编译与包完整性，不代表104运行。

上述证据均为云端合成账号/数据，实际历史清单、真实用户口令/恢复凭据、原JWT、签名密钥及真实104部署不在仓库和工件中。现场迁移必须独立加密备份、现真实账号与OAuth保留、真人本人审阅真实历史清单后明确确认。正式部署与 GitHub 远端同SHA CI 需要根工位另行真实验收，不能用本地结果替代。
