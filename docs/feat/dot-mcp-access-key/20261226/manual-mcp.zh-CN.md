# 小O 在 Mac 上接入 Co-Partner
这版仅支持新 Access Key。小O通过管理员给它的专属邀请直接完成登记，**不接受任意已有 Key**。服务端给同次登记返回的两个公开 client_id 完全一致、密钥能完成 MCP 协商和41项工具清单校验后，本机才将登记号与凭据共同存进本机独立钥匙串条目。客户端不请求旧 OAuth、旧会话和旧钥匙串均不参与。

**首次使用**
1. 登录 https://co-partner.example.com:8443/ → 管理工作台 → 接入邀请 → 选择启用的“小O”。默认只读；如需写入选“沿用现有项目权限”。每个邀请单次使用、15分钟有效，不发聊天。
2. 为小O复制邀请链接 **不要先在浏览器登记**。打开终端运行 `"$HOME/Library/Application Support/CoPartnerDot/copartner-dot" enroll`。确认管理员已为小O选对主体后键入 `REGISTER`，再粘贴完整邀请链接。确认指令正常回显，只有下一步的邀请链接不回显；确认指令输错时不会发送登记请求；不要把链接当命令行参数。
3. 运行 `"$HOME/Library/Application Support/CoPartnerDot/copartner-dot" verify`。成功返回登记号、41个工具、16个只读和可见项目数。可见0个项目不等于认证失败。授权的主体由受信管理员签发邀请时决定；服务端登记回执证实本次客户/密钥是同一登记，不回显执行主体，客户端不能独立证明管理员选择的是谁。
4. 需替换本机登记时，用新的小O定向邀请和 `re-enroll`。必须键入 `REPLACE <现有登记号>`，再粘贴新邀请。旧条目只有在新登记校验成功后才替换。服务端旧客户端不会自动撤销，请在管理工作台确认新登记正常后撤销旧登记。拒绝使用未知原始Key覆盖本机凭据。登记提交后发生超时/保存失败时不要自动重试；管理员可查看最近登记，撤销孤立条目后签发新邀请。

**Muse** 使用管理员发给Muse的另一条邀请，在浏览器的登记页输入名称 → 登记并生成访问密钥。连接器选 Streamable HTTP，地址 https://co-partner.example.com:8443/mcp，认证选 Bearer，向其安全录入框粘贴密钥本身。最后验证 initialize → tools/list → co_partner_project_list。别把小O邀请、回执和钥匙串值交给Muse。需要项目权限时由管理员单独授予。

`read` 仅允只读；`plan` 仅在本地生成计划；`apply` 必须提交原计划原始字节、时限、批准引用与受保护的回执路径。计划绑定真实登记号；重新登记后须重新审批。写调用报错不自动重试。无常驻进程或定时器。

生产固定 TLS 来源、拒绝重定向；除一次性登记 POST /api/clients/register 外仅向 /mcp 发送 Bearer。生产构建不包含测试证书/模拟凭据来源：
```sh
python3 ops/dot-mcp/build.py --issuer https://co-partner.example.com:8443 --client-profile xiaoo-dot --output /path/to/new-output
```

