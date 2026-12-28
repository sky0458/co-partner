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
const migratedProject = "11111111-1111-4111-8111-111111111111";
const migratedRequirement = "22222222-2222-4222-8222-222222222222";
const migratedRun = "33333333-3333-4333-8333-333333333333";
let migrationBody;
const closedDraft = "88888888-8888-4888-8888-888888888881";
const closedReady = "88888888-8888-4888-8888-888888888882";
const closureReader = "88888888-8888-4888-8888-888888888883";
const closureDone = "88888888-8888-4888-8888-888888888884";
const closureFixtures = [closedDraft, closedReady, closureReader, closureDone];
const closureResults = new Map();
const closureRequests = [];

const modernRequirement = "44444444-4444-4444-8444-444444444444";
const humanLegacyRequirement = "55555555-5555-4555-8555-555555555555";
const humanReviewSha = "c".repeat(40);
const humanReviewItem = "77777777-7777-4777-8777-777777777771";
const humanReviewExecution = "77777777-7777-4777-8777-777777777772";
const reviewSubmissions = [];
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
        if (body.command?.action === "inviteClient") {
          return json({
            id: "11111111-1111-4111-8111-111111111119",
            invitation_url:
              "http://127.0.0.1/connect#invite=cpi_" + "a".repeat(43),
            expires_sec: Math.floor(Date.now() / 1000) + 900,
          });
        }
        return json({ ok: true });
      }
      if (
        url === "/ui/manage/business" &&
        body.action === "requirementCloseExternal"
      ) {
        closureRequests.push(body.input);
        closureResults.set(body.input.requirement_id, body.input);
        return json({ ok: true });
      }
      if (url === "/ui/manage/business" && body.action === "projectPolicy") {
        migrationBody = body.input;
        return json({ ok: true });
      }
      if (url === "/ui/review/claim") {
        assert.equal(body.project_id, migratedProject);
        assert.equal(body.work_item_id, humanReviewItem);
        assert.equal(typeof body.idempotency_key, "string");
        return json({
          execution: {
            id: humanReviewExecution,
            candidate_sha: humanReviewSha,
            fence: "5",
            heartbeat_seq: "0",
            lease_expires_at: new Date(Date.now() + 600000).toISOString(),
          },
          criteria: [{ id: "criterion-1", text: "真实人工逐项核验" }],
          evidence: [],
          findings: [],
          next_cursor: null,
        });
      }
      if (url === "/ui/review/submit") {
        reviewSubmissions.push(body);
        assert.equal(body.project_id, migratedProject);
        assert.equal(body.execution_id, humanReviewExecution);
        assert.equal(body.fence, "5");
        assert.equal(body.target_sha, humanReviewSha);
        return json({ review: { id: "fixture-real-review" } });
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
          kind: "HISTORICAL_IMPORTED",
          new_tasks: 1,
          imported_by: principal,
          imported_at_ms: Date.now(),
          projects: [
            {
              key: "fixture-history",
              history_id: histId,
              linked_project_id: null,
              task_ids: ["77777777-7777-4777-8777-777777777777"],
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
      meta = {};
    if (q.topic === "projects") {
      rows = [];
      meta = { total: 0, trustedRepositories: [] };
    }
    if (q.topic === "inbox") {
      rows = [];
      meta = { total: 0, counts: {} };
    }
    if (q.topic === "executors") {
      rows = [
        {
          id: actor,
          label: "Fixture Agent",
          enabled: 1,
          engine: "claude-code",
          model: "sonnet",
          capabilities: ["develop"],
          inflight: 0,
          projects: [],
        },
      ];
      meta = { total: 1 };
    }
    if (q.topic === "tasks") {
      rows = [];
      meta = { total: 0, attention: 0, counts: {}, stageCounts: {} };
    }
    if (q.topic === "detail" && closureFixtures.includes(q.requirement)) {
      const id = q.requirement;
      const result = closureResults.get(id);
      const status =
        result?.disposition ??
        (id === closedReady ? "READY" : id === closureDone ? "DONE" : "DRAFT");
      rows = [
        {
          id: "closure-req",
          kind: "requirement",
          data: {
            id,
            title: "Fixture closure",
            version: 2,
            revision: result ? "10" : "9",
            projectId: migratedProject,
            projectName: "Fixture project",
            projectSlug: "fixture",
            priority: 50,
          },
        },
        {
          id: "old-closure",
          kind: "externalClosure",
          data: {
            id: "old-closure",
            version: 1,
            disposition: "SUPERSEDED",
            reason: "旧版本真实替代",
            evidenceRefs: [
              {
                label: "旧证据",
                uri: "https://example.invalid/pr/1",
                sha256: null,
              },
            ],
            recordedAt: Date.parse("2026-12-01T10:00:00Z"),
            recordedByLabel: "Fixture Owner",
            occurredAt: null,
            cancelledRunId: null,
          },
        },
      ];
      if (id === closedReady)
        rows.push({
          id: "closure-run",
          kind: "run",
          data: {
            id: migratedRun,
            state: result ? "CANCELLED" : "ACTIVE",
            revision: result ? "8" : "7",
            version: 2,
            runNo: 2,
            baseSha: "a".repeat(40),
            workflow: { independent_test: false },
          },
        });
      if (result)
        rows.push({
          id: "new-closure",
          kind: "externalClosure",
          data: {
            id: "new-closure",
            version: 2,
            disposition: result.disposition,
            reason: result.reason,
            evidenceRefs: result.evidence_refs,
            recordedAt: Date.parse("2026-12-28T10:00:00Z"),
            recordedByLabel: "Fixture Owner",
            occurredAt: result.occurred_at
              ? Date.parse(result.occurred_at)
              : null,
            cancelledRunId: id === closedReady ? migratedRun : null,
          },
        });
      meta = {
        currentHeadStatus: status,
        externalClosureEligible:
          !result && [closedDraft, closedReady].includes(id),
        currentRunRevision: id === closedReady ? (result ? "8" : "7") : null,
        actorRoles: id === closureReader ? ["READER"] : ["OWNER"],
        total: rows.length,
      };
    }
    if (q.topic === "detail" && q.requirement === migratedRequirement) {
      rows = [
        {
          id: "legacy-req",
          kind: "requirement",
          data: {
            id: migratedRequirement,
            title: "Fixture legacy run",
            version: 1,
            revision: "1",
            projectId: migratedProject,
            projectName: "Fixture project",
            projectSlug: "fixture",
            priority: 50,
          },
        },
        {
          id: "legacy-run",
          kind: "run",
          data: {
            id: migratedRun,
            revision: "8",
            state: "ACTIVE",
            baseSha: "a".repeat(40),
            version: 1,
            runNo: 1,
            workflow: null,
            reviewPolicy: { independent: true, min_distinct_approvals: 2 },
          },
        },
        {
          id: "legacy-item",
          kind: "item",
          data: {
            id: "legacy-item",
            runId: migratedRun,
            title: "Fixture development",
            phase: "VALIDATE",
            state: "QUEUED",
            revision: "4",
            candidateSha: "b".repeat(40),
          },
        },
      ];
      meta = { actorRoles: ["OWNER"], total: rows.length };
    }
    if (
      q.topic === "detail" &&
      [modernRequirement, humanLegacyRequirement].includes(q.requirement)
    ) {
      rows = [
        {
          id: "review-req",
          kind: "requirement",
          data: {
            id: q.requirement,
            title: "Fixture human review",
            version: 1,
            revision: "1",
            projectId: migratedProject,
            projectName: "Fixture project",
            projectSlug: "fixture",
            priority: 50,
          },
        },
        {
          id: "review-run",
          kind: "run",
          data: {
            id: migratedRun,
            revision: "8",
            state: "ACTIVE",
            baseSha: "a".repeat(40),
            version: 1,
            runNo: 1,
            workflow:
              q.requirement === modernRequirement
                ? { independent_test: false }
                : null,
            reviewPolicy: { independent: true, min_distinct_approvals: 1 },
          },
        },
        {
          id: humanReviewItem,
          kind: "item",
          data: {
            id: humanReviewItem,
            runId: migratedRun,
            title: "Fixture review",
            phase: "REVIEW",
            state: "QUEUED",
            revision: "4",
            candidateSha: humanReviewSha,
          },
        },
      ];
      meta = { actorRoles: ["OWNER", "REVIEWER"], total: rows.length };
    }
    if (q.topic === "manageProject" && q.project === migratedProject) {
      rows = [
        {
          id: migratedProject,
          revision: "9",
          policyVersion: 2,
          policy: {
            review: {
              independent: false,
              min_distinct_approvals: 1,
              blocking_severities: ["HIGH"],
            },
            workflow: { independent_test: false },
            delivery: { require_owner_authorization: true },
            validation: {
              required: [
                {
                  check_key: "test",
                  kind: "TEST",
                  allowed_sources: ["local-runner"],
                },
              ],
            },
          },
        },
      ];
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
          archived: 0,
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
          revoked: null,
          current: 1,
          enabled: 1,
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
        meta: { total: rows.length, ...meta },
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
  p.setDefaultTimeout(6000);
  p.on("pageerror", (e) => failures.push(e.message));
  await p.goto(base);
  await p.getByLabel("登录名", { exact: true }).fill("fixture");
  await p.getByLabel("密码", { exact: true }).fill("not-a-real-credential");
  await p.getByRole("button", { name: "登录", exact: true }).click();
  await p.getByRole("button", { name: "连接与权限", exact: true }).waitFor();
  assert.equal(
    await p.evaluate(() => document.cookie.includes("fixture_jwt")),
    false,
  );
  await p.reload();
  await p.getByRole("button", { name: "连接与权限", exact: true }).click();
  await p.getByRole("button", { name: "接入新客户端", exact: true }).click();
  const dialog = p.getByRole("dialog", { name: "接入新 MCP 客户端" });
  await dialog.getByLabel("执行代理").selectOption(actor);
  await dialog.getByRole("button", { name: "下一步", exact: true }).click();
  await dialog.getByText("仅只读观察（Read-Only）").click();
  await dialog
    .getByRole("button", { name: "生成一次性邀请链接", exact: true })
    .click();
  await dialog.getByTestId("client-invitation-url").waitFor();
  await dialog.getByRole("button", { name: "完成", exact: true }).click();
  assert.equal(savedClient.actor_id, actor);
  assert.equal(savedClient.read_only, true);
  assert.equal(savedClient.action, "inviteClient");

  await p.getByRole("button", { name: "项目", exact: true }).click();
  await p.getByRole("button", { name: "补录历史", exact: true }).click();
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
  const importModal = p.getByRole("dialog", { name: "补录历史项目与任务" });
  await importModal.getByLabel("选择已审阅的历史批次 JSON 文件").setInputFiles({
    name: "synthetic.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(batch)),
  });
  await importModal
    .getByRole("button", { name: "执行服务端预检", exact: true })
    .click();
  await importModal.getByText(/synthetic-di/).waitFor();
  assert.equal(committed, false);
  await importModal
    .getByRole("button", { name: "确认写入历史事实", exact: true })
    .click();
  await p
    .getByRole("dialog", { name: "确认提交历史补录" })
    .getByRole("button", { name: "确认提交", exact: true })
    .click();
  await importModal.getByText("历史批次已入库").waitFor();
  assert.equal(committed, true);
  await importModal.getByRole("button", { name: "完成", exact: true }).click();

  await p.getByText("Fixture History Task", { exact: true }).click();
  await p.getByText("Independent evidence only").waitFor();
  await p.keyboard.press("Escape");

  await p.goto(
    base + "/requirements/" + migratedProject + "/" + migratedRequirement,
  );
  await p
    .getByRole("button", { name: "检查迁移至新流程", exact: true })
    .click();
  const migrate = p.getByRole("dialog", { name: "迁移当前旧运行" });
  await migrate.getByLabel("要求独立 Review（不同于开发者）").waitFor();
  assert.equal(
    await migrate.getByLabel("要求独立 Review（不同于开发者）").isChecked(),
    true,
  );
  assert.equal(
    await migrate.getByLabel("最少不同 Review 批准者").inputValue(),
    "2",
  );
  const confirmMigration = migrate.getByRole("button", {
    name: "确认迁移",
    exact: true,
  });
  assert.equal(await confirmMigration.isEnabled(), false);
  await migrate
    .getByLabel("迁移原因（必填；若降低独立门禁，请写明理由）")
    .fill("明确保留旧门禁");
  await migrate
    .getByText("我确认更新项目执行策略并迁移此运行，保留真实证据与独立性选择。")
    .click();
  await confirmMigration.click();
  await migrate.waitFor({ state: "hidden" });
  assert.deepEqual(migrationBody.migrate_run, {
    run_id: migratedRun,
    expected_run_revision: "8",
  });
  assert.equal(migrationBody.expected_revision, "9");
  assert.equal(migrationBody.policy.review.independent, true);
  assert.equal(migrationBody.policy.review.min_distinct_approvals, 2);
  assert.equal(migrationBody.policy.workflow.independent_test, false);
  assert.equal(migrationBody.policy.delivery.require_owner_authorization, true);
  assert.equal(migrationBody.policy.validation.required[0].check_key, "test");

  await p.getByRole("button", { name: "关闭需求详情", exact: true }).click();
  await p
    .getByRole("button", { name: "关闭需求详情", exact: true })
    .waitFor({ state: "hidden" });

  // Actual user UI: real human lease, explicit per-criterion verdict and reason.
  // Legacy cannot submit without verified evidence, but new Review is before Test.
  for (const requirement of [humanLegacyRequirement, modernRequirement]) {
    await p.goto(base + "/requirements/" + migratedProject + "/" + requirement);
    await p.getByRole("button", { name: "人工审查", exact: true }).click();
    const panel = p.getByRole("region", { name: "人工审核" });
    await panel
      .getByRole("button", { name: "领取此候选并查看证据", exact: true })
      .click();
    const criterion = panel.getByRole("group", {
      name: "验收标准 criterion-1",
    });
    await criterion.getByRole("button", { name: "通过", exact: true }).click();
    await panel
      .getByRole("button", { name: "批准通过 APPROVE", exact: true })
      .click();
    await panel
      .getByLabel("审查理由与结论说明")
      .fill("真实逐项代码审查，尚未最终测试");
    await panel
      .getByRole("button", { name: "提交审核结论", exact: true })
      .click();
    if (requirement === humanLegacyRequirement) {
      await panel
        .getByText(
          "批准时，每条验收标准都必须为通过并至少勾选 1 条已核验证据。",
          { exact: true },
        )
        .waitFor();
      assert.equal(reviewSubmissions.length, 0);
    } else {
      await panel.getByText(/已记录审核决定：fixture-real-review/).waitFor();
      assert.equal(reviewSubmissions.length, 1);
      assert.equal(reviewSubmissions[0].verdict, "APPROVE");
      assert.deepEqual(reviewSubmissions[0].criterion_results, [
        { criterion_id: "criterion-1", conclusion: "PASS", evidence_ids: [] },
      ]);
      assert.deepEqual(reviewSubmissions[0].evidence_ids, []);
    }
    await p.getByRole("button", { name: "关闭需求详情", exact: true }).click();
    await p
      .getByRole("button", { name: "关闭需求详情", exact: true })
      .waitFor({ state: "hidden" });
  }

  for (const requirement of [
    closedDraft,
    closedReady,
    closureReader,
    closureDone,
  ]) {
    await p.goto(base + "/requirements/" + migratedProject + "/" + requirement);
    await p.getByText("旧版本真实替代", { exact: true }).waitFor();
    const entry = p.getByRole("button", { name: "外部结案", exact: true });
    if ([closureReader, closureDone].includes(requirement)) {
      assert.equal(await entry.count(), 0);
    } else {
      await entry.click();
      const dialog = p.getByRole("dialog", { name: "外部结案" });
      const confirm = dialog.getByRole("button", {
        name: "确认外部结案",
        exact: true,
      });
      assert.equal(await confirm.isEnabled(), false);
      const disposition =
        requirement === closedDraft ? "EXTERNAL_COMPLETED" : "SUPERSEDED";
      await dialog.getByLabel("结案类型（必选）").selectOption(disposition);
      await dialog.getByLabel("真实结案原因").fill("实际外部事实，未平台验收");
      await dialog.getByLabel("证据 1 名称").fill("外部审核记录");
      await dialog
        .getByLabel("证据 1 HTTPS 地址")
        .fill("http://example.invalid/pr/2");
      await dialog
        .getByText("我确认上述外部事实真实，且不将其冒充平台验收或交付结果。")
        .click();
      assert.equal(await confirm.isEnabled(), false);
      await dialog
        .getByLabel("证据 1 HTTPS 地址")
        .fill("https://example.invalid/pr/2?secret=not-a-real-secret");
      assert.equal(await confirm.isEnabled(), false);
      await dialog
        .getByLabel("证据 1 HTTPS 地址")
        .fill("https://example.invalid/pr/2#fragment");
      assert.equal(await confirm.isEnabled(), false);
      await dialog
        .getByLabel("证据 1 HTTPS 地址")
        .fill("https://example.invalid/pr/2");
      await confirm.click();
      await dialog.waitFor({ state: "hidden" });
      await p.getByText("实际外部事实，未平台验收", { exact: true }).waitFor();
      assert.equal(await entry.count(), 0);
      const input = closureRequests.at(-1);
      assert.equal(input.project_id, migratedProject);
      assert.equal(input.requirement_id, requirement);
      assert.equal(input.expected_revision, "9");
      assert.equal(input.expected_version, "2");
      assert.equal(
        input.expected_run_revision,
        requirement === closedReady ? "7" : undefined,
      );
      assert.equal(input.disposition, disposition);
      assert.deepEqual(input.evidence_refs, [
        {
          label: "外部审核记录",
          uri: "https://example.invalid/pr/2",
          sha256: null,
        },
      ]);
      assert.equal(input.occurred_at, undefined);
      assert.equal(typeof input.idempotency_key, "string");
    }
    await p.getByRole("button", { name: "关闭需求详情", exact: true }).click();
    await p
      .getByRole("button", { name: "关闭需求详情", exact: true })
      .waitFor({ state: "hidden" });
  }
  assert.equal(closureRequests.length, 2);

  const second = await ctx.newPage();
  await second.goto(base);
  await second
    .getByRole("button", { name: "连接与权限", exact: true })
    .waitFor();
  await p.bringToFront();
  await p.getByRole("button", { name: "设置", exact: true }).click();
  await p.getByRole("button", { name: "登录会话", exact: true }).click();
  await p.getByRole("button", { name: "退出当前", exact: true }).click();
  await p
    .getByRole("dialog", { name: "注销当前登录会话" })
    .getByRole("button", { name: "确认退出", exact: true })
    .click();
  await p.getByRole("button", { name: "登录", exact: true }).waitFor();
  await second.getByRole("button", { name: "登录", exact: true }).waitFor();
  assert.equal(active, false);
  assert(!requests.some((r) => r.url.includes("/oauth")));
  assert.deepEqual(failures, []);
  console.log(
    "PASS synthetic Chromium: native login + HttpOnly, refresh, 3-step client onboarding wizard, explicit history preview/commit/browse, explicit owner workflow migration preserving frozen review gates, legacy vs AI-native human review evidence gate, explicit owner external closure (DRAFT/READY, double CAS, historical facts and non-owner/DONE denial), current JWT revocation and cross-tab logout.",
  );
} finally {
  await browser?.close();
  for (const c of ws.clients) c.terminate();
  ws.close();
  server.closeAllConnections();
  await new Promise((ok) => server.close(ok));
}
