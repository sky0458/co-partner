# 21：分页和增量读取性能、重试窗口实际一致性
- 0005迁移：11项对应分页/最近执行查询索引，27表，完整中文索引释义及实际schema指纹更新。需求状态SQL查询先筛选再分页，updated_since 同时按当前冻结Run及WorkItem真实更新时间；原有内容更新时间仅作为一部分，独立真实stdio pause 之后增量查询捕获改变后的PAUSED。未核验Git base可进入eligible hint，claim仍真实核验，避免后配置manager后永久遗漏。
- 独立规模脚本：`python scripts/measure_read_keyset.py --rows 50000 --rounds 50 --binary target/debug/co-partner`，本地SQLite 3.55.0 5万真实fixture需求、50条深页、50次，读取 Rust实际SQL。新索引前 SQL p50 11.225ms/p95 12.117ms，计划临时排序；后0.047/0.058ms，ix_requirement_page稳定keyset、无该临时排序。独立真实native RMCP+SQLx+JSON首50条状态筛选页 p50 5.476ms/p95 7.367ms（50次）。仅隔离fixture，非生产压力或真实远端数据，需扩展混合工作流规模。
- 实际冲突：冻结retry 10–300s、当前1–5s，独立STOPPED后可安全释放但任务BLOCKED RETRY_POLICY_CONFLICT，不早重试；未修复策略时resume拒绝，当前策略恢复兼容后显式resume才RETRY_WAIT。对账阻塞不走普通暂停恢复；非对账已暂停BLOCKED只可恢复原BLOCKED，不越过根因。
- 41 MCP全量真实stdio和82 schema、Rust41/41、fmt、clippy、架构8负例、中文字典检查通过；验收差距矩阵独立保存。未远端写、未正式发布。
