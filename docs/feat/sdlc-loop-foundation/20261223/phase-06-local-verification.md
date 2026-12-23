# 第六片：冻结 Run 和 DAG

基线 bd18aa3b9340ad09b4bbd299ad45a7e0344d48b9。

- TDD Red：新增 activate_freezes_real_plan_atomically_and_replays 后实际 cargo test --offline -p co-partner-domain --test durable_requirement activate_freezes_real_plan_atomically_and_replays，未实现 DTO 和方法，编译失败；实现后真实文件测试通过。原子冻结不可变需求+策略、计划拓扑/无环、唯一 anchor 可达性、验收覆盖、能力/路径/资源范围、版本 CAS、审计+原响应，跨进程重放真实数据。
- 增补真实 SQLite 路径越权、孤儿节点及审计注入故障：失败后 Run、WorkItem、依赖均零行、Requirement revision 未变；恢复后同 key 重试成功。
- 32 异步任务 barrier 争抢同一需求激活，实际 8 连接池且 BEGIN IMMEDIATE，一个成功、31 个 revision conflict，数据库一个 Run 和一个 anchor。此为真实 activate 并发测试，不是 claim。
- MCP 8/41，独立协议客户端真实新增 activate，禁用项目拒绝，重新启用后冻结 v2 策略，默认 anchor 和跨进程 replay/get 一致；实际 JSON Schema 验证通过。基准 OID 仅格式校验，Run 响应明确 base_verification=UNVERIFIED，审计具有同一标志；未接通可信 Git manager，也不能据此执行。
- 非 Linux 成功测试按实际支持范围 gate，另有非 Linux 预期拒绝用例（本机 Linux 未执行该条件用例）。发现 SQLite 关闭池后 sidecar 清理具有竞态，负例改用另一临时未建数据库，逐项确认链接拒绝并未创建数据库，不降低安全门禁。
- 完整 cargo test --locked --offline --workspace 27/27（10 持久化领域、7 SQLite、10旧内存领域）；cargo build、fmt、clippy -D warnings、真实 MCP smoke、独立 2020-12 schema、架构及字典检查全通过；CI 远端未运行。
- 仅 OWNER 激活，明确授权 EDITOR 的委托尚无可信模型，因此拒绝普通 EDITOR；后续授权能力应在明确设计下实现。尚未完成任务 claim/lease/外部 Git/其他工具、不正式发布。
