# 16：无租约可信证据、撤权和过时交付恢复
- 19/41 实际 MCP。新增 evidence_attest，独立 VERIFIER 对当前精确候选与受信本地 TEST/CI 记录核验并持久化；OWNER MANUAL_ATTEST 只生成明确人工 REPORTED，永不充当可信外部核验。未知真实对账/交付提供方拒绝。
- 新允许来源 B 的失败（未客户端上报）使旧人工交付确认拒绝；删掉 B FAIL 记录依然拒绝；B revision2 独立PASS 无租约attest，A revision保持10，旧双审批未涵盖B不得满足新门禁。原AUTHORIZED人工认可作废、anchor重新REVIEW，两名独立 reviewer 必须再次分别通过才可新prepare、confirm完成Run。
- 原OWNER被移除后再授权不能复活旧intent；真实协议添加第二OWNER、撤原OWNER、再授原OWNER，旧confirm拒绝、新prepare通过。变更审核者engine使既有intent废止且当前prepare拒绝，恢复engine仍不能使用旧intent。策略变化、项目禁用或相关成员/执行配置的安全撤权均使已授权且未执行的人工认可失效。MANUAL_ACCEPT拒UNKNOWN（无外部副作用，不制造永久对账挂起）。
- 历史审批当前资格复用claim安全约束（实际profile、冻结与当前准入engine/capabilities/路径以及role、enabled）。新来源真实独立协议覆盖之前的关系除法修复。
- 全量Rust41/41、fmt、clippy -D warnings、真实MCP 19工具及独立schema、构建、架构8负例、中文数据字典检查通过。没有远端写或真实外部交付；HTTP、全量其他22工具及可信merge/release对接仍待实现。
