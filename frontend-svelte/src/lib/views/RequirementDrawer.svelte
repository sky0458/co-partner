<script lang="ts">
  import { initial, type LiveDesk, type Row, type View } from "$lib/live";
  import {
    EVIDENCE_KIND_LABEL,
    EVIDENCE_VERIF_LABEL,
    EXEC_STATE_LABEL,
    workflowPhaseOrder,
    isAiNativeWorkflow,
    PHASE_LABEL,
    REQ_STATUS_LABEL,
    SEVERITY_LABEL,
    WORK_STATE_LABEL,
    exactTime,
    freshKey,
    priorityInfo,
    relativeTime,
    reqBadgeTone,
    shortSha,
    workBadgeTone,
  } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Modal from "$lib/ui/Modal.svelte";
  import MarkdownView from "$lib/ui/MarkdownView.svelte";
  import HumanReviewPanel from "./HumanReviewPanel.svelte";
  import DeliveryPanel from "./DeliveryPanel.svelte";
  import ExternalClosureModal from "./ExternalClosureModal.svelte";
  import type { RequirementModalKind } from "./RequirementModals.svelte";

  let {
    desk,
    projectId,
    requirementId,
    initialTab = "overview",
    initialIntent = null,
    currentPrincipalId,
    onClose,
    onOpenModal,
  }: {
    desk: LiveDesk;
    projectId: string;
    requirementId: string;
    initialTab?: "overview" | "spec" | "timeline" | "evidence" | "audit";
    initialIntent?: "reconcile" | "decision" | "review" | null;
    currentPrincipalId: string;
    onClose: () => void;
    onOpenModal: (m: RequirementModalKind) => void;
  } = $props();

  let tab = $state<"overview" | "spec" | "timeline" | "evidence" | "audit">(
    "overview",
  );
  let full = $state(false);
  let detailPage = $state(0);
  let bodyPage = $state(0);
  let rawBody = $state(false);
  let lastBodyVersion = "";
  let detail = $state<View>(initial());
  let body = $state<View>(initial());
  let cachedReq = $state<Row | null>(null);
  let busyOp = $state("");
  let intentHandled = $state(false);
  let migrationOpen = $state(false);
  let closureTarget = $state<{
    project_id: string;
    requirement_id: string;
    expected_revision: string;
    expected_version: string;
    expected_run_revision?: string;
    title: string;
  } | null>(null);
  let closureSubmitted = $state<string | null>(null);
  let migrationProject = $state<View>(initial());
  let migration = $state<{
    projectId: string;
    runId: string;
    runRevision: string;
    projectRevision: string;
    frozenIndependent: boolean;
    frozenApprovals: number;
    policy: any;
  } | null>(null);
  let migrationReason = $state("");
  let migrationBusy = $state(false);
  let migrationConfirmed = $state(false);

  $effect(() => {
    const pid = projectId;
    if (!pid || !migrationOpen) return;
    migrationProject = initial();
    return desk.observe(
      { topic: "manageProject", project: pid, limit: 1 },
      (v) => {
        migrationProject = v;
      },
    );
  });

  $effect(() => {
    const _key = `${projectId}:${requirementId}`;
    void _key;
    tab = initialTab;
    detailPage = 0;
    bodyPage = 0;
    rawBody = false;
    lastBodyVersion = "";
    detail = initial();
    body = initial();
    cachedReq = null;
    intentHandled = false;
    migrationOpen = false;
    closureTarget = null;
    closureSubmitted = null;
    migration = null;
    migrationReason = "";
    migrationConfirmed = false;
  });

  $effect(() => {
    const pid = projectId;
    const rid = requirementId;
    const page = detailPage;
    if (!pid || !rid) return;
    return desk.observe(
      { topic: "detail", project: pid, requirement: rid, page, limit: 60 },
      (v) => {
        detail = v;
        if (
          v.state === "forbidden" ||
          v.state === "signedOut" ||
          v.state === "error"
        ) {
          cachedReq = null;
        } else if (v.state === "live") {
          const found = v.rows.find((r) => r.kind === "requirement")?.data;
          if (found) cachedReq = found;
        }
      },
    );
  });

  const bodyVersion = $derived(
    detail.state === "live" ? detail.meta.bodyVersion : undefined,
  );

  $effect(() => {
    const ver = bodyVersion ?? "";
    if (ver && lastBodyVersion && ver !== lastBodyVersion) {
      bodyPage = 0;
    }
    if (ver) lastBodyVersion = ver;
  });

  $effect(() => {
    const pid = projectId;
    const rid = requirementId;
    const ver = bodyVersion;
    const page = bodyPage;
    if (!pid || !rid || !ver) {
      body = initial();
      return;
    }
    return desk.observe(
      {
        topic: "body",
        project: pid,
        requirement: rid,
        version: ver,
        page,
        limit: 1,
      },
      (v) => {
        body = v;
      },
    );
  });

  const byKind = $derived.by(() => {
    const map: Record<string, Row[]> = {};
    for (const r of detail.rows) {
      const k = String(r.kind ?? "other");
      (map[k] ??= []).push(r);
    }
    return map;
  });

  const req = $derived(
    byKind.requirement?.[0]?.data ?? (detailPage > 0 ? cachedReq : null),
  );
  const runs = $derived(byKind.run ?? []);
  const latestRun = $derived(runs[0] ?? null);
  const closures = $derived(byKind.externalClosure ?? []);
  const currentClosure = $derived(
    closures.find((c) => String(c.data?.version) === String(req?.version)) ??
      null,
  );
  const headStatus = $derived(detail.meta.currentHeadStatus ?? "");
  const isClosed = $derived(
    (closureSubmitted !== null && closureSubmitted === String(req?.version)) ||
      !!currentClosure ||
      ["EXTERNAL_COMPLETED", "SUPERSEDED"].includes(headStatus),
  );
  const closureEligible = $derived(
    detail.state === "live" &&
      detailPage === 0 &&
      (detail.meta.actorRoles ?? []).includes("OWNER") &&
      !req?.archived &&
      !isClosed &&
      detail.meta.externalClosureEligible === true &&
      ["READY", "DRAFT"].includes(headStatus) &&
      !!req?.revision &&
      !!req?.version &&
      (headStatus !== "READY" || !!detail.meta.currentRunRevision),
  );
  const closureCurrent = $derived(
    !!closureTarget &&
      closureEligible &&
      closureTarget.project_id === projectId &&
      closureTarget.requirement_id === requirementId &&
      closureTarget.expected_revision === String(req?.revision) &&
      closureTarget.expected_version === String(req?.version) &&
      (closureTarget.expected_run_revision ?? null) ===
        (headStatus === "READY"
          ? String(detail.meta.currentRunRevision)
          : null),
  );
  function openClosure() {
    if (!closureEligible) return;
    closureTarget = {
      project_id: projectId,
      requirement_id: requirementId,
      expected_revision: String(req.revision),
      expected_version: String(req.version),
      ...(headStatus === "READY"
        ? { expected_run_revision: String(detail.meta.currentRunRevision) }
        : {}),
      title: req.title,
    };
  }
  function closureSuccess() {
    closureSubmitted = closureTarget?.expected_version ?? null;
    closureTarget = null;
    detailPage = 0;
    desk.refreshObservation({
      topic: "detail",
      project: projectId,
      requirement: requirementId,
      page: 0,
      limit: 60,
    });
  }

  const items = $derived(
    latestRun
      ? (byKind.item ?? []).filter((i) => i.data?.runId === latestRun.data?.id)
      : (byKind.item ?? []),
  );
  const executions = $derived(byKind.execution ?? []);
  const criteria = $derived(byKind.criterion ?? []);
  const evidences = $derived(byKind.evidence ?? []);
  const findings = $derived(byKind.finding ?? []);
  const reviews = $derived(byKind.review ?? []);
  const deliveries = $derived(byKind.delivery ?? []);
  const decisions = $derived(byKind.decision ?? []);
  const openDecisions = $derived(
    decisions.filter((d) => d.data?.state === "OPEN"),
  );
  const pendingReconciles = $derived(
    executions.filter((e) => e.data?.reconciliationState === "PENDING"),
  );
  const audits = $derived(byKind.audit ?? []);
  const versions = $derived(byKind.version ?? []);
  const candidates = $derived(byKind.candidate ?? []);

  const actorRoles = $derived(detail.meta.actorRoles ?? []);
  const hasRole = (r: string) => actorRoles.includes(r);
  const canEdit = $derived(hasRole("OWNER") || hasRole("EDITOR"));
  const canDispatch = $derived(hasRole("OWNER") || hasRole("DISPATCHER"));
  const isOwner = $derived(hasRole("OWNER"));
  const isVerifier = $derived(hasRole("VERIFIER"));
  const isReviewer = $derived(hasRole("REVIEWER"));

  const mayMigrate = $derived(
    isOwner &&
      detail.state === "live" &&
      latestRun?.data?.state === "ACTIVE" &&
      !latestRun.data.workflow,
  );
  $effect(() => {
    if (
      !migrationOpen ||
      migration ||
      !mayMigrate ||
      migrationProject.state !== "live"
    )
      return;
    const current = migrationProject.rows[0];
    const frozen = latestRun?.data?.reviewPolicy;
    if (
      !current?.policy?.review ||
      !current.revision ||
      !latestRun?.data?.id ||
      !latestRun.data.revision ||
      typeof frozen?.independent !== "boolean" ||
      !Number.isInteger(frozen?.min_distinct_approvals) ||
      frozen.min_distinct_approvals < 1
    )
      return;
    const policy = JSON.parse(JSON.stringify(current.policy));
    policy.workflow ??= { independent_test: false };
    policy.review.independent = Boolean(
      policy.review.independent || frozen.independent,
    );
    policy.review.min_distinct_approvals = Math.max(
      Number(policy.review.min_distinct_approvals),
      frozen.min_distinct_approvals,
    );
    migration = {
      projectId,
      runId: latestRun.data.id,
      runRevision: String(latestRun.data.revision),
      projectRevision: String(current.revision),
      frozenIndependent: frozen.independent,
      frozenApprovals: frozen.min_distinct_approvals,
      policy,
    };
  });
  const migrationCurrent = $derived(
    Boolean(
      migration &&
      mayMigrate &&
      migrationProject.state === "live" &&
      migration.projectId === projectId &&
      migration.runId === latestRun?.data?.id &&
      migration.runRevision === String(latestRun?.data?.revision) &&
      migration.projectRevision === String(migrationProject.rows[0]?.revision),
    ),
  );
  function openMigration() {
    migration = null;
    migrationReason = "";
    migrationConfirmed = false;
    migrationOpen = true;
  }
  async function submitMigration(e: Event) {
    e.preventDefault();
    if (
      !migration ||
      !migrationCurrent ||
      !migrationConfirmed ||
      !migrationReason.trim() ||
      migrationBusy
    )
      return;
    const snapshot = JSON.parse(JSON.stringify(migration));
    migrationBusy = true;
    try {
      await desk.manage("business", {
        action: "projectPolicy",
        input: {
          project_id: snapshot.projectId,
          idempotency_key: freshKey("workflow-migrate"),
          expected_revision: snapshot.projectRevision,
          policy: snapshot.policy,
          reason: migrationReason.trim(),
          migrate_run: {
            run_id: snapshot.runId,
            expected_run_revision: snapshot.runRevision,
          },
        },
      });
      migrationOpen = false;
      feedback.toast("旧运行迁移已提交；等待服务端实时状态刷新。");
    } catch (err) {
      feedback.toast(
        err instanceof Error ? err.message : "迁移未完成，请重新检查当前运行",
        { tone: "error" },
      );
    } finally {
      migrationBusy = false;
    }
  }

  const reviewableItem = $derived(
    items.find(
      (i) =>
        i.data?.phase === "REVIEW" &&
        i.data?.state !== "DONE" &&
        i.data?.state !== "CANCELLED" &&
        i.data?.candidateSha,
    ) ?? null,
  );

  const deliverItem = $derived(
    items.find((i) => i.data?.phase === "DELIVER") ?? items[0] ?? null,
  );

  const verifiedEvidence = $derived(
    evidences.filter((e) => e.data?.verification === "VERIFIED"),
  );

  const pri = $derived(priorityInfo(req?.priority));

  const phaseOrder = $derived(workflowPhaseOrder(latestRun?.data?.workflow));
  const currentPhaseIdx = $derived.by(() => {
    if (!latestRun) return -1;
    if (latestRun.data?.state === "DONE") return 4;
    const active = items.find(
      (i) => !["DONE", "CANCELLED"].includes(i.data?.state),
    );
    if (!active) return 3;
    return phaseOrder.indexOf(active.data?.phase);
  });

  const timelineRows = $derived.by(() => {
    const list: Array<{
      id: string;
      at: number;
      tone: string;
      title: string;
      desc: string;
    }> = [];
    for (const v of versions) {
      list.push({
        id: v.id,
        at: Number(v.at ?? 0),
        tone: "brand",
        title: `需求版本 v${v.data.version}`,
        desc: v.data.title ?? "",
      });
    }
    for (const r of runs) {
      list.push({
        id: r.id,
        at: Number(r.at ?? 0),
        tone:
          r.data.state === "DONE"
            ? "ok"
            : r.data.state === "PAUSED"
              ? "warn"
              : "brand",
        title: `运行轮次 #${r.data.runNo} · ${REQ_STATUS_LABEL[r.data.state] ?? r.data.state}`,
        desc: `基于 ${shortSha(r.data.baseSha)}（版本 v${r.data.version}）`,
      });
    }
    for (const e of executions) {
      const d = e.data;
      list.push({
        id: e.id,
        at: Number(e.at ?? 0),
        tone:
          d.state === "SUCCEEDED"
            ? "ok"
            : d.state === "FAILED" ||
                d.state === "BLOCKED" ||
                d.state === "LEASE_EXPIRED"
              ? "bad"
              : d.reconciliationState === "PENDING"
                ? "warn"
                : "",
        title: `${PHASE_LABEL[d.phase] ?? d.phase} 执行 #${d.attempt} · ${EXEC_STATE_LABEL[d.state] ?? d.state}`,
        desc: `${d.agent}${d.engine ? ` (${d.engine})` : ""}${d.summary ? ` — ${d.summary}` : ""}`,
      });
    }
    for (const c of candidates) {
      list.push({
        id: c.id,
        at: Number(c.at ?? 0),
        tone: "brand",
        title: `提交候选 #${c.data.epoch}`,
        desc: `SHA ${c.data.sha}`,
      });
    }
    for (const rev of reviews) {
      list.push({
        id: rev.id,
        at: Number(rev.at ?? 0),
        tone: rev.data.verdict === "APPROVE" ? "ok" : "warn",
        title: `${rev.data.reviewer} 审查：${rev.data.verdict === "APPROVE" ? "批准通过" : "要求修改"}`,
        desc: rev.data.summary ?? "",
      });
    }
    return list.sort((a, b) => b.at - a.at);
  });

  // Auto-open action modal when arriving from Inbox intent once detail is live
  $effect(() => {
    if (!initialIntent || intentHandled || detail.state !== "live") return;
    if (initialIntent === "reconcile" && pendingReconciles[0] && latestRun) {
      intentHandled = true;
      onOpenModal({
        kind: "reconcile",
        projectId,
        runId: latestRun.data.id,
        execution: pendingReconciles[0].data,
      });
    } else if (initialIntent === "decision" && openDecisions[0]) {
      intentHandled = true;
      onOpenModal({
        kind: "decision",
        projectId,
        decision: openDecisions[0].data,
      });
    } else if (initialIntent === "review") {
      intentHandled = true;
      tab = "evidence";
    }
  });

  async function runAction(action: "runPause" | "runResume" | "runCancel") {
    if (!latestRun || busyOp) return;
    const exec = async () => {
      busyOp = action;
      try {
        await desk.manage("business", {
          action,
          input: {
            project_id: projectId,
            run_id: latestRun.data.id,
            expected_revision: String(latestRun.data.revision),
            idempotency_key: freshKey(action),
            reason: "通过需求抽屉执行生命周期操作",
          },
        });
        feedback.toast(
          action === "runPause"
            ? "已暂停运行"
            : action === "runResume"
              ? "已恢复运行"
              : "已提交取消运行",
        );
      } catch (err) {
        feedback.toast(err instanceof Error ? err.message : "操作失败", {
          tone: "error",
        });
      } finally {
        busyOp = "";
      }
    };
    if (action === "runCancel") {
      feedback.ask({
        title: "取消当前运行轮次",
        body: "取消后未完成的工作项将停止推进；如仍有活跃执行，可能需要后续独立对账。",
        confirmLabel: "确认取消运行",
        danger: true,
        onConfirm: exec,
      });
    } else {
      await exec();
    }
  }

  async function workAction(
    item: Row,
    action: "workPause" | "workResume" | "workCancel",
  ) {
    if (busyOp) return;
    const exec = async () => {
      busyOp = `${action}:${item.data.id}`;
      try {
        await desk.manage("business", {
          action,
          input: {
            project_id: projectId,
            work_item_id: item.data.id,
            expected_revision: String(item.data.revision),
            idempotency_key: freshKey(action),
            reason: "通过工作项列表执行控制操作",
          },
        });
        feedback.toast(
          action === "workPause"
            ? "工作项已暂停"
            : action === "workResume"
              ? "工作项已恢复"
              : "工作项已取消",
        );
      } catch (err) {
        feedback.toast(err instanceof Error ? err.message : "操作失败", {
          tone: "error",
        });
      } finally {
        busyOp = "";
      }
    };
    if (action === "workCancel") {
      feedback.ask({
        title: "取消该工作项",
        body: `确定要取消工作项「${item.data.title}」吗？取消后不可恢复此工作项。`,
        confirmLabel: "确认取消",
        danger: true,
        onConfirm: exec,
      });
    } else {
      await exec();
    }
  }

  async function toggleArchive() {
    if (!req || busyOp) return;
    const nextArchived = !Boolean(req.archived);
    const prevRevision = String(req.revision);
    busyOp = "archive";
    try {
      const res = await desk.manage("business", {
        action: "requirementArchive",
        input: {
          project_id: projectId,
          requirement_id: requirementId,
          expected_revision: prevRevision,
          archived: nextArchived,
          reason: nextArchived ? "工作台归档需求" : "工作台恢复需求",
          idempotency_key: freshKey("req-arch"),
        },
      });
      const updatedRev = String(res?.revision ?? Number(prevRevision) + 1);
      feedback.toast(nextArchived ? "需求已归档" : "需求已恢复", {
        undo: async () => {
          await desk.manage("business", {
            action: "requirementArchive",
            input: {
              project_id: projectId,
              requirement_id: requirementId,
              expected_revision: updatedRev,
              archived: !nextArchived,
              reason: "撤销归档操作",
              idempotency_key: freshKey("req-arch-undo"),
            },
          });
          feedback.toast(nextArchived ? "已撤销归档" : "已恢复归档状态");
        },
      });
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "归档操作失败", {
        tone: "error",
      });
    } finally {
      busyOp = "";
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !closureTarget) onClose();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="scrim" role="presentation" onclick={onClose}></div>

<aside
  class="drawer"
  class:full
  aria-label="需求详情"
  data-testid="requirement-drawer"
>
  <div class="dh">
    <div class="tl">
      <div style="flex:1; min-width:0;">
        <h2>{req?.title ?? "正在加载需求详情…"}</h2>
        {#if req}
          <div class="sub">
            <span class="bd">{req.projectName}</span>
            <code class="mono">{String(req.id).slice(0, 8)}</code>
            <span class={pri.cls}>
              <Icon name="flag" size={12} />
              {pri.label} ({pri.num})
            </span>
            <span>版本 <code class="mono">v{req.version}</code></span>
            {#if Boolean(req.archived)}
              <span class="bd warn">已归档</span>
            {/if}
            {#if isClosed}
              <span
                class={`bd ${reqBadgeTone(currentClosure?.data?.disposition ?? headStatus)}`}
                >{REQ_STATUS_LABEL[
                  currentClosure?.data?.disposition ?? headStatus
                ] ?? "外部结案已提交"}</span
              >
            {:else if headStatus}
              <span class={`bd ${reqBadgeTone(headStatus)}`}
                >{REQ_STATUS_LABEL[headStatus] ?? headStatus}</span
              >
            {:else if latestRun}
              <span class="bd info">
                {REQ_STATUS_LABEL[latestRun.data.state] ?? latestRun.data.state}
                <code class="code-tag">{latestRun.data.state}</code>
              </span>
            {:else}
              <span class="bd">草稿 <code class="code-tag">DRAFT</code></span>
            {/if}
          </div>
        {/if}
      </div>
      <button
        type="button"
        class="btn ghost sm"
        title={full ? "还原抽屉宽度" : "展开为全页"}
        aria-label={full ? "还原抽屉宽度" : "展开为全页"}
        onclick={() => (full = !full)}
      >
        <Icon name="expand" size={14} />
      </button>
      <button
        type="button"
        class="btn ghost sm"
        aria-label="关闭需求详情"
        onclick={onClose}
      >
        <Icon name="x" size={15} />
      </button>
    </div>

    {#if req && detail.state === "live"}
      <div class="actbar">
        {#if canEdit}
          <button
            type="button"
            class="btn sm"
            onclick={() =>
              onOpenModal({ kind: "edit", projectId, requirementId })}
          >
            <Icon name="edit" size={13} /> 编辑
          </button>
        {/if}

        {#if !isClosed && canDispatch && (!latestRun || latestRun.data.state === "CANCELLED" || latestRun.data.state === "DONE")}
          <button
            type="button"
            class="btn pri sm"
            onclick={() =>
              onOpenModal({
                kind: "activate",
                projectId,
                requirementId,
                title: req.title,
                revision: String(req.revision),
                version: String(req.version),
                trustedHead: detail.meta.trustedHead,
                fallbackSha: latestRun?.data?.baseSha,
                rerunFromRunId: latestRun?.data?.id ?? null,
              })}
          >
            <Icon name={latestRun ? "redo" : "rocket"} size={13} />
            {latestRun ? "重跑新轮次" : "转为可执行"}
          </button>
        {/if}

        {#if closureEligible}<button
            type="button"
            class="btn sm"
            onclick={openClosure}>外部结案</button
          >{/if}
        {#if !isClosed && pendingReconciles[0] && latestRun && isOwner}
          <button
            type="button"
            class="btn danger sm"
            onclick={() =>
              onOpenModal({
                kind: "reconcile",
                projectId,
                runId: latestRun.data.id,
                execution: pendingReconciles[0].data,
              })}
          >
            <Icon name="alert" size={13} /> 立即对账
          </button>
        {/if}

        {#if openDecisions[0] && canDispatch}
          <button
            type="button"
            class="btn pri sm"
            onclick={() =>
              onOpenModal({
                kind: "decision",
                projectId,
                decision: openDecisions[0].data,
              })}
          >
            <Icon name="help" size={13} /> 处理决策
          </button>
        {/if}

        {#if reviewableItem && isReviewer}
          <button
            type="button"
            class="btn pri sm"
            onclick={() => (tab = "evidence")}
          >
            <Icon name="eye" size={13} /> 人工审查
          </button>
        {/if}

        {#if !isClosed && latestRun && canDispatch}
          {#if latestRun.data.state === "ACTIVE"}
            <button
              type="button"
              class="btn sm"
              disabled={!!busyOp}
              onclick={() => runAction("runPause")}
            >
              <Icon name="pause" size={13} /> 暂停运行
            </button>
          {:else if latestRun.data.state === "PAUSED"}
            <button
              type="button"
              class="btn sm"
              disabled={!!busyOp}
              onclick={() => runAction("runResume")}
            >
              <Icon name="play" size={13} /> 恢复运行
            </button>
          {/if}
          {#if latestRun.data.state === "ACTIVE" || latestRun.data.state === "PAUSED"}
            <button
              type="button"
              class="btn danger sm"
              disabled={!!busyOp}
              onclick={() => runAction("runCancel")}
            >
              取消运行
            </button>
          {/if}
        {/if}

        {#if isOwner}
          <button
            type="button"
            class="btn ghost sm"
            style="margin-left:auto;"
            disabled={!!busyOp}
            onclick={toggleArchive}
          >
            <Icon name="archive" size={13} />
            {Boolean(req.archived) ? "恢复归档" : "归档"}
          </button>
        {/if}
      </div>
    {/if}

    <div class="tabs" role="tablist">
      <button
        type="button"
        role="tab"
        aria-selected={tab === "overview"}
        class:on={tab === "overview"}
        onclick={() => (tab = "overview")}
      >
        概览
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tab === "spec"}
        class:on={tab === "spec"}
        onclick={() => (tab = "spec")}
      >
        正文与验收
        <span class="n">{criteria.length}</span>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tab === "timeline"}
        class:on={tab === "timeline"}
        onclick={() => (tab = "timeline")}
      >
        执行时间线
        <span class="n">{timelineRows.length}</span>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tab === "evidence"}
        class:on={tab === "evidence"}
        onclick={() => (tab = "evidence")}
      >
        证据与审查
        <span class="n">{evidences.length + reviews.length}</span>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tab === "audit"}
        class:on={tab === "audit"}
        onclick={() => (tab = "audit")}
      >
        审计
        <span class="n">{audits.length}</span>
      </button>
    </div>
  </div>

  <div class="db">
    {#if detail.state === "forbidden"}
      <div class="callout bad">
        <Icon name="alert" size={16} />
        <div class="grow">当前账号无权查看该需求，或需求已不可见。</div>
      </div>
    {:else if detail.state === "error"}
      <div class="callout bad">
        <Icon name="alert" size={16} />
        <div class="grow">
          读取需求详情失败（{detail.errorCode ?? "ERROR"}）。
        </div>
        <button type="button" class="btn sm" onclick={() => desk.retryErrors()}>
          重试
        </button>
      </div>
    {:else if detail.state === "loading" && !req}
      <div class="empty">正在读取实时详情…</div>
    {:else if req}
      {#if detail.state === "stale"}
        <div class="callout warn">
          <Icon name="alert" size={15} />
          <div class="grow small">
            实时连接中断，当前展示上次快照，正在自动重连…
          </div>
        </div>
      {/if}

      {#if closures.length > 0 && detail.state === "live"}
        <div class="sec-t">外部结案事实</div>
        {#each closures.map((closure) => closure.data) as c (c.id)}
          <div class="panel">
            <div class="pb">
              <div class="row">
                <span class={`bd ${reqBadgeTone(c.disposition)}`}
                  >{REQ_STATUS_LABEL[c.disposition] ?? c.disposition}</span
                ><span class="small muted"
                  >v{c.version} · {String(c.version) === String(req.version)
                    ? "当前版本"
                    : "历史版本"}</span
                >
              </div>
              <p style="white-space:pre-wrap;overflow-wrap:anywhere;">
                {c.reason}
              </p>
              <div class="small muted">
                记录人：{c.recordedByLabel ?? c.recordedBy} · 记录时间：{exactTime(
                  c.recordedAt,
                )}
              </div>
              <div class="small muted">
                实际发生时间：{c.occurredAt == null
                  ? "未指定"
                  : exactTime(c.occurredAt)}{c.cancelledRunId
                  ? ` · 已取消未执行运行 ${c.cancelledRunId}`
                  : ""}
              </div>
              {#each c.evidenceRefs ?? [] as ref, i (i)}<div
                  class="small"
                  style="overflow-wrap:anywhere;"
                >
                  {ref.label} · {ref.uri}{ref.sha256
                    ? ` · SHA256 ${ref.sha256}`
                    : ""}
                </div>{/each}
            </div>
          </div>
        {/each}
      {/if}
      {#if tab === "overview"}
        {#if pendingReconciles.length > 0}
          <div class="callout bad">
            <Icon name="alert" size={16} />
            <div class="grow">
              <strong>有 {pendingReconciles.length} 条执行等待独立对账</strong>
              <div class="small muted">
                执行在异常退出或租约超时后需由所有者核实并提交对账证明，之后工作项才能继续。
              </div>
            </div>
            {#if isOwner && latestRun}
              <button
                type="button"
                class="btn danger solid sm"
                onclick={() =>
                  onOpenModal({
                    kind: "reconcile",
                    projectId,
                    runId: latestRun.data.id,
                    execution: pendingReconciles[0].data,
                  })}
              >
                去对账
              </button>
            {/if}
          </div>
        {/if}

        {#each openDecisions as d (d.id)}
          <div class="callout warn">
            <Icon name="help" size={16} />
            <div class="grow">
              <strong>待你决策</strong>
              <div class="small" style="margin-top:2px;">{d.data.question}</div>
            </div>
            {#if canDispatch}
              <button
                type="button"
                class="btn pri sm"
                onclick={() =>
                  onOpenModal({
                    kind: "decision",
                    projectId,
                    decision: d.data,
                  })}
              >
                去处理
              </button>
            {/if}
          </div>
        {/each}

        {#if isClosed}
          <div class="callout info">
            <strong>当前版本已外部结案，不是平台验收完成。</strong>
            <div class="small muted">
              保留历史运行和证据，不生成虚假执行结果。
            </div>
          </div>
        {:else if !latestRun}
          <div class="callout info">
            <Icon name="rocket" size={16} />
            <div class="grow">
              <strong>当前为需求草稿</strong>
              <div class="small muted">
                激活为可执行后，系统会冻结版本并创建开发工作项供代理领取。
              </div>
            </div>
            {#if canDispatch}
              <button
                type="button"
                class="btn pri sm"
                onclick={() =>
                  onOpenModal({
                    kind: "activate",
                    projectId,
                    requirementId,
                    title: req.title,
                    revision: String(req.revision),
                    version: String(req.version),
                    trustedHead: detail.meta.trustedHead,
                  })}
              >
                转为可执行
              </button>
            {/if}
          </div>
        {:else}
          {#if !latestRun.data.workflow}
            <div class="row">
              <span class="small muted"
                >既有运行 · 冻结流程为开发 → Test → Review → 交付</span
              >
              {#if mayMigrate}
                <button type="button" class="btn sm" onclick={openMigration}
                  >检查迁移至新流程</button
                >
              {/if}
            </div>
          {/if}
          <div class="stepper" aria-label="执行流水线阶段">
            {#each phaseOrder as phase, idx (phase)}
              {@const isDone = idx < currentPhaseIdx}
              {@const isCur = idx === currentPhaseIdx}
              {@const isAlert =
                isCur &&
                (pendingReconciles.length > 0 ||
                  openDecisions.length > 0 ||
                  latestRun.data.state === "PAUSED")}
              <div
                class="step"
                class:done={isDone}
                class:cur={isCur}
                class:alert={isAlert}
              >
                <div class="c">
                  {#if isDone}
                    <Icon name="check" size={12} />
                  {:else}
                    {idx + 1}
                  {/if}
                </div>
                <span>{PHASE_LABEL[phase]}</span>
              </div>
            {/each}
          </div>
        {/if}

        <div class="sec-t">
          工作项
          <span class="bd">{items.length}</span>
        </div>
        {#if items.length === 0}
          <div class="panel">
            <div class="empty">尚未生成工作项。</div>
          </div>
        {:else}
          <div class="panel">
            <table class="tb">
              <thead>
                <tr>
                  <th>工作项</th>
                  <th>阶段</th>
                  <th>状态</th>
                  <th>代理 / 候选</th>
                  <th style="text-align:right;">控制</th>
                </tr>
              </thead>
              <tbody>
                {#each items as item (item.id)}
                  {@const d = item.data}
                  <tr>
                    <td>
                      <div style="font-weight:550;">{d.title}</div>
                      {#if d.blockReason}
                        <div class="small" style="color:var(--bad);">
                          阻塞：{d.blockReason}
                        </div>
                      {/if}
                    </td>
                    <td>
                      {PHASE_LABEL[d.phase] ?? d.phase}
                      <code class="code-tag">{d.phase}</code>
                    </td>
                    <td>
                      <span class={`bd ${workBadgeTone(d.state)}`}>
                        {WORK_STATE_LABEL[d.state] ?? d.state}
                      </span>
                    </td>
                    <td class="small muted">
                      <div>{d.agentLabel ?? "待领取"}</div>
                      {#if d.candidateSha}
                        <code class="mono">{shortSha(d.candidateSha)}</code>
                      {/if}
                    </td>
                    <td style="text-align:right; white-space:nowrap;">
                      {#if canDispatch && !["DONE", "CANCELLED"].includes(d.state)}
                        {#if d.state === "PAUSED"}
                          <button
                            type="button"
                            class="btn sm"
                            disabled={!!busyOp}
                            onclick={() => workAction(item, "workResume")}
                          >
                            恢复
                          </button>
                        {:else}
                          <button
                            type="button"
                            class="btn sm"
                            disabled={!!busyOp}
                            onclick={() => workAction(item, "workPause")}
                          >
                            暂停
                          </button>
                        {/if}
                        <button
                          type="button"
                          class="btn danger sm"
                          disabled={!!busyOp}
                          onclick={() => workAction(item, "workCancel")}
                        >
                          取消
                        </button>
                      {:else}
                        <span class="small faint">—</span>
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}

        <div class="sec-t">基础信息</div>
        <div class="panel">
          <div class="pb">
            <dl class="kv">
              <dt>所属项目</dt>
              <dd>
                {req.projectName}
                <code class="code-tag">{req.projectSlug}</code>
              </dd>
              <dt>目标仓库</dt>
              <dd class="mono">{req.repository ?? "—"}</dd>
              <dt>目标分支</dt>
              <dd class="mono">
                {req.baseRef ?? "—"}
                {#if detail.meta.trustedHead}
                  <span class="muted">
                    （HEAD {shortSha(detail.meta.trustedHead.sha)} · {detail
                      .meta.trustedHead.subject}）
                  </span>
                {/if}
              </dd>
              {#if latestRun}
                <dt>轮次基准 SHA</dt>
                <dd class="mono">{latestRun.data.baseSha ?? "—"}</dd>
              {/if}
              {#if req.externalRef}
                <dt>外部编号</dt>
                <dd class="mono">{req.externalRef}</dd>
              {/if}
              <dt>我的项目角色</dt>
              <dd>
                {#each actorRoles as role (role)}
                  <span class="tag mono">{role}</span>
                {:else}
                  <span class="faint">—</span>
                {/each}
              </dd>
            </dl>
          </div>
        </div>
      {:else if tab === "spec"}
        {@const rawText = String(body.rows[0]?.text ?? "")}
        {@const hasControl = /[\u0000-\u0008\u000b\u000c\u000e-\u001f]/.test(
          rawText,
        )}
        <div class="sec-t">
          需求正文
          <span class="bd">版本 v{req.version}</span>
          <div class="r row" style="gap:6px;">
            <button
              type="button"
              class="btn sm"
              disabled={bodyPage === 0 || body.state !== "live"}
              onclick={() => bodyPage--}
            >
              正文上一页
            </button>
            <span class="small muted">
              {bodyPage + 1} / {body.meta.bodyPageCount ?? 1}
            </span>
            <button
              type="button"
              class="btn sm"
              disabled={body.state !== "live" ||
                bodyPage + 1 >= (body.meta.bodyPageCount ?? 1)}
              onclick={() => bodyPage++}
            >
              正文下一页
            </button>
            <button
              type="button"
              class="btn ghost sm"
              onclick={() => (rawBody = !rawBody)}
            >
              {rawBody || hasControl ? "Markdown" : "原文"}
            </button>
            {#if canEdit}
              <button
                type="button"
                class="btn sm"
                onclick={() =>
                  onOpenModal({ kind: "edit", projectId, requirementId })}
              >
                <Icon name="edit" size={12} /> 编辑正文
              </button>
            {/if}
          </div>
        </div>
        <div class="panel">
          <div class="pb">
            {#if body.state === "live" && detail.state === "live"}
              {#if rawBody || hasControl}
                <pre
                  class="requirement-body mono"
                  style="margin:0; white-space:pre-wrap; word-break:break-all;">{rawText}</pre>
              {:else}
                <div class="requirement-body">
                  <MarkdownView text={rawText} />
                </div>
              {/if}
            {:else if body.state === "forbidden"}
              <p class="small" style="color:var(--bad);">
                正文已撤权或不可访问。
              </p>
            {:else if body.state === "stale"}
              <p class="small muted">连接已断开，正等待实时重新核验正文权限…</p>
            {:else if body.state === "error"}
              <p class="small" style="color:var(--bad);">
                读取正文失败（{body.errorCode ?? "ERROR"}）。
              </p>
            {:else}
              <p class="small faint">正在加载正文…</p>
            {/if}
          </div>
        </div>

        <div class="sec-t">
          验收标准
          <span class="bd">{criteria.length}</span>
          <div class="r row" style="gap:6px;">
            <button
              type="button"
              class="btn sm"
              disabled={detailPage === 0}
              onclick={() => detailPage--}
            >
              上一批记录
            </button>
            <button
              type="button"
              class="btn sm"
              disabled={!detail.meta.more}
              onclick={() => detailPage++}
            >
              更多记录
            </button>
          </div>
        </div>
        <div class="panel">
          <div class="pb">
            {#if criteria.length === 0}
              <div class="empty">当前页未包含验收标准。</div>
            {:else}
              {#each criteria as c (c.id)}
                <div class="acc" data-fact-kind="criterion">
                  <span class="id">{c.data.id}</span>
                  <span>{c.data.text}</span>
                </div>
              {/each}
            {/if}
          </div>
        </div>
      {:else if tab === "timeline"}
        <div class="sec-t">
          执行与版本时间线
          <div class="r">
            {#if detailPage > 0}
              <button type="button" class="btn sm" onclick={() => detailPage--}>
                上一批记录
              </button>
            {/if}
            {#if detail.meta.more}
              <button type="button" class="btn sm" onclick={() => detailPage++}>
                更多记录
              </button>
            {/if}
          </div>
        </div>
        {#if timelineRows.length === 0}
          <div class="panel"><div class="empty">暂无执行记录。</div></div>
        {:else}
          <div class="tl-list">
            {#each timelineRows as ev (ev.id)}
              <div class={`tl-i ${ev.tone}`}>
                <div class="h">
                  <strong>{ev.title}</strong>
                  <span class="time" title={exactTime(ev.at)}>
                    {relativeTime(ev.at)}
                  </span>
                </div>
                {#if ev.desc}
                  <div class="d">{ev.desc}</div>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      {:else if tab === "evidence"}
        <div class="sec-t">
          Test 与核验证据
          <span class="bd">{evidences.length}</span>
        </div>
        <div class="panel">
          {#if evidences.length === 0}
            <div class="empty">暂无证据记录。</div>
          {:else}
            <table class="tb">
              <thead>
                <tr>
                  <th>类型 / 检查项</th>
                  <th>结论</th>
                  <th>核验状态</th>
                  <th>候选 SHA</th>
                  <th style="text-align:right;">操作</th>
                </tr>
              </thead>
              <tbody>
                {#each evidences as ev (ev.id)}
                  {@const d = ev.data}
                  {@const canVerifyThis =
                    isVerifier &&
                    d.verification === "REPORTED" &&
                    d.createdBy !== currentPrincipalId}
                  <tr>
                    <td>
                      <strong>{EVIDENCE_KIND_LABEL[d.kind] ?? d.kind}</strong>
                      {#if d.checkKey}
                        <code class="code-tag">{d.checkKey}</code>
                      {/if}
                      <div class="small muted">{d.source}</div>
                    </td>
                    <td>
                      <span
                        class="bd"
                        class:ok={d.conclusion === "PASS"}
                        class:bad={d.conclusion === "FAIL"}
                      >
                        {d.conclusion}
                      </span>
                    </td>
                    <td>
                      <span
                        class="bd"
                        class:ok={d.verification === "VERIFIED"}
                        class:bad={d.verification === "REJECTED"}
                        class:warn={d.verification === "REPORTED"}
                      >
                        {EVIDENCE_VERIF_LABEL[d.verification] ?? d.verification}
                      </span>
                    </td>
                    <td class="mono small">{shortSha(d.candidateSha)}</td>
                    <td style="text-align:right;">
                      {#if canVerifyThis}
                        <button
                          type="button"
                          class="btn pri sm"
                          onclick={() =>
                            onOpenModal({
                              kind: "verifyEvidence",
                              projectId,
                              evidence: d,
                            })}
                        >
                          独立核验
                        </button>
                      {:else}
                        <span class="small faint">—</span>
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>

        {#if reviewableItem && isReviewer}
          {#key `${reviewableItem.data.id}:${reviewableItem.data.candidateSha}:${latestRun?.data?.policyVersion}:${isAiNativeWorkflow(latestRun?.data?.workflow)}`}
            <HumanReviewPanel
              {desk}
              project={projectId}
              item={reviewableItem.data.id}
              sha={reviewableItem.data.candidateSha}
              workflow={latestRun?.data?.workflow}
            />
          {/key}
        {/if}

        {#if reviews.length > 0}
          <div class="sec-t">历史审查记录</div>
          <div class="panel">
            <table class="tb">
              <thead>
                <tr>
                  <th>审查人</th>
                  <th>结论</th>
                  <th>目标 SHA</th>
                  <th>说明</th>
                </tr>
              </thead>
              <tbody>
                {#each reviews as r (r.id)}
                  <tr>
                    <td>{r.data.reviewer}</td>
                    <td>
                      <span
                        class="bd"
                        class:ok={r.data.verdict === "APPROVE"}
                        class:warn={r.data.verdict !== "APPROVE"}
                      >
                        {r.data.verdict === "APPROVE" ? "批准通过" : "要求修改"}
                      </span>
                    </td>
                    <td class="mono small">{shortSha(r.data.targetSha)}</td>
                    <td class="small">{r.data.summary}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}

        {#if findings.length > 0}
          <div class="sec-t">审查发现</div>
          <div class="panel">
            <table class="tb">
              <thead>
                <tr>
                  <th>严重度</th>
                  <th>状态</th>
                  <th>描述</th>
                </tr>
              </thead>
              <tbody>
                {#each findings as f (f.id)}
                  <tr>
                    <td>
                      <span
                        class="bd"
                        class:bad={f.data.severity === "BLOCKER" ||
                          f.data.severity === "HIGH"}
                      >
                        {SEVERITY_LABEL[f.data.severity] ?? f.data.severity}
                      </span>
                    </td>
                    <td>
                      <span class="bd" class:ok={f.data.status === "RESOLVED"}>
                        {f.data.status === "RESOLVED" ? "已解决" : "待处理"}
                      </span>
                    </td>
                    <td class="small">{f.data.description}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}

        {#if latestRun && !isClosed}
          <DeliveryPanel
            {desk}
            {projectId}
            run={latestRun}
            {deliverItem}
            {deliveries}
            {verifiedEvidence}
            allowedModes={detail.meta.allowedDeliveryModes ?? []}
            {isOwner}
            trustedHead={detail.meta.trustedHead}
          />
        {/if}
      {:else}
        <div class="sec-t">
          审计事件
          <div class="r">
            {#if detailPage > 0}
              <button type="button" class="btn sm" onclick={() => detailPage--}>
                上一批
              </button>
            {/if}
            {#if detail.meta.more}
              <button type="button" class="btn sm" onclick={() => detailPage++}>
                更多记录
              </button>
            {/if}
          </div>
        </div>
        <div class="panel">
          {#if audits.length === 0}
            <div class="empty">当前页无审计记录。</div>
          {:else}
            <table class="tb">
              <thead>
                <tr>
                  <th>事件</th>
                  <th>对象</th>
                  <th>操作者</th>
                  <th>时间</th>
                  <th>请求 ID</th>
                </tr>
              </thead>
              <tbody>
                {#each audits as a (a.id)}
                  <tr>
                    <td class="mono">{a.data.event}</td>
                    <td class="small muted">
                      {a.data.aggregate}
                      <code class="code-tag">
                        {String(a.data.aggregateId ?? "").slice(0, 8)}
                      </code>
                    </td>
                    <td>{a.data.actor}</td>
                    <td class="small muted" title={exactTime(a.at)}>
                      {relativeTime(a.at)}
                    </td>
                    <td class="mono small faint">
                      {String(a.data.requestId ?? "").slice(0, 8)}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</aside>

{#if migrationOpen}
  <Modal
    title="迁移当前旧运行"
    onClose={() => !migrationBusy && (migrationOpen = false)}
  >
    <form
      id="cp-migrate-workflow"
      onsubmit={submitMigration}
      style="display:grid;gap:12px;"
    >
      <div class="callout warn">
        将追加项目策略版本，并仅在服务端确认当前旧运行无活跃租约、未对账事项及不兼容阶段记录时，切换为开发
        → Review → Test →
        交付。已有证据不代替后续审核或验收。新项目策略对后续运行和当前授权有影响。若旧冻结与现行项目策略存在其他差异，服务端拒绝迁移，保留原流程。
      </div>
      {#if migration}
        <div class="small">
          旧冻结 Review：{migration.frozenIndependent
            ? "要求独立"
            : "不要求独立"}，至少 {migration.frozenApprovals} 位不同批准者。以下默认保留旧冻结与现行策略中更强的约束；可明确调整。
        </div>
        <label class="chk"
          ><input
            type="checkbox"
            bind:checked={migration.policy.review.independent}
            disabled={!migrationCurrent || migrationBusy}
          /> 要求独立 Review（不同于开发者）</label
        >
        <div class="field">
          <label for="cp-migrate-min">最少不同 Review 批准者</label><input
            id="cp-migrate-min"
            type="number"
            min="1"
            class="inp"
            bind:value={migration.policy.review.min_distinct_approvals}
            disabled={!migrationCurrent || migrationBusy}
          />
        </div>
        <label class="chk"
          ><input
            type="checkbox"
            bind:checked={migration.policy.workflow.independent_test}
            disabled={!migrationCurrent || migrationBusy}
          /> 要求独立 Test（不同于开发者与批准者）</label
        >
        {#if !migrationCurrent}
          <div class="callout warn">
            项目或运行版本已改变，请关闭并重新检查。
          </div>
        {/if}
        <div class="field">
          <label for="cp-migrate-reason"
            >迁移原因（必填；若降低独立门禁，请写明理由）</label
          ><textarea
            id="cp-migrate-reason"
            class="inp"
            rows="3"
            required
            bind:value={migrationReason}
            disabled={!migrationCurrent || migrationBusy}
          ></textarea>
        </div>
        <label class="chk"
          ><input
            type="checkbox"
            bind:checked={migrationConfirmed}
            disabled={!migrationCurrent || migrationBusy}
          /> 我确认更新项目执行策略并迁移此运行，保留真实证据与独立性选择。</label
        >
      {:else}
        <div class="small muted">
          等待服务端返回冻结 Review
          策略、当前项目策略与双修订号；数据缺失时不得在界面盲写。请通过 MCP
          读取并由项目所有者明确迁移。
        </div>
      {/if}
    </form>
    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={migrationBusy}
        onclick={() => (migrationOpen = false)}>取消</button
      >
      <button
        type="submit"
        form="cp-migrate-workflow"
        class="btn pri"
        disabled={!migrationCurrent ||
          !migrationConfirmed ||
          !migrationReason.trim() ||
          migrationBusy}>确认迁移</button
      >
    {/snippet}
  </Modal>
{/if}

{#if closureTarget}
  <ExternalClosureModal
    {desk}
    target={closureTarget}
    current={closureCurrent}
    onClose={() => (closureTarget = null)}
    onSuccess={closureSuccess}
  />
{/if}
