import assert from "node:assert/strict";
import { createServer } from "node:https";
import http from "node:http";
import net from "node:net";
import { readFileSync } from "node:fs";
import { chromium, request } from "@playwright/test";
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
  const context = await b.newContext({
    viewport: { width: 1360, height: 860 },
  });
  // A browser profile can have one current HttpOnly login, never a machine key.
  // Independent authenticated profiles model different humans; separate real API
  // sessions issue keys and apply role changes without replacing a UI cookie.
  async function apiLogin(who) {
    const http = await request.newContext({ baseURL: cfg.origin });
    const st = await (await http.get("/ui/web/status")).json();
    const { login, password } = cfg.users[who];
    const r = await http.post("/ui/web/login", {
      headers: { Origin: cfg.origin, "X-CP-CSRF": st.csrf },
      data: { login, password, csrf: st.csrf },
    });
    assert.equal(r.status(), 200);
    return {
      http,
      headers: {
        Origin: cfg.origin,
        "X-CP-CSRF": (await r.json()).session.csrf,
      },
    };
  }
  const api = {};
  for (const who of ["admin", "owner", "stress"])
    api[who] = await apiLogin(who);
  const keys = {};
  for (const [who, actor_id] of Object.entries(cfg.actors)) {
    const { http, headers } = api.admin;
    const i = await http.post("/ui/manage/identity", {
      headers,
      data: {
        operation_id: crypto.randomUUID(),
        command: { action: "inviteClient", actor_id, read_only: false },
      },
    });
    assert.equal(i.status(), 200);
    const invite = new URL((await i.json()).invitation_url).hash.slice(
      "#invite=".length,
    );
    const r = await http.post("/api/clients/register", {
      data: {
        invitation: invite,
        name: "browser-qualification-" + who,
        version: "test",
      },
    });
    assert.equal(r.status(), 201);
    keys[who] = (await r.json()).key.access_key;
  }
  async function enter(p, who) {
    const u = cfg.users[who];
    await p.getByLabel("登录名", { exact: true }).fill(u.login);
    await p.getByLabel("密码", { exact: true }).fill(u.password);
    const [loginResult] = await Promise.all([
      p.waitForResponse(
        (r) =>
          new URL(r.url()).pathname === "/ui/web/login" &&
          r.request().method() === "POST",
      ),
      p.getByRole("button", { name: "登录", exact: true }).click(),
    ]);
    assert.equal(
      loginResult.status(),
      200,
      "real Web login failed for isolated " + who,
    );
  }
  async function separate() {
    return await (
      await b.newContext({ viewport: { width: 1360, height: 860 } })
    ).newPage();
  }
  function session(p, attempt = crypto.randomUUID(), method = "POST") {
    return p.evaluate(
      async ({ attempt, method }) => {
        const st = await (await fetch("/ui/web/status")).json();
        const r = await fetch("/ui/session", {
          method,
          headers: {
            "X-CP-CSRF": st.session?.csrf || st.csrf,
            "X-Co-Partner-Attempt": attempt,
          },
        });
        return {
          status: r.status,
          data: r.status === 201 ? await r.json() : null,
        };
      },
      { attempt, method },
    );
  }
  const page = await context.newPage();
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
  await enter(page, cfg.owner);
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
    .locator('article[data-fact-kind="execution"]')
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
  async function ownerRpc(name, args, authToken = cfg.owner, rpcPage = page) {
    if (name === "co_partner_project_member_set") {
      const { http, headers } = api[authToken];
      const r = await http.post("/ui/manage/business", {
        headers,
        data: { action: "memberSet", input: args },
      });
      assert.equal(r.status(), 200);
      return await r.json();
    }
    const r = await rpcPage.request.post(cfg.origin + "/mcp", {
      headers: {
        Authorization: "Bearer " + keys[authToken],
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
  // A terminal older run must not label the current v2 draft. The native MCP is the oracle.
  for (const h of cfg.history) {
    const exact = "Historical " + h.terminal + " v2";
    const official = await ownerRpc("co_partner_requirement_get", {
      project_id: cfg.project,
      requirement_id: h.id,
    });
    assert.equal(official.requirement.derived_status, "DRAFT");
    assert.equal(official.requirement.latest_run_id, null);
    const row = page.getByRole("row", { name: new RegExp(exact) });
    await row.waitFor();
    assert.ok((await row.textContent()).includes("草稿"));
  }
  const canonicalSummary = await ownerRpc("co_partner_project_get", {
    project_id: cfg.project,
  });
  await page.getByLabel("状态", { exact: true }).selectOption("DRAFT");
  await page
    .getByRole("button", { name: "Historical DONE v2", exact: true })
    .waitFor();
  await page.getByRole("button", { name: "看板", exact: true }).click();
  await page.getByRole("button", { name: /Historical DONE v2/ }).waitFor();
  await page.getByRole("button", { name: /Historical CANCELLED v2/ }).waitFor();
  await page.getByRole("button", { name: "列表", exact: true }).click();
  await page.getByLabel("状态", { exact: true }).selectOption("DONE");
  await page
    .getByRole("button", { name: "Historical DONE v2", exact: true })
    .waitFor({ state: "hidden" });
  assert.equal(
    canonicalSummary.status_summary.requirements_by_status.DONE ?? 0,
    0,
  );
  assert.ok(canonicalSummary.status_summary.requirements_by_status.DRAFT >= 3);
  await page.getByRole("button", { name: "重置", exact: true }).click();
  await page
    .getByRole("button", { name: "Historical DONE v2", exact: true })
    .click();
  const bodyArea = page.getByRole("complementary", { name: "需求详情" });
  const content = bodyArea.locator(".requirement-body");
  await content.waitFor();
  let combined = "";
  let bodyPages = 0;
  for (;;) {
    const next = bodyArea.getByRole("button", { name: "正文下一页" });
    combined += await content.textContent();
    bodyPages++;
    if (await next.isDisabled()) break;
    await next.click();
    await content.waitFor();
    assert.ok(bodyPages < 40, "body paging must be bounded");
  }
  assert.equal(
    combined,
    cfg.body,
    "full legal body including Unicode/NUL must survive paging",
  );
  assert.equal(Buffer.byteLength(combined), 256 * 1024);
  await bodyArea.getByText("DONE", { exact: false }).last().waitFor();
  console.log(
    "Current draft uses head revision; terminal run remains historical; full 256KiB UTF-8 body read in " +
      bodyPages +
      " pages.",
  );
  await page.keyboard.press("Escape");

  // A shared profile cannot hold two simultaneous Web logins. A cross-tab logout
  // revokes the old session; a delayed outgoing WS proof cannot restore it.
  const tab = await separate();
  tab.setDefaultTimeout(6500);
  await tab.goto(cfg.origin);
  await tab.addInitScript(() => {});
  await enter(tab, cfg.owner);
  await tab.getByRole("button", { name: "Visible A", exact: true }).waitFor();
  const sibling = await tab.context().newPage();
  await sibling.goto(cfg.origin);
  await sibling
    .getByRole("button", { name: "Visible A", exact: true })
    .waitFor();
  const retired = await session(tab);
  assert.equal(retired.status, 201);
  await sibling.getByRole("button", { name: "退出", exact: true }).click();
  await enter(sibling, cfg.other);
  await sibling
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  async function dial(p, ticket) {
    return p.evaluate(DIAL, ticket);
  }
  const DIAL = ({ attempt, proof }) =>
    new Promise((resolve, reject) => {
      const u = new URL("/observe", location.href);
      u.protocol = "wss:";
      const s = new WebSocket(u, [
        "co-partner.observe.v1",
        "cp-attempt." + attempt,
        "cp-proof." + proof,
      ]);
      const timeout = setTimeout(() => {
        s.close();
        reject(Error("ticket test timeout"));
      }, 4000);
      s.onopen = () => {
        if (s.protocol !== "co-partner.observe.v1") {
          clearTimeout(timeout);
          s.close();
          reject(Error("proof echoed"));
          return;
        }
        s.send(
          JSON.stringify({
            op: "subscribe",
            id: "scope",
            request: "scope",
            query: { topic: "projects", limit: 100 },
          }),
        );
      };
      s.onmessage = (ev) => {
        const f = JSON.parse(ev.data);
        if (f.type !== "snapshot") return;
        clearTimeout(timeout);
        resolve(f.rows.map((r) => r.label));
        s.close();
      };
      s.onclose = () => {
        clearTimeout(timeout);
        resolve(null);
      };
    });
  assert.equal(await dial(sibling, retired.data), null);
  assert.equal(
    await sibling.getByText("Visible A", { exact: true }).count(),
    0,
  );
  assert.equal(
    await page.getByText("Other workspace", { exact: true }).count(),
    0,
  );
  const [a, z] = await Promise.all([session(page), session(sibling)]);
  assert.equal(a.status, 201);
  assert.equal(z.status, 201);
  assert.deepEqual(
    await Promise.all([dial(page, a.data), dial(sibling, z.data)]),
    [["observer-visible"], ["observer-private"]],
  );
  assert.equal(await dial(page, a.data), null);
  const c = await session(page),
    d = await session(sibling);
  assert.equal(
    await dial(page, { attempt: c.data.attempt, proof: d.data.proof }),
    null,
  );
  assert.equal((await session(sibling, c.data.attempt, "DELETE")).status, 403);
  assert.equal((await session(page, c.data.attempt, "DELETE")).status, 204);
  assert.equal(await dial(page, c.data), null);
  const early = crypto.randomUUID();
  await session(page, early, "DELETE");
  assert.equal((await session(page, early)).status, 409);
  await tab.context().close();
  console.log(
    "Two real HttpOnly JWT profiles, shared-profile logout and stale proof, parallel WS, replay, nonce mismatch, cross-user denial and cancellation verified.",
  );
  // A legal 100-criterion requirement with maximum-size control-heavy text must
  // remain readable under the frame cap, not reconnect or truncate its evidence.
  await page
    .getByRole("button", { name: "Wide criteria", exact: true })
    .click();
  await page
    .getByText("Every criterion is readable.", { exact: true })
    .waitFor();
  await page.getByText("wide-000", { exact: false }).first().waitFor();
  const visibleIds = new Set();
  const detailPanel = page.getByRole("complementary", { name: "需求详情" });
  for (let n = 0; n < 10; n++) {
    await detailPanel.locator("article[data-fact-kind]").first().waitFor();
    const ids = await detailPanel
      .locator('article[data-fact-kind="criterion"]')
      .evaluateAll((rows) =>
        rows.map((row) => row.textContent.match(/wide-\d{3}/)?.[0]),
      );
    for (const id of ids) {
      assert.ok(id);
      assert.ok(!visibleIds.has(id));
      visibleIds.add(id);
    }
    const next = detailPanel.getByRole("button", { name: "更多记录" });
    if (await next.isDisabled()) break;
    const before = await detailPanel
      .locator("article[data-fact-kind]")
      .first()
      .textContent();
    await next.click();
    await page.waitForFunction((prior) => {
      const first = document.querySelector("article[data-fact-kind]");
      return !!first && first.textContent !== prior;
    }, before);
  }
  assert.equal(
    visibleIds.size,
    100,
    "all criterion IDs are accessible through actual UI pagination",
  );
  const fetched = await page.evaluate(
    async ({ owner, project, id }) => {
      const attempt = crypto.randomUUID();
      const r = await fetch("/ui/session", {
        method: "POST",
        headers: {
          "X-CP-CSRF": (await (await fetch("/ui/web/status")).json()).session
            .csrf,
          "X-Co-Partner-Attempt": attempt,
        },
      });
      if (r.status !== 201) throw Error("fixture login failed");
      const t = await r.json();
      const u = new URL("/observe", location.href);
      u.protocol = "wss:";
      const ws = new WebSocket(u, [
        "co-partner.observe.v1",
        "cp-attempt." + attempt,
        "cp-proof." + t.proof,
      ]);
      return new Promise((resolve, reject) => {
        let page = 0,
          maxBytes = 0;
        const found = [];
        const timer = setTimeout(() => {
          ws.close();
          reject(Error("bounded detail timed out"));
        }, 10000);
        const next = () =>
          ws.send(
            JSON.stringify({
              op: "subscribe",
              id: "detail" + page,
              request: "detail" + page,
              query: {
                topic: "detail",
                project,
                requirement: id,
                page,
                limit: 40,
              },
            }),
          );
        ws.onopen = next;
        ws.onclose = () => {
          clearTimeout(timer);
          reject(Error("detail socket closed before full read"));
        };
        ws.onmessage = (ev) => {
          const f = JSON.parse(ev.data);
          if (f.type !== "snapshot") return;
          maxBytes = Math.max(
            maxBytes,
            new TextEncoder().encode(ev.data).length,
          );
          found.push(
            ...f.rows.filter((x) => x.kind === "criterion").map((x) => x.data),
          );
          ws.send(JSON.stringify({ op: "unsubscribe", id: "detail" + page }));
          if (f.meta.more) {
            page++;
            next();
            return;
          }
          clearTimeout(timer);
          resolve({ found, maxBytes, pages: page + 1 });
          ws.close();
        };
      });
    },
    { owner: cfg.owner, project: cfg.project, id: cfg.wideRequirement },
  );
  assert.equal(fetched.found.length, 100);
  assert.deepEqual(
    fetched.found.sort((a, b) => a.id.localeCompare(b.id)),
    cfg.criteria,
  );
  assert.ok(fetched.maxBytes < 600000);
  assert.ok(fetched.pages >= 3);
  console.log(
    "100 legal maximum-byte criteria fully read; max snapshot " +
      fetched.maxBytes +
      " B over " +
      fetched.pages +
      " pages.",
  );
  await page.keyboard.press("Escape");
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
  await enter(page, cfg.other);
  await page
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  assert.equal(await page.getByText("Visible A", { exact: true }).count(), 0);
  await setMember(true);
  await page.getByRole("button", { name: "Visible A", exact: true }).click();
  await page.getByText("Document evidence", { exact: false }).waitFor();
  await page.getByRole("button", { name: "关闭详情" }).click();
  await page
    .getByRole("button", { name: "Historical DONE v2", exact: true })
    .click();
  await page.locator(".requirement-body").waitFor();
  await page.getByRole("button", { name: "正文下一页" }).click();
  await page.locator(".requirement-body").waitFor();
  const prev = await ownerRpc("co_partner_requirement_get", {
    project_id: cfg.project,
    requirement_id: cfg.history[1].id,
  });
  await ownerRpc("co_partner_requirement_update", {
    project_id: cfg.project,
    requirement_id: cfg.history[1].id,
    expected_revision: prev.requirement.revision,
    idempotency_key: "browser-version-" + crypto.randomUUID(),
    title: "Historical DONE v3",
    body_markdown: "A new revision replaces the current body.",
    acceptance_criteria: [{ id: "ok", text: "Render only authorized facts." }],
    reason: "Disposable revision-switch acceptance",
  });
  await page
    .getByText("A new revision replaces the current body.", { exact: true })
    .waitFor();
  assert.equal(
    await page.getByRole("button", { name: "正文下一页" }).isDisabled(),
    true,
  );
  assert.equal(
    await page.getByRole("button", { name: "正文上一页" }).isDisabled(),
    true,
  );
  await setMember(false);
  await page
    .getByText("A new revision replaces the current body.", { exact: true })
    .waitFor({ state: "hidden" });
  await page
    .getByText("Document evidence", { exact: false })
    .waitFor({ state: "hidden" });
  await page
    .getByRole("button", { name: "Visible A", exact: true })
    .waitFor({ state: "hidden" });
  // Removing any human project role revokes all current Web JWTs, including
  // this tab. Independent re-login must restore only the remaining project.
  await page.getByLabel("登录名", { exact: true }).waitFor();
  assert.equal(
    (await (await page.request.get(cfg.origin + "/ui/web/status")).json())
      .authenticated,
    false,
  );
  await enter(page, cfg.other);
  await page
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  await page.getByRole("button", { name: "退出", exact: true }).click();
  // Real authenticated wide directory and task fixtures. Inspect physical frames independently
  // while exercising the production Svelte client; no partial view is accepted as success.
  function observeWide(p) {
    const logical = [],
      problems = [];
    let maxPhysical = 0,
      parts = 0;
    p.on("websocket", (w) => {
      const queries = new Map(),
        pending = new Map();
      w.on("framesent", (e) => {
        try {
          const f = JSON.parse(String(e.payload));
          if (f.op === "subscribe")
            queries.set(f.id + ":" + f.request, f.query.topic);
        } catch {}
      });
      w.on("framereceived", (e) => {
        try {
          const raw = String(e.payload);
          maxPhysical = Math.max(maxPhysical, Buffer.byteLength(raw));
          let f = JSON.parse(raw);
          const key = f.id + ":" + f.request;
          if (f.type === "part") {
            parts++;
            const k = key + ":" + f.seq;
            let a = pending.get(k);
            if (!a) {
              a = [];
              pending.set(k, a);
            }
            if (a.length !== f.index)
              throw Error("noncontiguous physical fragment");
            a.push(f.data);
            if (a.length !== f.count) return;
            const body = a.join("");
            if (Buffer.byteLength(body) !== f.bytes)
              throw Error("wrong byte count");
            pending.delete(k);
            f = JSON.parse(body);
            logical.push({
              topic: queries.get(key),
              type: f.type,
              bytes: Buffer.byteLength(body),
              count: f.rows?.length ?? f.upsert?.length ?? 0,
            });
          } else if (f.type === "snapshot" || f.type === "delta") {
            logical.push({
              topic: queries.get(key),
              type: f.type,
              bytes: Buffer.byteLength(raw),
              count: f.rows?.length ?? f.upsert?.length ?? 0,
            });
          }
        } catch (err) {
          problems.push(err.message);
        }
      });
    });
    return {
      logical,
      problems,
      get maxPhysical() {
        return maxPhysical;
      },
      get parts() {
        return parts;
      },
    };
  }
  const wide = await separate();
  wide.setDefaultTimeout(10000);
  const wideWire = observeWide(wide);
  async function login(p, token) {
    await p.goto(cfg.origin);
    await enter(p, token);
  }
  async function waitTasks(p, n) {
    try {
      await p.waitForFunction(
        (expected) =>
          document.querySelectorAll("tbody .tasktitle").length === expected,
        n,
      );
    } catch (e) {
      console.log(
        "wide task wait diagnostic",
        await p.evaluate(() => ({
          count: document.querySelectorAll("tbody .tasktitle").length,
          state: document.querySelector(".conn")?.textContent,
          project: document.querySelector('select[aria-label="项目"]')?.value,
          agent: document.querySelector('select[aria-label="代理"]')?.value,
          empty: document.querySelector(".empty")?.textContent,
          title: document.querySelector("h1")?.textContent,
        })),
        wideWire.logical.slice(-12),
        wideWire.problems,
      );
      throw e;
    }
  }
  await login(wide, cfg.stressToken);
  await waitTasks(wide, 24);
  await wide.waitForFunction(
    () =>
      document.querySelector('select[aria-label="项目"]')?.options.length ===
        101 &&
      document.querySelector('select[aria-label="代理"]')?.options.length ===
        101,
  );
  const titles = await wide.locator("tbody .tasktitle").allTextContents();
  assert.equal(new Set(titles).size, 24);
  assert.ok(
    titles.every(
      (t) => Buffer.byteLength(t) === 4096 && t.startsWith("Wide task "),
    ),
  );
  for (const [topic, count] of [
    ["tasks", 24],
    ["projects", 100],
    ["agents", 100],
  ]) {
    assert.ok(
      wideWire.logical.some(
        (x) =>
          x.topic === topic &&
          x.type === "snapshot" &&
          x.count === count &&
          x.bytes > 768 * 1024,
      ),
      "expected fragmented " + topic,
    );
  }
  assert.ok(wideWire.maxPhysical <= 768 * 1024);
  await wide.getByRole("button", { name: "下一页", exact: true }).click();
  await waitTasks(wide, 1);
  await wide.getByRole("button", { name: "上一页", exact: true }).click();
  await waitTasks(wide, 24);
  async function resetWide() {
    // The selected tail-directory item has no tasks. Wait for its actual settled
    // empty-result render before exercising pointer reset, not while changing layout.
    await wide.getByText("没有匹配的需求", { exact: true }).waitFor();
    await wide.evaluate(() => {
      window.__resetHits = [];
      document.addEventListener(
        "click",
        (e) => {
          window.__resetHits.push(
            e.target instanceof HTMLElement
              ? e.target.textContent?.slice(0, 20)
              : "unknown",
          );
        },
        { capture: true, once: true },
      );
    });
    const reset = wide.getByRole("button", { name: "重置", exact: true });
    await reset.click();
    const clicks = await wide.evaluate(() => window.__resetHits);
    assert.ok(
      clicks.some((x) => x?.includes("重置")),
      "reset pointer did not reach button: " + JSON.stringify(clicks),
    );
    await wide.waitForFunction(
      () =>
        document.querySelector('select[aria-label="项目"]')?.value === "" &&
        document.querySelector('select[aria-label="代理"]')?.value === "",
    );
    assert.equal(
      await wide
        .getByRole("combobox", { name: "项目", exact: true })
        .inputValue(),
      "",
    );
    assert.equal(
      await wide
        .getByRole("combobox", { name: "代理", exact: true })
        .inputValue(),
      "",
    );
  }
  async function lastDirectory(p, name) {
    await p.getByRole("button", { name, exact: true }).first().click();
    for (let i = 0; i < 4; i++) {
      const before = await p
        .locator(".directory-card strong")
        .first()
        .textContent();
      await p
        .locator("section.panel")
        .filter({
          has: p.getByRole("heading", { name: name + "目录", exact: true }),
        })
        .getByRole("button", { name: "下一页", exact: true })
        .click();
      await p.waitForFunction((old) => {
        const el = document.querySelector(".directory-card strong");
        return !!el && el.textContent !== old;
      }, before);
    }
    assert.equal(await p.locator(".directory-card").count(), 5);
  }
  await lastDirectory(wide, "项目");
  const longCard = wide
    .locator(".directory-card")
    .filter({ hasText: "Wide project 100" });
  await longCard.getByRole("button", { name: "查看完整Git引用" }).click();
  const refPanel = wide.getByRole("complementary", { name: "完整Git引用" });
  let ref = "";
  for (let i = 0; i < 16; i++) {
    const text = refPanel.locator(".requirement-body");
    await text.waitFor();
    ref += await text.textContent();
    const next = refPanel.getByRole("button", { name: "引用下一页" });
    if (await next.isDisabled()) break;
    await next.click();
  }
  assert.equal(ref, cfg.longRef);
  await refPanel.getByRole("button", { name: "关闭Git引用" }).click();
  await longCard.getByRole("button").first().click();
  assert.equal(
    await wide
      .getByRole("combobox", { name: "项目", exact: true })
      .inputValue(),
    cfg.stressProjects[100],
  );
  await resetWide();
  await lastDirectory(wide, "代理");
  const lastAgent = wide
    .locator(".directory-card")
    .filter({ hasText: "Wide agent 100" });
  await lastAgent.getByRole("button").click();
  assert.equal(
    await wide
      .getByRole("combobox", { name: "代理", exact: true })
      .inputValue(),
    cfg.stressAgents[100],
  );
  await resetWide();
  await waitTasks(wide, 24);
  const beforeReconnect = wideWire.logical.filter(
    (x) => x.topic === "tasks" && x.type === "snapshot",
  ).length;
  for (const socket of tunnels) socket.destroy();
  await wide.waitForTimeout(1000);
  await waitTasks(wide, 24);
  assert.ok(
    wideWire.logical.filter((x) => x.topic === "tasks" && x.type === "snapshot")
      .length > beforeReconnect,
  );

  // Grant and revoke an entire wide project; the observer must deliver a complete
  // fragmented delta and remove it without stale pieces surviving authorization changes.
  const reader = await separate();
  reader.setDefaultTimeout(10000);
  const readerWire = observeWide(reader);
  await login(reader, cfg.other);
  await reader
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  async function stressMember(enabled) {
    const { project } = await ownerRpc(
      "co_partner_project_get",
      { project_id: cfg.stressProject },
      cfg.stressToken,
      wide,
    );
    await ownerRpc(
      "co_partner_project_member_set",
      {
        project_id: cfg.stressProject,
        principal_id: cfg.otherPrincipal,
        idempotency_key: "wide-reader-" + crypto.randomUUID(),
        expected_revision: project.revision,
        roles: ["READER"],
        enabled,
        reason: "Isolated wide delta acceptance",
      },
      cfg.stressToken,
      wide,
    );
  }
  await stressMember(true);
  await reader.waitForFunction(
    () =>
      document.querySelectorAll("tbody .tasktitle").length === 24 &&
      [...document.querySelectorAll("tbody .tasktitle")].every((x) =>
        x.textContent.startsWith("Wide task "),
      ),
  );
  await reader.waitForFunction(
    () =>
      document.querySelector('select[aria-label="代理"]')?.options.length ===
      101,
  );
  assert.ok(
    readerWire.logical.some(
      (x) => x.topic === "tasks" && x.type === "delta" && x.bytes > 768 * 1024,
    ),
    "wide tasks delta missing",
  );
  assert.ok(
    readerWire.logical.some(
      (x) => x.topic === "agents" && x.type === "delta" && x.bytes > 768 * 1024,
    ),
    "wide agents delta missing",
  );

  // Bounded shared cache: several genuine sockets retain wide pages until the service
  // returns a scoped LIMIT_EXCEEDED, keeps the socket, and recovers space on unsubscribe.
  for (const p of [wide, reader])
    await p.evaluate(() => {
      const sockets = [];
      const open = async (token) => {
        const attempt = crypto.randomUUID();
        const r = await fetch("/ui/session", {
          method: "POST",
          headers: {
            "X-CP-CSRF": (await (await fetch("/ui/web/status")).json()).session
              .csrf,
            "X-Co-Partner-Attempt": attempt,
          },
        });
        if (r.status !== 201) throw Error("budget fixture cannot mint");
        const t = await r.json(),
          url = new URL("/observe", location.href);
        url.protocol = "wss:";
        const ws = new WebSocket(url, [
          "co-partner.observe.v1",
          "cp-attempt." + attempt,
          "cp-proof." + t.proof,
        ]);
        await new Promise((yes, no) => {
          ws.onopen = yes;
          ws.onerror = no;
        });
        sockets.push(ws);
        return sockets.length - 1;
      };
      const get = (ws, id, query) =>
        new Promise((resolve, reject) => {
          let chunks = [];
          const timer = setTimeout(() => {
            cleanup();
            reject(Error("budget response timeout"));
          }, 6000);
          function cleanup() {
            clearTimeout(timer);
            ws.removeEventListener("message", receive);
            ws.removeEventListener("close", closed);
          }
          function closed() {
            cleanup();
            reject(Error("request closed instead of scoped feedback"));
          }
          function receive(e) {
            let f = JSON.parse(e.data);
            if (f.id !== id) return;
            if (f.type === "part") {
              chunks.push(f.data);
              if (chunks.length !== f.count) return;
              f = JSON.parse(chunks.join(""));
            }
            cleanup();
            resolve(f.type === "error" ? f.code : f.type);
          }
          ws.addEventListener("message", receive);
          ws.addEventListener("close", closed);
          ws.send(JSON.stringify({ op: "subscribe", id, request: id, query }));
        });

      window.__budget = {
        open,
        get: (i, id, q) => get(sockets[i], id, q),
        state: (i) => sockets[i].readyState,
        release: (i, id) =>
          new Promise((resolve, reject) => {
            const ws = sockets[i];
            const timer = setTimeout(() => {
              cleanup();
              reject(Error("unsubscribe barrier timeout"));
            }, 6000);
            function cleanup() {
              clearTimeout(timer);
              ws.removeEventListener("message", accept);
            }
            function accept(e) {
              if (JSON.parse(e.data).type !== "pong") return;
              cleanup();
              resolve();
            }
            ws.addEventListener("message", accept);
            ws.send(JSON.stringify({ op: "unsubscribe", id }));
            // Frames on a WebSocket are processed in order. A pong after this
            // unsubscribe proves the shared budget release has been applied.
            ws.send(JSON.stringify({ op: "ping" }));
          }),
        close: () =>
          Promise.all(
            sockets.map(
              (s) =>
                new Promise((resolve) => {
                  if (s.readyState === WebSocket.CLOSED) {
                    resolve();
                    return;
                  }
                  s.addEventListener("close", resolve, { once: true });
                  s.close();
                }),
            ),
          ),
      };
    });
  const budget = await (async () => {
    let result = null,
      filled = 0,
      recovery = null;
    const held = [];
    try {
      const peers = await Promise.all(
        [wide, reader, wide, reader, wide, reader].map(async (p) => ({
          p,
          i: await p.evaluate(() => window.__budget.open()),
        })),
      );
      const get = (peer, id, query) =>
        peer.p.evaluate(
          ({ i, id, query }) => window.__budget.get(i, id, query),
          { i: peer.i, id, query },
        );
      const big = { topic: "agents", project: cfg.stressProject, limit: 100 };
      const initial = await Promise.all(
        peers.map((x) => get(x, "budget0", big)),
      );
      initial.forEach((r, k) => {
        assert.equal(r, "snapshot");
        filled++;
        held.push([peers[k], "budget0"]);
      });
      for (const peer of peers) {
        if (result) break;
        for (let j = 1; j < 8; j++) {
          const id = "budget" + j;
          const r = await get(peer, id, big);
          if (r === "snapshot") {
            filled++;
            held.push([peer, id]);
            continue;
          }
          result = r;
          assert.equal(
            await peer.p.evaluate((i) => window.__budget.state(i), peer.i),
            1,
          );
          const [release, sub] = held.shift();
          await release.p.evaluate(
            ({ i, id }) => window.__budget.release(i, id),
            { i: release.i, id: sub },
          );
          recovery = await get(peer, "recovery", {
            topic: "projectRef",
            project: cfg.stressProject,
            limit: 1,
            page: 0,
          });
          break;
        }
      }
      return { result, filled, recovery, simultaneous: 6 };
    } finally {
      for (const p of [wide, reader])
        await p.evaluate(() => window.__budget.close());
    }
  })();
  assert.equal(budget.result, "LIMIT_EXCEEDED");
  assert.equal(budget.recovery, "snapshot");
  await reader
    .getByRole("combobox", { name: "项目", exact: true })
    .selectOption(cfg.stressProject);
  await reader
    .getByRole("combobox", { name: "代理", exact: true })
    .selectOption(cfg.stressAgents[0]);
  await reader.waitForFunction(
    () => document.querySelectorAll("tbody .tasktitle").length === 24,
  );
  await reader.locator("tbody .tasktitle").first().click();
  await reader.getByText("Wide logical packet task", { exact: true }).waitFor();
  await reader.getByRole("article", { name: "当前活跃代理" }).waitFor();
  await stressMember(false);
  await reader
    .getByText("Wide logical packet task", { exact: true })
    .waitFor({ state: "hidden" });
  await reader.getByLabel("登录名", { exact: true }).waitFor();
  assert.equal(
    (await (await reader.request.get(cfg.origin + "/ui/web/status")).json())
      .authenticated,
    false,
  );
  await enter(reader, cfg.other);
  await reader
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  assert.equal(
    await reader
      .getByRole("combobox", { name: "项目", exact: true })
      .inputValue(),
    "",
  );
  assert.equal(
    await reader
      .getByRole("combobox", { name: "代理", exact: true })
      .inputValue(),
    "",
  );
  assert.equal(
    await reader.getByText("Wide project 000", { exact: false }).count(),
    0,
  );
  assert.equal(
    await reader.getByText("Wide agent 000", { exact: false }).count(),
    0,
  );

  assert.ok(
    await reader
      .locator("tbody .tasktitle")
      .evaluateAll((rows) =>
        rows.every((x) => !x.textContent.startsWith("Wide task ")),
      ),
  );
  assert.ok(
    wideWire.maxPhysical <= 768 * 1024 && readerWire.maxPhysical <= 768 * 1024,
  );
  assert.deepEqual(wideWire.problems, []);
  assert.deepEqual(readerWire.problems, []);
  console.log(
    JSON.stringify({
      wideSnapshots: wideWire.logical.filter(
        (x) => x.type === "snapshot" && x.bytes > 768 * 1024,
      ),
      wideGrantDeltas: readerWire.logical.filter(
        (x) => x.type === "delta" && x.bytes > 768 * 1024,
      ),
      maxPhysical: Math.max(wideWire.maxPhysical, readerWire.maxPhysical),
      parts: wideWire.parts + readerWire.parts,
      budget,
    }),
  );
  await lastDirectory(wide, "项目");
  await wide
    .locator(".directory-card")
    .filter({ hasText: "Wide project 100" })
    .getByRole("button")
    .first()
    .click();
  await wide.getByLabel("搜索需求").fill("private prior search");
  await wide.getByRole("button", { name: "退出", exact: true }).click();
  await enter(wide, cfg.other);
  await wide
    .getByRole("button", { name: "Other workspace", exact: true })
    .waitFor();
  assert.equal(await wide.getByLabel("搜索需求").inputValue(), "");
  assert.equal(
    await wide
      .getByRole("combobox", { name: "项目", exact: true })
      .inputValue(),
    "",
  );
  assert.equal(
    await wide
      .getByRole("combobox", { name: "代理", exact: true })
      .inputValue(),
    "",
  );
  assert.equal(
    await wide.getByText("Wide project 100", { exact: false }).count(),
    0,
  );
  assert.equal(
    await wide.getByText("Wide agent 100", { exact: false }).count(),
    0,
  );
  console.log(
    "Same-tab identity transition and scoped revocation clear private selection IDs, labels, detail and keyword.",
  );
  await reader.close();
  await wide.close();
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
        "desktop/mobile TLS, list-board-detail, exact terminal-history draft, complete max UTF-8 body, revision/permission change, two parallel tab sessions/replay and delayed logout, actual MCP->WS delta, reconnect, theme, 24-row bound",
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
