# 第十片：可信候选报告、领取公平性、严格离线 Git

基线 0fbbe96841bd885584bae35367db37102ea66e40。

- TDD Red：report_develop_success_requires_real_scoped_candidate 先真实运行失败，缺少 ExecutionReport 接口；实现后通过。实际领取后真实临时 Git 候选：无对象/不匹配工作引用拒绝，真实越界文件候选拒绝，符合路径与真实工作引用的候选绑定 immutable epoch、开发者、Execution，进入 VALIDATE/QUEUED。原完整回执重放。确认成功且无未结外部操作、项目私有资源才释放；第二个真实领取后失败/未知外部结果进入 BLOCKED/PENDING，保留资源/结构化原因和安全 opaque provider reference。
- 真实 MCP 13/41，独立临时Git协议端到端：实际领取→候选失败→真实工作引用与commit→开发报告成功→跨进程重放。后续 VALIDATE/REVIEW 及证据门禁尚未接通。
- Git严格离线：GIT_ALLOW_PROTOCOL="" 和 GIT_NO_LAZY_FETCH=1 禁止协议特定配置覆盖及lazy fetch，拒绝promisor配置/pack；实际在临时仓库配 per-protocol 放行和promisor后拒绝，未触发任何真实远端请求。Git候选验证基准和全部依赖祖先、精确工作引用、NUL分隔路径列表且输出有界，禁用外部 diff/textconv；最终仍依赖隔离受信本地 checkout 和有限资源。
- claim 100条 keyset 有界内存扫描；真实 102个 Run（101不匹配执行能力的高优先级，1匹配低优先级）能领取第二页合法任务，跳过资源/依赖/历史不合格项，候选Git错误自动扫描时跳过。实际 reservation 合集返回，原 assignment 重放前再次重核当前 owner/角色/profile、WorkItem/fence、有效 lease、冻结+当前安全与资源、重新核验Git。
- 全量静态门禁不豁免；曾发现 insert_candidate 过多参数的 clippy 规则，改 CandidateRow 数据契约后通过。无远端CI或发布。
- 最终全量 cargo test --workspace --locked --offline：38/38（18 持久化领域、8 SQLite、2真实Git、10旧领域基线）；fmt、clippy -D warnings、build、13工具实际MCP+Schema、架构/25表中文字典/DDL均通过。
