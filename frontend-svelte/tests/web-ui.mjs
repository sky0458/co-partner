// Real Chromium rendering, keyboard interaction, cookies and cross-tab messaging.
// Only synthetic HTTP/WS responses. This is not a live Rust/backend acceptance.
import assert from "node:assert/strict";
import { chromium } from "@playwright/test";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import utils from "../node_modules/playwright-core/lib/utilsBundle.js";
const { wsServer: WSS } = utils;
const build = fileURLToPath(new URL("../build/", import.meta.url));
const requests = [],
  queries = [],
  failures = [],
  fixture = "synthetic-cookie-only",
  principal = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  actor = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
  histId = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
let active = false;
const session = {
  session_id: "synthetic-session",
  principal_id: principal,
  display_name: "Fixture Owner",
  login: "fixture",
  admin: true,
  expires_at: Math.floor(Date.now() / 1000) + 7 * 86400,
  csrf: "synthetic-write",
};
const historyProject = {
  id: histId,
  label: "Synthetic History",
  key: "fixture-history",
  owner: principal,
  count: 1,
  archivedCount: 0,
  bound: false,
  kind: "EXTERNAL_HISTORY",
};
let savedClient,
  historyBatch,
  committed = false;
const server = createServer(async (req, res) => {
  try {
    const u = new URL(req.url, "http://localhost"),
      url = u.pathname,
      json = (x, c = 200, headers = {}) => {
        res.writeHead(c, {
          "Content-Type": "application/json",
          "Cache-Control": "no-store",
          ...headers,
        });
        res.end(c === 204 ? undefined : JSON.stringify(x));
      };
    const data = [];
    for await (const chunk of req) data.push(chunk);
    const body = data.length ? JSON.parse(Buffer.concat(data)) : {};
    if (url.startsWith("/ui/")) {
      assert.equal(req.headers.authorization, undefined);
      requests.push({ url, method: req.method });
      const signed =
        active && req.headers.cookie?.includes("fixture_jwt=" + fixture);
      if (url === "/ui/setup")
        return json({
          initialized: true,
          available: false,
          csrf: "setup-fixture",
        });
      if (url === "/ui/web/status")
        return json(
          signed
            ? { authenticated: true, session }
            : { authenticated: false, csrf: "fixture-login" },
        );
      if (url === "/ui/web/login") {
        assert.equal(body.csrf, "fixture-login");
        assert.equal(req.headers["x-cp-csrf"], body.csrf);
        assert.equal(body.login, "fixture");
        active = true;
        return json({ session }, 200, {
          "Set-Cookie":
            "fixture_jwt=" +
            fixture +
            "; Path=/; HttpOnly; SameSite=Strict; Max-Age=604800",
        });
      }
      if (!signed) return json({}, 401);
      if (["POST", "DELETE"].includes(req.method))
        assert.equal(req.headers["x-cp-csrf"], session.csrf);
      if (url === "/ui/session")
        return json(
          {
            attempt: req.headers["x-co-partner-attempt"],
            proof: crypto.randomUUID(),
          },
          201,
        );
      if (url === "/ui/manage/identity") {
        savedClient = body.command;
        return json({ ok: true });
      }
      if (url === "/ui/manage/history-preview") {
        historyBatch = body;
        assert.equal(body.projects[0].owner_principal_id, principal);
        assert.equal(body.projects[0].link.mode, "metadata");
        return json({
          preview_id: "synthetic-preview",
          digest: "synthetic-digest",
          expires_at_ms: Date.now() + 60000,
          kind: "EXTERNAL_HISTORY",
          projects: body.projects.map((p) => ({
            ...p,
            new_tasks: p.tasks.length,
            unchanged_tasks: 0,
            tasks: p.tasks.map((t) => ({ key: t.key, disposition: "NEW" })),
          })),
        });
      }
      if (url === "/ui/manage/history-commit") {
        assert.equal(body.preview_id, "synthetic-preview");
        assert.deepEqual(body.batch, historyBatch);
        committed = true;
        return json({
          batch_id: historyBatch.batch_id,
          kind: "EXTERNAL_HISTORY",
          new_tasks: 1,
          imported_by: principal,
          imported_at_ms: Date.now(),
          projects: [
            {
              key: "fixture-history",
              history_id: histId,
              linked_project_id: null,
              task_ids: [],
            },
          ],
        });
      }
      if (url === "/ui/web/revoke") {
        assert.equal(body.session_id, session.session_id);
        active = false;
        return json({ self_revoked: true });
      }
      if (url === "/ui/web/logout") {
        active = false;
        return json({}, 204);
      }
      return json({}, 404);
    }
    const file = path.resolve(build, "." + url);
    if (file !== path.resolve(build) && !file.startsWith(build))
      throw Error("bad path");
    const name = url.startsWith("/_app/")
      ? file
      : path.join(build, "index.html");
    res.writeHead(200, {
      "Content-Type": name.endsWith(".js")
        ? "application/javascript"
        : name.endsWith(".css")
          ? "text/css"
          : "text/html",
    });
    res.end(await readFile(name));
  } catch (e) {
    failures.push(e.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});
const ws = new WSS({
  server,
  path: "/observe",
  handleProtocols: (p) =>
    p.has("co-partner.observe.v1") ? "co-partner.observe.v1" : false,
});
ws.on("connection", (socket) =>
  socket.on("message", (raw) => {
    const m = JSON.parse(raw);
    if (m.op === "ping") {
      socket.send(JSON.stringify({ type: "pong" }));
      return;
    }
    if (m.op !== "subscribe") return;
    const q = m.query;
    queries.push(q);
    let rows = [],
      total;
    if (q.topic === "manageMe")
      rows = [
        {
          id: principal,
          label: "Fixture Owner",
          admin: true,
          trustedRepositories: [],
        },
      ];
    if (q.topic === "manageUsers") {
      const human = q.status === "ENABLED_HUMAN";
      const option = human
        ? {
            id: principal,
            label: "Fixture Owner",
            kind: "HUMAN",
            enabled: true,
            login: "fixture",
          }
        : {
            id: actor,
            label: "Fixture Agent",
            kind: "EXECUTOR",
            enabled: true,
          };
      if (
        !q.keyword ||
        option.label.toLowerCase().includes(q.keyword.toLowerCase())
      )
        rows = [option];
    }
    if (
      q.topic === "manageUsers" &&
      q.status === "ENABLED_EXECUTOR" &&
      !q.keyword
    ) {
      total = 11;
      rows = Array.from({ length: q.page === 1 ? 1 : 10 }, (_, i) => ({
        id: "synthetic-dir-" + (q.page * 10 + i),
        label: "Synthetic directory " + (q.page * 10 + i),
        enabled: true,
        kind: "EXECUTOR",
      }));
    }
    if (q.topic === "historyProjects") rows = [historyProject];
    if (q.topic === "historyTasks")
      rows = [
        {
          id: "77777777-7777-4777-8777-777777777777",
          label: "Fixture History Task",
          status: "DEVICE_UNVERIFIED",
          key: "ext-one",
          revision: 1,
          archived: false,
        },
      ];
    if (q.topic === "historyDetail")
      rows = [
        {
          id: q.requirement,
          label: "Fixture History Task",
          status: "DEVICE_UNVERIFIED",
          payload: { notes: "Independent evidence only" },
        },
      ];
    if (q.topic === "webSessions")
      rows = [
        {
          id: session.session_id,
          label: "Fixture Owner",
          principal,
          created: Math.floor(Date.now() / 1000),
          expires: session.expires_at,
          revoked: false,
          current: true,
          enabled: true,
        },
      ];
    socket.send(
      JSON.stringify({
        type: "snapshot",
        id: m.id,
        request: m.request,
        seq: 1,
        version: 1,
        rows,
        meta: { total: total ?? rows.length },
      }),
    );
  }),
);
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
let browser;
try {
  browser = await chromium.launch({
    headless: true,
    executablePath: process.env.OBSERVER_CHROME || undefined,
  });
  const ctx = await browser.newContext({
    viewport: { width: 1280, height: 860 },
  });
  const p = await ctx.newPage(),
    base = "http://127.0.0.1:" + server.address().port;
  for (const pg of [p]) {
    pg.setDefaultTimeout(6000);
    pg.on("pageerror", (e) => failures.push(e.message));
  }
  await p.goto(base);
  await p.getByLabel("登录名", { exact: true }).fill("fixture");
  await p.getByLabel("密码", { exact: true }).fill("not-a-real-credential");
  await p.getByRole("button", { name: "登录", exact: true }).click();
  await p.getByRole("button", { name: "管理", exact: true }).waitFor();
  assert.equal(
    await p.evaluate(() => document.cookie.includes("fixture_jwt")),
    false,
  );
  await p.reload();
  await p.getByRole("button", { name: "管理", exact: true }).click();
  await p.getByRole("tab", { name: "项目", exact: true }).focus();
  await p.keyboard.press("ArrowRight");
  assert.equal(
    await p
      .getByRole("tab", { name: "成员与角色" })
      .getAttribute("aria-selected"),
    "true",
  );
  await p.getByRole("tab", { name: "OAuth 客户端" }).click();
  await p.getByLabel("独立客户端 ID").fill("synthetic-client");
  const picker = p.getByRole("combobox", { name: "代理主体" });
  await picker.click();
  await p.getByRole("option", { name: /Synthetic directory 0/ }).waitFor();
  await picker.press("PageDown");
  await p.getByRole("option", { name: /Synthetic directory 10/ }).waitFor();
  await picker.fill("Fixture Agent");
  await p.getByRole("option", { name: /Fixture Agent/ }).waitFor();
  await picker.press("ArrowDown");
  await picker.press("Enter");
  const grantor = p.getByRole("combobox", { name: /授权真人/ });
  await grantor.fill("Fixture Owner");
  await p.getByRole("option", { name: /Fixture Owner/ }).click();
  await p
    .getByLabel("实际客户端登记的精确回调 URI")
    .fill("https://example.invalid/oauth/callback");
  await p.getByRole("button", { name: "登记客户端", exact: true }).click();
  await p.getByText(/操作已提交/).waitFor();
  assert.equal(savedClient.actor_id, actor);
  assert.equal(savedClient.grantor_id, principal);
  assert(
    queries.some(
      (q) => q.status === "ENABLED_EXECUTOR" && q.keyword === "Fixture Agent",
    ),
  );
  await p.getByRole("tab", { name: "历史补录" }).click();
  const batch = {
    batch_id: "11111111-1111-4111-8111-111111111111",
    projects: [
      {
        key: "fixture-history",
        name: "Synthetic History",
        repository_url: null,
        owner_principal_id: null,
        link: { mode: "metadata" },
        tasks: [
          {
            key: "fixture-task",
            title: "Synthetic task",
            external_status: "DEVICE_UNVERIFIED",
            completed_at: null,
            evidence_at: "2025-11-01T12:00:00Z",
            source: "Synthetic note",
            source_url: null,
            ci_url: null,
            commit_sha: null,
            notes: "Not verified on a device",
          },
        ],
      },
    ],
  };
  await p.getByLabel("历史批次 JSON").setInputFiles({
    name: "synthetic.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(batch)),
  });
  const preview = p.getByRole("button", { name: "生成服务端预览" });
  await preview.waitFor();
  assert.equal(await preview.isEnabled(), false);
  await p
    .getByRole("combobox", { name: /历史事实的实际所有者/ })
    .fill("Fixture Owner");
  await p.getByRole("option", { name: /Fixture Owner/ }).click();
  await preview.click();
  await p.getByText("synthetic-digest").waitFor();
  assert.equal(committed, false);
  p.once("dialog", (d) => d.accept());
  await p.getByRole("button", { name: "确认并提交历史补录" }).click();
  await p.getByRole("heading", { name: "提交完成" }).waitFor();
  assert.equal(committed, true);
  await p
    .getByRole("button", { name: /Synthetic History/ })
    .first()
    .click();
  await p.getByRole("button", { name: "Fixture History Task" }).click();
  await p.getByText("Independent evidence only").waitFor();
  const second = await ctx.newPage();
  await second.goto(base);
  await second.getByRole("button", { name: "管理", exact: true }).waitFor();
  await p.bringToFront();
  await p.getByRole("button", { name: "管理", exact: true }).click();
  await p.getByRole("tab", { name: "Web 会话" }).click();
  p.once("dialog", (d) => d.accept());
  await p.getByRole("button", { name: "撤销此会话" }).click();
  await p.getByRole("button", { name: "登录", exact: true }).waitFor();
  await second.getByRole("button", { name: "登录", exact: true }).waitFor();
  assert.equal(active, false);
  assert(!requests.some((r) => r.url.includes("/oauth")));
  assert.deepEqual(failures, []);
  console.log(
    "PASS synthetic Chromium: native login + HttpOnly, refresh, management keyboard tabs, OAuth identity and human search/selection/pagination, explicit history preview and commit, ordinary historical project and evidence, current JWT revocation and cross-tab logout.",
  );
} finally {
  await browser?.close();
  for (const c of ws.clients) c.terminate();
  ws.close();
  server.closeAllConnections();
  await new Promise((ok) => server.close(ok));
}
