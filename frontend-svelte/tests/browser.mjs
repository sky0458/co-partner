import assert from "node:assert/strict";
import { createServer } from "node:https";
import http from "node:http";
import net from "node:net";
import { readFileSync } from "node:fs";
import { chromium } from "@playwright/test";
const cfg = JSON.parse(readFileSync(0, "utf8"));
const proxy = createServer(
  { key: readFileSync(cfg.key), cert: readFileSync(cfg.cert) },
  (req, res) => {
    const upstream = http.request(
      {
        hostname: "127.0.0.1",
        port: cfg.port,
        method: req.method,
        path: req.url,
        headers: req.headers,
      },
      (back) => {
        res.writeHead(back.statusCode, back.headers);
        back.pipe(res);
      },
    );
    upstream.on("error", () => res.destroy());
    req.pipe(upstream);
  },
);
let tunnels = new Set();
proxy.on("upgrade", (req, s, head) => {
  s.setNoDelay(true);
  const up = net.connect(cfg.port, "127.0.0.1", () => {
    up.setNoDelay(true);
    up.write(
      req.method +
        " " +
        req.url +
        " HTTP/1.1\r\n" +
        Object.entries(req.headers)
          .map(([k, v]) => k + ": " + v)
          .join("\r\n") +
        "\r\n\r\n",
    );
    if (head.length) up.write(head);
    up.pipe(s);
    s.pipe(up);
  });
  tunnels.add(s);
  s.on("close", () => {
    tunnels.delete(s);
    up.destroy();
  });
  up.on("error", () => s.destroy());
  s.on("error", () => up.destroy());
});
await new Promise((ok) => proxy.listen(cfg.outer, "127.0.0.1", ok));
let b;
try {
  b = await chromium.launch({
    headless: true,
    executablePath: process.env.OBSERVER_CHROME || undefined,
    args: [
      "--ignore-certificate-errors-spki-list=" + cfg.spki,
      "--disable-gpu",
      "--disable-dev-shm-usage",
    ],
  });
  const page = await b.newPage({ viewport: { width: 1360, height: 860 } });
  page.setDefaultTimeout(6500);
  await page.addInitScript(() => {
    const send = WebSocket.prototype.send;
    WebSocket.prototype.send = function (data) {
      const msg = JSON.parse(data);
      if (msg.op === "subscribe" && msg.query?.topic === "tasks") {
        window.__observerSample ??= {};
        window.__observerSample.sent = performance.now();
        const request = msg.request;
        const observe = (e) => {
          const f = JSON.parse(e.data);
          if (f.request === request) {
            window.__observerSample.received = performance.now();
            this.removeEventListener("message", observe);
          }
        };
        this.addEventListener("message", observe);
      }
      return send.call(this, data);
    };
  });
  const wire = [];
  const transactions = [];
  const failures = [];
  page.on("request", (r) =>
    transactions.push([r.method(), new URL(r.url()).pathname]),
  );
  page.on("pageerror", (e) => failures.push(e.message));
  page.on("websocket", (w) => {
    w.on("framereceived", (f) => {
      try {
        wire.push(JSON.parse(String(f.payload)).type);
      } catch {}
    });
  });
  await page.goto(cfg.origin);
  await page.getByLabel("访问令牌").fill(cfg.owner);
  await page.getByRole("button", { name: "连接", exact: true }).click();
  await page.getByRole("button", { name: "Visible A", exact: true }).waitFor();
  assert.equal(
    await page.getByText("Other workspace", { exact: true }).count(),
    0,
  );
  assert.ok((await page.locator("tbody tr").count()) <= 24);
  if (cfg.screenshots)
    await page.screenshot({ path: cfg.screenshots + "/desktop-light.png" });
  await page.getByRole("button", { name: "Visible A", exact: true }).click();
  await page.getByText("Document evidence", { exact: false }).waitFor();
  await page.getByText("执行记录", { exact: false }).last().waitFor();
  await page
    .getByRole("complementary", { name: "需求详情" })
    .getByText("Cloud fixture worker", { exact: false })
    .waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "代理", exact: true }).first().click();
  await page
    .getByRole("button", { name: /Cloud fixture worker/ })
    .getByText("活跃执行 1", { exact: false })
    .waitFor();
  await page.getByRole("button", { name: /Cloud fixture worker/ }).click();
  await page.getByRole("button", { name: "Visible A", exact: true }).waitFor();
  assert.equal(
    await page.getByRole("button", { name: "Priority B", exact: true }).count(),
    0,
  );
  await page.getByRole("button", { name: "重置", exact: true }).click();
  await page.getByRole("button", { name: "看板", exact: true }).click();
  await page.getByRole("button", { name: /Priority B/ }).waitFor();
  await page.getByRole("button", { name: "列表", exact: true }).click();
  await page.getByLabel("外观").selectOption("dark");
  assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
  // New business record comes in through the existing authenticated HTTP MCP boundary, never the UI socket.
  async function ownerRpc(name, args) {
    const r = await page.request.post(cfg.origin + "/mcp", {
      headers: {
        Authorization: "Bearer " + cfg.owner,
        Accept: "application/json, text/event-stream",
        "MCP-Protocol-Version": "2025-11-25",
      },
      data: {
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: { name, arguments: args },
      },
    });
    assert.equal(r.status(), 200);
    const body = await r.text();
    const event = body.split("\n").find((line) => line.startsWith("data: "));
    const result = JSON.parse(event ? event.slice(6) : body).result
      ?.structuredContent;
    assert.equal(
      result?.ok,
      true,
      name + ": " + (result?.error?.code || "invalid MCP response"),
    );
    return result.result;
  }
  function create(title) {
    return ownerRpc("co_partner_requirement_create", {
      project_id: cfg.project,
      idempotency_key: "browser-" + crypto.randomUUID(),
      title,
      body_markdown: "Companion update",
      acceptance_criteria: [],
    });
  }
  async function setMember(enabled) {
    const { project } = await ownerRpc("co_partner_project_get", {
      project_id: cfg.project,
    });
    await ownerRpc("co_partner_project_member_set", {
      project_id: cfg.project,
      principal_id: cfg.otherPrincipal,
      idempotency_key: "browser-member-" + crypto.randomUUID(),
      expected_revision: project.revision,
      roles: ["READER"],
      enabled,
      reason: "Disposable browser acceptance: live scope change",
    });
  }
  // Start a real browser MutationObserver before stimulus; wait for the next paint frame.
  async function paint(text, only, term) {
    return page.evaluate(
      ({ text, only, term }) =>
        new Promise((resolve, reject) => {
          const started = performance.now();
          if (term !== null) window.__observerSample = { started };
          let done = false;
          const observer = new MutationObserver(check);
          const timer = setTimeout(() => {
            observer.disconnect();
            reject(Error("Visible row timeout: " + text));
          }, 5000);
          function check() {
            const list = [...document.querySelectorAll("tbody .tasktitle")];
            if (
              done ||
              !list.some((r) => r.textContent.trim() === text) ||
              (only && list.length !== 1)
            )
              return;
            done = true;
            observer.disconnect();
            clearTimeout(timer);
            requestAnimationFrame(() =>
              requestAnimationFrame(() => resolve(performance.now() - started)),
            );
          }
          observer.observe(document.body, {
            subtree: true,
            childList: true,
            characterData: true,
          });
          if (term !== null) {
            const field = document.querySelector(
              'input[aria-label="搜索需求"]',
            );
            field.value = term;
            field.dispatchEvent(new Event("input", { bubbles: true }));
          }
          check();
        }),
      { text, only, term },
    );
  }
  const performanceSamples = [];
  for (let i = 0; i < (cfg.performance ? 20 : 1); i++) {
    const name = "Live update " + i;
    const [elapsed] = await Promise.all([
      paint(name, false, null),
      create(name),
    ]);
    performanceSamples.push(elapsed);
  }
  assert.ok(wire.includes("delta"));
  const old = wire.filter((x) => x === "snapshot").length;
  for (const s of tunnels) s.destroy();
  await page.waitForTimeout(900);
  await page.getByRole("button", { name: "Visible A", exact: true }).waitFor();
  assert.ok(wire.filter((x) => x === "snapshot").length > old);
  const hot = [];
  const transport = [];
  for (let i = 0; i < (cfg.performance ? 20 : 2); i++) {
    const q = i % 2 ? "Visible A" : "Priority B";
    hot.push(await paint(q, true, q));
    transport.push(
      await page.evaluate(() => {
        const s = window.__observerSample;
        return [
          Math.round(s.sent - s.started),
          Math.round(s.received - s.sent),
          Math.round(performance.now() - s.received),
        ];
      }),
    );
  }
  await page.getByRole("button", { name: "重置", exact: true }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Visible A", exact: true }).click();
  await page.getByText("Document evidence", { exact: false }).waitFor();
  if (cfg.screenshots)
    await page.screenshot({
      path: cfg.screenshots + "/mobile-detail-dark.png",
    });
  await page.getByRole("button", { name: "关闭详情" }).click();
  assert.ok(await page.locator("nav.bottom").isVisible());
  await page.getByRole("button", { name: "退出", exact: true }).click();
  await page.getByLabel("访问令牌").fill(cfg.other);
  await page.getByRole("button", { name: "连接", exact: true }).click();
  await page
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  assert.equal(await page.getByText("Visible A", { exact: true }).count(), 0);
  await setMember(true);
  await page.getByRole("button", { name: "Visible A", exact: true }).click();
  await page.getByText("Document evidence", { exact: false }).waitFor();
  await setMember(false);
  await page
    .getByText("Document evidence", { exact: false })
    .waitFor({ state: "hidden" });
  await page
    .getByRole("button", { name: "Visible A", exact: true })
    .waitFor({ state: "hidden" });
  assert.deepEqual(failures, []);
  assert.ok(
    transactions.every(
      ([method, path]) => method !== "GET" || !path.startsWith("/api/"),
    ),
  );
  assert.ok(
    transactions.filter(([m, p]) => m === "POST" && p === "/ui/session")
      .length >= 3,
  );
  const p95 = (a) =>
    Number(
      [...a].sort((a, b) => a - b)[Math.ceil(a.length * 0.95) - 1].toFixed(1),
    );
  console.log(
    JSON.stringify({
      checks:
        "desktop/mobile TLS login, list-board-detail, actual MCP->WS delta, reconnect snapshot, two identities and live grant/revocation, theme, 24-row bound",
      hotP95ms: p95(hot),
      commitRequestToVisibleP95ms: p95(performanceSamples),
      samples: hot.length,
      filterTimings: transport,
      loadRows: cfg.performance ? 10000 : 0,
    }),
  );
  if (cfg.performance) {
    assert.ok(p95(hot) <= 100, "hot filter P95 exceeds 100ms");
    assert.ok(
      p95(performanceSamples) <= 250,
      "commit-to-visible P95 exceeds 250ms",
    );
  }
} finally {
  await b?.close();
  for (const s of tunnels) s.destroy();
  proxy.closeAllConnections();
  await new Promise((ok) => proxy.close(ok));
}
