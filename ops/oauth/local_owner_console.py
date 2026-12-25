#!/usr/bin/env python3
"""Optional LOCAL human-only MCP console; the server needs no Python or extra service.
Requires the official mcp SDK 1.29.0. User signs into the normal HTTPS authorization page.
Tokens remain in process memory; no passwords or tokens accepted as arguments or printed.
"""
import argparse
import asyncio
import json
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
import sys
import httpx
from mcp import ClientSession
from mcp.client.auth import OAuthClientProvider
from mcp.client.streamable_http import streamable_http_client
from mcp.shared.auth import OAuthClientMetadata, OAuthClientInformationFull


class MemoryStorage:
    def __init__(self, client):
        self.client = client
        self.tokens = None

    async def get_client_info(self):
        return self.client

    async def set_client_info(self, value):
        # Client must remain the exact previously registered client; do not dynamically register.
        if value.client_id != self.client.client_id:
            raise RuntimeError("Unexpected client registration")

    async def get_tokens(self):
        return self.tokens

    async def set_tokens(self, value):
        self.tokens = value


async def direct(resource, cid, scope, redirect_uri, redirect_handler, callback_handler, command, arguments):
    origin = resource.removesuffix("/mcp")
    metadata = OAuthClientMetadata(redirect_uris=[redirect_uri], token_endpoint_auth_method="none", scope=scope)
    storage = MemoryStorage(OAuthClientInformationFull(client_id=cid, **metadata.model_dump()))
    auth = OAuthClientProvider(resource, metadata, storage, redirect_handler, callback_handler)
    async with httpx.AsyncClient(auth=auth, follow_redirects=False, timeout=35.0, trust_env=False) as http:
        try:
            async with streamable_http_client(resource, http_client=http) as (read, write, _):
                async with ClientSession(read, write) as session:
                    await session.initialize()
                    if command == "list":
                        tools = await session.list_tools()
                        print(json.dumps([t.model_dump(mode="json") for t in tools.tools], ensure_ascii=False, indent=2))
                    else:
                        print(json.dumps({"tool": command, "arguments": arguments}, ensure_ascii=False, indent=2))
                        if input(f"本人执行此请求，请输入 CALL {command}: ") != f"CALL {command}":
                            print("No MCP action sent.")
                            return
                        result = await session.call_tool(command, arguments)
                        print(json.dumps(result.model_dump(mode="json"), ensure_ascii=False, indent=2))
        finally:
            # Separate HTTP client: do not send an MCP bearer on the AS revocation endpoint.
            if storage.tokens:
                async with httpx.AsyncClient(follow_redirects=False, timeout=15, trust_env=False) as as_http:
                    revoke = await as_http.post(origin + "/oauth/revoke", data={"client_id": cid, "token": storage.tokens.refresh_token or storage.tokens.access_token})
                    if revoke.status_code != 200:
                        print("授权撤销未确认；请在受控管理入口撤销该客户端。", file=sys.stderr)
                storage.tokens = None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--resource", required=True)
    parser.add_argument("--client-id", required=True)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--admin", action="store_true")
    parser.add_argument("--tool", default="list")
    parser.add_argument("--args-file", type=Path)
    args = parser.parse_args()
    if not (sys.stdin.isatty() and sys.stdout.isatty()):
        raise SystemExit("本人控制台只能在受保护的交互终端使用。")
    u = urlsplit(args.resource)
    if u.scheme != "https" or u.path != "/mcp" or u.username or u.password or u.query or u.fragment or not u.hostname:
        raise SystemExit("使用经过本人核实的原生 HTTPS /mcp 资源。")
    origin = args.resource.removesuffix("/mcp")
    if args.tool != "list" and not args.tool.startswith("co_partner_"):
        raise SystemExit("未知工具名称")
    arguments = json.loads(args.args_file.read_text()) if args.args_file else {}
    if not isinstance(arguments, dict):
        raise SystemExit("工具参数应为 JSON 对象")
    if input(f"核实资源 {args.resource} 与本人预登记客户端 {args.client_id}，输入 AUTHORIZE {args.client_id}: ") != f"AUTHORIZE {args.client_id}":
        return
    captured = None
    event = threading.Event()

    class Callback(BaseHTTPRequestHandler):
        def log_message(self, *unused):
            pass

        def do_GET(self):
            nonlocal captured
            p = urlsplit(self.path)
            values = parse_qs(p.query, keep_blank_values=True)
            valid = (
                self.client_address[0] == "127.0.0.1"
                and self.headers.get("Host") == f"127.0.0.1:{self.server.server_port}"
                and p.path == "/callback"
                and not p.netloc
                and not event.is_set()
                and values.get("iss") == [origin]
                and len(values.get("state", [])) == 1
                and len(values.get("code", [])) == 1
                and bool(values["code"][0] and values["state"][0])
            )
            self.send_response(200 if valid else 400)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Referrer-Policy", "no-referrer")
            self.end_headers()
            self.wfile.write(("授权已返回，请在原终端继续。" if valid else "无效回调；未授权。").encode())
            if valid:
                captured = (values["code"][0], values["state"][0])
                event.set()

    httpd = HTTPServer(("127.0.0.1", args.port), Callback)
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    redirect_uri = f"http://127.0.0.1:{httpd.server_port}/callback"

    async def redirect(url):
        if urlsplit(url).scheme != "https" or not url.startswith(origin + "/oauth/authorize?"):
            raise RuntimeError("拒绝非预期授权签发方")
        if not webbrowser.open(url):
            raise RuntimeError("无法打开本机浏览器，未继续授权")

    async def callback():
        if not await asyncio.to_thread(event.wait, 300):
            raise RuntimeError("授权超时")
        return captured

    try:
        scope = "co-partner:mcp co-partner:admin" if args.admin else "co-partner:mcp"
        asyncio.run(direct(args.resource, args.client_id, scope, redirect_uri, redirect, callback, args.tool, arguments))
    finally:
        captured = None
        httpd.shutdown()
        httpd.server_close()


if __name__ == "__main__":
    main()
