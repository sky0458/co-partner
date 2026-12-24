# 17：真实签名 keyset 页与统一当前核验证据
- 23/41 MCP：新增 project_list（仅实际成员，不给全局管理员额外读权）、delivery_get、evidence_list 和 execution_list；SQLite查询使用参数化过滤和稳定二元组 time/id 排序，不用 OFFSET。
- 每库本地私有 signing_key 迁移0004，独立 OS 随机源生成，HMAC-SHA256 签名绑定认证主体、接口、过滤、项目、排序、页大小；10分钟固定有效窗口；跨进程同数据库稳定、跨身份/篡改/页大小变化拒绝；真实协议 fixture 独立测试签名已过期内容返回 CURSOR_EXPIRED。密钥无 API 输出；保留完整中文列/约束字典，迁移链27表，实际 fingerprint 重新生成并校验。
- 双VERIFIER同候选同head：撤原VERIFIER后备用仍有真实核验证据，旧审批不得因其他合法核验而算通过；旧intent废止、独立新审批重新关联有效证据后才可prepare，confirm显式引用撤权evidence id拒绝，改用备用独立证据才完成Run。统一本候选当前证据关系查询与审查关系除法，历史证据列表仍可读以保留事实。
- Rust 41/41，build、clippy、fmt、真实MCP 23工具与独立schema、架构及8负例、27表中文字典全绿。无远端写、无正式合并/发布、无实际远端CI。剩余18个工具及生产认证/可信外部执行和交付提供方。
