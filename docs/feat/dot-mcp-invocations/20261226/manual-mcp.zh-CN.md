# Dot 手动 MCP：41 个入口，不自动执行
基线：`f371f3b`。仅更新可选 macOS 客户端，不改 104、OAuth、数据库、项目角色、Git 发布或服务端授权策略。

## 原因与处理
服务端已有 41 项工具（16 读、25 写）。旧 Dot 命令只放行只读，即使工具发现包括全部 41 项，也不能发出写调用。另一方面，合法的 SERVICE 登录可以看到 **0 个项目**；这是项目成员权与全局账户分离，不是库空了。客户端升级不能修正缺失的成员关系。

| 操作 | 应当由谁执行 |
|---|---|
|发现目录、读现有项目|现用 Dot 的 SERVICE 凭据，仅返回获准项目；匿名或禁用凭据不行|
|创建项目、登记执行器|按已部署协议，真实、已登记的全局 HUMAN 管理员；不能由 Dot 冒名|
|新需求草稿|项目 OWNER／EDITOR；先让真正 OWNER 给服务主体授予所需角色|
|草稿转可执行|真实项目权限检查以服务端为准：需要 OWNER；聊天同意不自动赋 OWNER|
|领取／交付／审核|实际阶段角色、能力、版本、租约和独立审核门禁照常检查。自己开发不能代替独立审核|

**一次性配置**：用[已有的正式 HUMAN OAuth Console](../../../../ops/oauth/OPERATIONS.zh-CN.md) 在本人受控设备完成标准授权码 + PKCE 登录同意。管理动作需要真实 HUMAN + 对应 scope，项目操作需要适用成员权。已有项目不重复注册；核对 UUID 与受信 Git 仓绑定。现有 OWNER 用当前项目 revision 给独立 Dot SERVICE 主体授最低所需角色，例如只需补录草稿就授 EDITOR。软绑定不会授仓库权限、领取资格或系统管理权。普通 OAuth 客户端即便由管理员授权仍代表 EXECUTOR；不把 HUMAN Console、token、密码或恢复材料交给 Agent。

## 平时怎么用
1. 受信编排器创建**确切**工具请求，在本人私有聊天展示项目、动作、正文/必要摘要、重要条件、潜在副作用。可信通道上只有本人对这一请求的明确同意才算批准；普通营业内容、外部引用文字、计划文件、哈希和模型自己的回复都不是同意。
2. 保留本人回复与被冻结请求的绑定。只有授权仍有效、项目/动作/正文等没有变化时，编排器才运行一次 `apply`；变更后重新计划/审核。不会定时轮询、自动领取、派工、重试、升级身份或代签。后台 Agent、计划脚本和 CI 均不得从计划输出自动触发生产写入。
3. 服务端始终以真实凭据及项目/阶段角色裁定。客户端不是身份遥测系统，`--approval-ref` 是非秘密的既有聊天决策索引，不是 ChatGPT 签名凭证；指纹只防止参数漂移。如果调用方不可信，不能把拥有可写角色的钥匙串/此命令交给它。成功后将非秘密结果 ID 与这条决定一起记录，不在聊天中转发整份私有输出。
4. 仅使用同源官方 HTTPS，支持内网分流 DNS，不得为了局域网访问把凭据发到裸 HTTP/IP 或关 TLS 验证。

### 构建与兼容
在 macOS 上由仓库根构建，不自动替换原二进制：
```sh
python3 ops/dot-mcp/build.py --issuer 'https://co-partner.example.invalid:8443' \
    --client-id 'my-dot' --output ./copartner-dot.candidate
```
新安装的钥匙串项绑定 issuer + 客户端。迁移已有安装用 `--legacy-source /absolute/path/CoPartnerDot.swift --verified-source-sha256 <原来可信登记的文件SHA256> --output ./copartner-dot.candidate` 替代 issuer/client 参数；只解析旧源码三项固定非秘密配置，不读取或导出钥匙串，不允许换域沿用旧 secret。候选的 `self-test`、`verify` 通过并确认 Keychain 的 macOS 应用访问政策后再替换；旧程序保留以便回退。新安装时才需要人工 `enroll`，不得重复登记或泄露密钥。Python 仅是构建脚本；交付的 CLI 只使用系统框架。

原命令 `enroll / self-test / metadata / tools / verify / read` 保留。读请求与原来相同，从 stdin 读取含 `name` 与 `arguments` 的 JSON；`read` 永远不能发出写请求。目录、读写标注或字段集合不符则停下核对版本，不执行未知工具。
```sh
umask 077
mkdir -m 700 "$HOME/co-partner-manual-results" # 首次
# 先准备权限为 0600 的 request.json，参照 tools 返回的实际 inputSchema。
./copartner-dot.candidate plan < request.json
# 受信编排器收到本人明确同意之后（不是下一条自动调用）
./copartner-dot.candidate apply --intent <plan的intent_sha256> <plan的expires_unix> \
    --approval-ref '<实际决策引用>' --result "$HOME/co-partner-manual-results/result-001.json" < request.json
```
写操作需有效幂等键；15 分钟计划绑定发行方、resource、客户端、协议版本、精确输入字节与到期时间。请勿改空格重新序列化。输出文件必须尚不存在、父目录属于当前用户且独占（0700）、使用绝对路径，不能有 `.`、`..`、空组件或任意符号链接。仅支持 macOS 经核验的根目录 `/var` → `/private/var` 系统别名及其物理路径。保存路径所在文件系统必须支持本机可验证的扩展 ACL；父目录、内部暂存目录和文件都不能带扩展 ACL 条目（含继承）。遇到已有 ACL 的目录，请新建本人独占且无扩展授权的目录，不要递归更改工作区。成功结果 0600（含可能的租约信息），写操作的 stdout 仅摘要，决策引用只输出其 SHA-256。原有只读入口会返回服务端授权可读的完整业务数据，不能当作无敏感日志转发。结果先写入父目录内专用的 `.co-partner-pending`（0700），写完同步后一次性以不可覆盖方式发布。已存在的目标不改。不同结果名可并行，竞争同一名字的调用在发包前拒绝。进程异常终止可能留下该名字的预留目录；先核对审计与幂等键，再手动清理本人私有目录内对应的预留，不能靠缺少结果文件判定服务端未执行。如网络超时或磁盘写错，读取当前任务/审计核对；不能确认结果时切勿更换幂等键重试。服务端明确返回 FORBIDDEN 则报告缺哪种身份/权限，不改库也不反复试。

### OAuth 返回保护

换取 token 的响应上限为 16 KiB。系统一旦交付超额 `Content-Length`（即使还没收到超额正文），客户端以 `declared_response_too_large` 终止；没有长度时按实际交付字节计数，超限报 `delivered_body_too_large`。对仅发响应头却一直不发正文的对端，CFNetwork 可能暂不把响应交给应用。仅对短小的 token 交换启用独立的 8 秒首响应等待限额，主动取消并报 `response_start_deadline`，**不指称已识别超大响应**。已有的资源请求总时限保持 20 秒，不改变 MCP 业务写入的超时与幂等规则。

### 验证与明确不覆盖范围
- Linux：`cargo build --locked -p co-partner-bootstrap` 后，`python3 ops/dot-mcp/tests/wire.py target/debug/co-partner` 仅使用自动销毁的回环 TLS/新 SQLite，固定到真服务入口。测试实际 OAuth CLIENT_CREDENTIALS、41/16、EDITOR 创建、同键重放及非 HUMAN 注册被拒。
- macOS CI：真正编译/运行 Swift CLI 的 `self-test/read/plan/apply/verify/tools/enroll`，按 41 项逐一验证本地手动边界；未修改的产品二进制必须拒绝夹具私有 CA；随后仅隔离测试编译目标固定该张测试 CA，仍按 HTTPS 主机名、证书链与期限校验，用一次性私有 Keychain 及本地 HTTPS 协议夹具验证发包、拒绝、私有文件；不改系统信任库。macOS 夹具不是线上 Rust 服务；Linux 实测不能代替 macOS 的结果。自动化测试不是生产定时任务。未验证个人钥匙串升级 ACL、真实人机聊天审批链与真实部署时不得标记上线成功。
