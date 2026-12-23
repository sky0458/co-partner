# 第十二片：权威最新证据水位

基线 fcdec3af8157137794767a920905921d5091081b。

- 独立审查指出客户端选择旧证据文件导致权威最新未入库 FAIL 不可见。TDD Red：evidence_manager 新增独立 scope latest 测试实际编译失败；现 manager 直接扫描受信根有界记录、按完整 scope 单调 provider_revision 获取权威最新版，拒同版本矛盾，调用方不能决定 latest。
- 0003 新增 evidence_provider_heads（26表、中文全链字典/DDL/指纹同步），不改0001/0002。独立观察先事务持久化 watermarks+脱敏审计，业务门禁拒绝也保留新FAIL；同版本冲突置CONFLICT，新较高版本才更新。数据库门禁要求 manager 当时最新PASS、持久化水位一致、且该确切版本有独立已验证 evidence，缺失/回滚/不一致均拒绝。
- 实际真实候选VALIDATE领取后，已入库rev3 PASS、权威根新增未上报rev4 FAIL，VALIDATE报告拒绝且独立事务保存head4 FAIL；移除新FAIL文件仍拒绝旧PASS。独立核验rev5 PASS后成功进入REVIEW，权威根又出现未上报rev6 FAIL时，独立 reviewer 实际领取拒绝；移除rev6依旧拒绝。审查领取和原 assignment 重放均刷新权威水位。
- 当前本地受信记录 authority 不是外部真实CI；生产外部CI manager及review_submit/交付即时门禁是后续工作。未远程写和发布。
- 最终全量40/40 Rust，fmt/clippy -D warnings/build、15工具真实MCP逐响应schema、架构、26表中文数据字典/DDL/真实全链迁移验证均通过。
