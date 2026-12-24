# 第十一片：真实验证领取、独立证据、审查领取

基线 96d1ea0d7ab8e198ce35bd86c2d8b72c70901456。

- Gitlink真实 Red/Green：真实临时仓库配置 diff.ignoreSubmodules=all，gitlink越权变更被隐藏（旧候选路径返回[]），修为 diff-tree -r --no-commit-id --name-only --no-renames --ignore-submodules=none -z 后明确检出该路径。
- 裸凭据与外部引用：执行自由文本只保固定安全类别/摘要和规范化摘要digest，未知内容整体打码；未经可信manager提供的 opaque external_ref 只留 unverified SHA-256，不把客户端自报标识当可信供应方引用。
- 自动领取额外限制25秒Git扫描期限、最多256公平续扫位置（仅调度提示，不为持久授权真相）；精确候选/工作引用和依赖祖先再次核验；实际工作区 checkout_sha/candidate_source_ref。累计贡献者包含本项历史和递归依赖祖先，REVIEW拒绝贡献者及已经批准同候选的reviewer。
- TDD Red：独立 evidence_manager 测试先因接口不存在真实编译失败，受信 local record manager 实现后通过；实际受控临时0700目录/0600文件，精确项目/仓库/工作项/候选epoch+SHA/来源/结论/检查类型及provider revision，路径逃逸、错误候选、共享权限拒绝。权威记录是独立本地operator生成，不是外部真实CI；不会读取任意URI或访问网络。
- 真实开发→VALIDATE 独立执行者领取→证据先REPORTED；自身即便VERIFIER也不得核验自己的证据。独立VERIFIER通过受信本地fixture记录核验。rev2 FAIL后迟到rev1 PASS仍拒绝验证成功；rev3 PASS才允许实际 VALIDATE report 进入 REVIEW。开发贡献者无法领取审查，另外独立身份可真实领取REVIEW。当前review_submit、整改/对账、交付与真实外部CI尚未完成。
- 真正MCP stdio独立客户端15/41，新增 evidence_add/evidence_verify，跨角色精确授权、候选验证、版本顺序、实际独立review claim、逐响应JSON Schema已通过。未写远端、未部署或发布。
- 最终全量40/40 Rust（18持久化、8 SQLite、3真实Git、1本地权威记录、10旧领域基线）；fmt、clippy -D warnings、build、15工具真实stdio+独立schema、架构与数据字典全通过。
