# 受信部署配置样例（占位符，不含真实凭据）

本页只提供配置形状及边界，**不能直接复制至真实系统开启公网服务**。真实Linux账户、域名、TLS、GitHub仓库及权限、外部代理与物理资源需用户确认。生产验收前仅在隔离测试环境运行；不需要Codex或Python运行服务。

## 环境变量样例

```ini
CO_PARTNER_HTTP_ENABLED=1
CO_PARTNER_HTTP_BIND=127.0.0.1:8080
CO_PARTNER_ORIGIN=https://mcp.example.invalid
CO_PARTNER_TRUSTED_GIT_URL=https://github.com/example/placeholder
CO_PARTNER_TRUSTED_GIT_CHECKOUT=/srv/co-partner/trusted-checkout
CO_PARTNER_GITHUB_BINDINGS_FILE=/etc/co-partner/workflow-bindings.json
CO_PARTNER_GITHUB_DELIVERY_BINDINGS_FILE=/etc/co-partner/delivery-bindings.json
CO_PARTNER_TRUSTED_RESOURCES_FILE=/etc/co-partner/resource-registry.json
```

Web 登录 JWT 与 MCP 访问密钥独立。机器接入仅使用[邀请、客户端登记与访问密钥](../../../access-keys.zh-CN.md)；不需要配置外部身份提供者。对于私有repo，只在用户授权的deployment secret管理中配置最小只读 CO_PARTNER_GITHUB_READ_TOKEN；此示例没有该变量值。真实制品验证若使用受信本地build authority，采用 CO_PARTNER_TRUSTED_EVIDENCE_ROOT 替代GITHUB_BINDINGS_FILE（不能同时启用两套证据manager），私有build目录中ARTIFACT PASS必须是实际文件与绑定候选的SHA256。GitHub CI-only配置上无法获得生产Release artifact证明，请勿因此改用假provider文件。

## GitHub authority binding 形状

```json
[
  {
    "repository_url": "https://github.com/example/placeholder",
    "repository_id": 123,
    "workflow_id": 456,
    "workflow_path": ".github/workflows/ci.yml",
    "workflow_blob_sha": "0000000000000000000000000000000000000000",
    "source": "github-actions:456",
    "check_key": "ci",
    "allowed_events": ["workflow_dispatch"]
  }
]
```

数值ID和blob是示意值，不能通过真实验证；实际配置仅审阅并核对真实仓库/CI文件及传递依赖后使用。新候选报告后用确切受配work ref触发新的受信workflow dispatch（真实外部触发需授权，服务不主动发出）。所有真实外部merge/release执行需授权；此服务只持久意图和只读核对。

## Canonical global resource registry 形状

```json
{
  "generation": 1,
  "resources": [
    {
      "key": "global:fixture-shared-target",
      "projects": [
        "00000000-0000-4000-8000-000000000001",
        "00000000-0000-4000-8000-000000000002"
      ]
    }
  ]
}
```

示意UUID仅为格式，实际值取真实注册Project。物理资源必须全局仅一个经operator确定的canonical key；各项目不能用不同别名绕过真实排他。每次授权变化严格+1 generation，空resources显式撤销全局能力，旧实例在DB事务边界被拒。升级0007前必须停所有旧版服务及CLI。外部设备自身应验证全局外部lease/fence，不用worker局部fence代替。

## Linux 服务端（systemd 示例，未在用户目标机器部署）

```ini
[Unit]
Description=Co-Partner MCP local resource server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=co-partner
Group=co-partner
UMask=0077
WorkingDirectory=/srv/co-partner
EnvironmentFile=/etc/co-partner/service.env
ExecStart=/opt/co-partner/co-partner serve-http /srv/co-partner/private/control.sqlite
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ReadWritePaths=/srv/co-partner/private
ReadOnlyPaths=/etc/co-partner /srv/co-partner/trusted-checkout
ProtectHome=true

[Install]
WantedBy=multi-user.target
```

实际受信账户创建专用0700 private目录、控制checkout独立0700并限制外部执行者写权限。将各配置放在安全owner路径中；真实secret文件必须最小读权限、不得进入Git和日志。可信checkout更新由独立已授权同步管理器负责，不因服务例子提供了路径而自动远端写入。生产上线需检查systemd策略与实际TLS代理绝对路径和所有平台特性兼容。

## TLS反向代理（nginx 形式示例，需目标proxy实际验证）

```nginx
# http context (values example only; tune to real traffic)
limit_req_zone $binary_remote_addr zone=co_partner_rate:10m rate=10r/s;
limit_conn_zone $binary_remote_addr zone=co_partner_conn:10m;
map $http_upgrade $co_up_conn { default upgrade; '' close; }

server {
    listen 443 ssl;
    server_name mcp.example.invalid;
    ssl_certificate     /etc/ssl/example/fullchain.pem;
    ssl_certificate_key /etc/ssl/example/private.key;
    client_max_body_size 1m;
    client_header_timeout 10s;
    client_body_timeout 15s;
    large_client_header_buffers 4 8k;
    keepalive_timeout 30s;
    limit_req zone=co_partner_rate burst=20 nodelay;
    limit_conn co_partner_conn 20;

    location = /mcp {
        proxy_pass http://127.0.0.1:8080/mcp;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header Connection "";
        proxy_set_header X-Forwarded-For "";
        proxy_set_header X-Forwarded-Proto "";
        proxy_request_buffering on;
        proxy_buffering off;
        proxy_connect_timeout 5s;
        proxy_read_timeout 65s;
    }

    location = /observe {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $co_up_conn;
        proxy_buffering off;
    }
    # Same-origin registration, credential-protected Web control plane and static UI.
    # The application restricts its routes; removed machine-auth paths return 404.
    location = /health { return 404; }
    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header Connection "";
        proxy_set_header X-Forwarded-For "";
        proxy_set_header X-Forwarded-Proto "";
    }
}
```

实际必须另外用独立default TLS server拒绝未知Host，配防火墙只开放443、确保8080不可公网直达，以真实证书/域名验证请求Host、MCP Origin、邀请登记及密钥撤销、代理超时/速率、长请求及网络故障。不以示例中占位域名或仅本地认证fixture作为生产通过。证书私钥路径仅示意，不应读、复制或上传实际密钥。
