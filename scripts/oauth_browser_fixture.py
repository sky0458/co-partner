"""Real Chromium authorization-code round trip. Only generated fixture secrets arrive on stdin."""

import json, os, sys
from urllib.parse import urlsplit
from playwright.sync_api import sync_playwright


def main():
    args = json.load(sys.stdin)
    with sync_playwright() as p:
        b = p.chromium.launch(
            executable_path=os.environ.get("OBSERVER_CHROME") or None,
            args=["--ignore-certificate-errors-spki-list=" + args["pin"]],
        )
        try:
            page = b.new_page()
            page.set_default_timeout(15000)
            page.on(
                "response",
                lambda r: (
                    print(
                        "browser endpoint", urlsplit(r.url).path, r.status, flush=True
                    )
                    if ("/.well-known" in r.url or "/ui/" in r.url)
                    else None
                ),
            )
            page.on(
                "requestfailed",
                lambda r: print(
                    "browser transport", urlsplit(r.url).path, r.failure, flush=True
                ),
            )
            page.goto(args["site"])
            page.get_by_role("button", name="使用 OAuth 登录工作台").click()
            try:
                page.locator("#username").wait_for(timeout=6000)
            except Exception:
                print(
                    "browser failed login stage",
                    urlsplit(page.url).path,
                    "displayed",
                    page.get_by_role("status").all_text_contents(),
                    flush=True,
                )
                raise
            page.locator("#username").fill(args["user"])
            page.locator("#password").fill(args["pw"])
            page.locator("#kc-login").click()
            page.locator(".conn[data-state=live]").wait_for()
            page.get_by_role("button", name=args["title"], exact=True).wait_for()
            assert "/oauth/callback?" not in page.url
            page.get_by_role("button", name="退出", exact=True).click()
            page.get_by_role("button", name="使用 OAuth 登录工作台").wait_for()
            print(
                "PASS: real Chromium IdP login, exact redirect, HTTPS auth, WSS snapshot of the enrolled project and explicit OAuth logout"
            )
        finally:
            b.close()


if __name__ == "__main__":
    main()
