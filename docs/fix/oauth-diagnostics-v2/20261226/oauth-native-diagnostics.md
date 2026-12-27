# Native OAuth 接入失败诊断与安全复制（V2）

> **已归档，只作旧版本故障记录。** 当前机器认证不再提供换票、Basic 或旧令牌功能；新客户端请使用[邀请登记和访问密钥](../../../access-keys.zh-CN.md)。

范围：现有 Native OAuth token/revoke 接口的诊断与密钥交付；不改变 OAuth 授权、客户端身份、项目角色、Web JWT、令牌生命周期和自动执行设置。不改变数据库结构。

## 局域网与互联网使用同一个逻辑地址

服务只认部署时注册的 canonical issuer。例如本项目当前地址为 `https://co-partner.caiwenhai.cn:8443`：

- discovery: `https://co-partner.caiwenhai.cn:8443/.well-known/oauth-authorization-server`
- token: `https://co-partner.caiwenhai.cn:8443/oauth/token`
- revoke: `https://co-partner.caiwenhai.cn:8443/oauth/revoke`
- resource / MCP: `https://co-partner.caiwenhai.cn:8443/mcp`

LAN 优先通过内网 DNS 或 hosts 让该域名解析到**已经部署 TLS 并支持该域名的反向代理**地址。TLS 证书、SNI、HTTP Host、issuer 和 resource 必须仍使用规范域名及端口。DNS 不影响 OAuth 客户端身份；不要改为裸 IP issuer、HTTP、直连后端或 `curl -k`。如果尚不确定内网代理，请先由管理员核对实际监听及证书，不猜测服务器。

一次性连接测试可使用 curl `--resolve`，不改系统 DNS、不禁用验证。下面只保存返回正文到当前账户私有文件，终端显示 HTTP 状态与服务端生成的关联 ID。curl 会在交互式终端提示输客户端秘密（不要放到聊天、命令历史或截图）。`LAN_IP` 必须由管理员核实；外网测试删除 --resolve 选项，其他值保持完全一致。

```bash
HOST=co-partner.caiwenhai.cn
PORT=8443
LAN_IP=实际内网代理地址
CLIENT_ID=已注册的独立SERVICE客户端ID
ORIGIN="https://${HOST}:${PORT}"
umask 077
RESULT="$(mktemp)"
curl --silent --show-error --resolve "${HOST}:${PORT}:${LAN_IP}" \
  --user "$CLIENT_ID" \
  --data-urlencode "grant_type=client_credentials" \
  --data-urlencode "resource=${ORIGIN}/mcp" \
  --data-urlencode "scope=co-partner:mcp" \
  --output "$RESULT" \
  --write-out 'HTTP %{http_code} request_id=%header{x-request-id}\n' \
  "${ORIGIN}/oauth/token"
```

私有 RESULT 文件可能包含有效 token，按密码保管，用完删除；对外仅提供 HTTP 状态、请求 ID 与错误枚举，不提供整份结果。SDK 或客户端配置应原生使用凭据存储、TLS 验证、标准 OAuth 和 Streamable HTTP。

SERVICE 客户端采用 `client_credentials`；只传 grant_type、resource、scope 三个表单字段。Basic 用请求头认证；若改用 client_secret_post，则表单附带 client_id 和 client_secret，并彻底删除 Authorization 头。不要同时使用两种认证。不要把空的 code、code_verifier、redirect_uri 或 refresh_token 混入机器凭据请求。Public 客户端使用授权码 + PKCE，不改机密客户端认证法。Web JWT 仅在网页会话使用，不是 MCP access token。

## 一次性客户端秘密

管理工作台 → OAuth 客户端 → 新增 SERVICE/CONFIDENTIAL 客户端，秘密只在新建成功的单次回执中展示。显式点“复制客户端密钥”才写剪贴板，使用受信 HTTPS；失败时仍可手工复制当前回执。点击“我已保存”退出回执后不可重显，重载亦不可恢复。剪贴板不能替代安全凭据存储；如已泄漏或遗失，撤销旧客户端、登记新独立客户端 ID，按最小权限绑定代理。不要为了调试上传原始秘密或 token。

## 运维日志及错误解释

`/oauth/token` 与 `/oauth/revoke` 的已识别原生通道响应有 `X-Request-Id`（服务端随机 UUID，不信任传入 ID）。失败依旧返回现有 OAuth 错误码，不向客户端披露诊断原因；在受限服务 stderr 中按该 UUID 查找 JSON 行。字段固定为 event、request_id、endpoint、auth_method、grant_type、reason。任何未识别的 grant_type 仅记为 unknown；未解析请求记 unparsed。以下诊断仅供受限服务日志的管理员读取。公共 HTTP 错误保持通用，未登记、已停用、机密错误等均不公开区分：

| reason | 排查方向 |
|---|---|
| multiple_authorization / mixed_auth | 重复授权头、混用 Basic 和表单凭据 |
| malformed_basic / missing_client_id | HTTP 认证格式错误或缺少客户标识 |
| credential_shape | 提交的机密不是已发行秘密的公开格式（43 个 Base64URL 字符），检查复制粘贴、空格、引号、换行 |
| unexpected_grant_fields | 提交的 SERVICE grant 表单含禁止混入的 code/refresh/redirect/verifier。 |
| client_not_registered / client_disabled | 登记不存在 / 已停用（仅受保护日志） |
| client_id_shape / credential_method | 客户端 ID 格式不合法 / API 凭据方式与登记不一致 |
| credential_mismatch | 机密格式正确但未通过固定摘要比较（不记录比较值） |
| client_grant_type / invalid_client | 客户端类型和 grant 不匹配 / 其他统一客户端认证拒绝 |
| invalid_target / invalid_scope | 检查规范 HTTPS resource、注册授权范围 |
| invalid_grant / unsupported_grant_type / invalid_request / malformed_form | 检查 grant、交换参数、字段组合或内容类型 |
| access_denied / temporarily_unavailable | 维持现有授权与容量约束 |

服务每 60 秒的诊断窗口最多写 32 条失败详情，首条超限仅记录一个 `oauth_failure_suppressed` 固定事件，后续抑制至新窗口；正常 OAuth 响应不会因为日志预算被改变。超限请求仍有 ID，可能没有对应日志。没有以客户端、IP 或任意字符串建立的缓冲或计数器。

日志不包含客户端 ID、IP、账号、Authorization、秘密、token、摘要、原始表单、用户可控文本或异常堆栈。运维人员不应公开日志；使用已有受信运维路径，限制访问与保留期限。不增加诊断 API 或任何新的 read/write 权限。
