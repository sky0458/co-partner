# 第八片：可信本地 Git 基准

基线 c9b3b82b7f8a82453c7d95cf3135b2ed2f0bce49。

- Red：新增 git_base 独立真实临时 Git 测试，cargo test --offline -p co-partner-infrastructure --test git_base 实际因 LocalGitManager/TrustedGit 不存在编译失败。实现后真实 git init/commit 证明对象及祖先，拒绝错误仓库、目标引用、假 OID、无关历史。只读本地操作，无真实远端联系。Tokio process 新依赖 signal-hook-registry 从 crates.io 下载后离线可构建。
- 0002 新增 run_base_proofs（25 表），不修改0001，真实先应用旧迁移然后 SQLx 打开升级成功。完整迁移链生成中文数据字典、schema指纹和设计DDL一致。
- 可信启动者以精确 URL、canonical checkout 显式映射；真实 Git origin、对象格式、commit 类型、目标 ref、基准祖先、重复观察 ref/origin 检查。清除继承环境，禁用网络 protocol、hooks、替换对象，有限并行与超时。仅本地可信 OS 用户和受信 checkout；不把本地 ref 等同远端最新。
- 实际 MCP stdio 独立 Python 客户端建立临时 Git 仓库：可信映射启动后错误 OID 返回 EVIDENCE_UNVERIFIED，真实 OID 冻结 Run=VERIFIED；重启后读取与原始完整回执一致。未配置仍 UNVERIFIED；历史 proof 不直接构成新的领取授权，领取必须再核验。
- 10/41真实工具未增加，完成真实基础设施验证；下一步 claim 必须交叉冻结与当前策略、角色、能力和资源、并发事务，不能冒称已实际领取。
