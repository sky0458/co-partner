# 第十三片：独立审查、缺陷整改与多人批准

基线 6b631ef6a5904736b816268323e077f0bb101db3。

- 同 highest provider revision 的冲突改为结构化 CONFLICT 而非仅异常，独立事务持久化水位；真实同 rev PASS/FAIL→门禁拒绝→删矛盾记录仍拒绝→更高独立已核验PASS恢复。manager归并只判断最高版本，历史冲突不能遮蔽更高有效版本。
- 真实 MCP 新 review_submit：批准必须覆盖责任范围全部criterion，引用精确候选当前已核验 latest PASS；独立贡献者门禁、唯一 attempt Review、指纹去重、记录/关闭发现、原响应回执、资源释放及状态同事务。阻断 finding 未关闭拒绝批准；关闭必须来自不同已修复候选上的独立review。未知/任意摘要不进明文审计。
- 实际完整独立客户端 red/green：请求整改后首次后继开发领取因旧预过滤策略不正确真实失败；修复后不同开发者B领取前候选checkout及真实HIGH finding，实际新commit须继承前候选，进入epoch2，重新验证；A+B两开发贡献者均不能审查。独立reviewer不关闭HIGH被拒，明确关闭后第一有效批准仍REVIEW/QUEUED；同一人重复领取拒绝，第二独立身份批准后才DELIVER/APPROVED。
- 实际第二位reviewer已获得lease后，权威provider新增未上报FAIL立即拒绝 review_submit；删除该文件仍拒绝；较高版本由独立VERIFIER核验后，新的当前PASS引用才恢复批准。未直接合并、发布。
- Git原始tree raw mode/blob完整对比：批准依赖自身变更的结果条目与候选完全一致时标为继承，候选改写依赖条目则不享豁免；真实Git fixture通过两种结果，父项目现行范围始终约束全部路径。附带gitlink隐藏负例保持。
- 实际16/41工具（独立MCP全流程和逐响应schema）；第三方CI与外部执行器认证、实际交付、其余读/list/暂停取消/决策/对账工具仍待开发。当前只是可信本地操作和测试权威记录。
- 最终全量41/41 Rust（18持久化、8 SQLite、4真实Git、1本地证据权威、10旧领域基线）；fmt、clippy -D warnings、build、16工具真实MCP完整修复/二人验收与独立schema、架构和26表数据字典全绿。
