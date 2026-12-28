<script lang="ts">
  import { ReviewFailure, type LiveDesk } from "$lib/live";
  import { SEVERITY_LABEL, shortSha, isAiNativeWorkflow } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    desk,
    project,
    item,
    sha,
    workflow,
  }: {
    desk: LiveDesk;
    project: string;
    item: string;
    sha: string;
    workflow: unknown;
  } = $props();
  const aiNative = $derived(isAiNativeWorkflow(workflow));

  let assignment = $state<any>(null);
  let busy = $state(false);
  let notice = $state("");
  let complete = $state(false);
  let reason = $state("");
  let choice = $state<"" | "APPROVE" | "REQUEST_CHANGES">("");
  let problem = $state("");
  let severity = $state("HIGH");
  let perCriterion = $state<Record<string, { outcome: string; ids: string[] }>>(
    {},
  );
  let resolved = $state<string[]>([]);
  let retry = $state(false);
  let remainingSec = $state<number | null>(null);

  let renewKey = "";
  let renewSeq = "";
  let previous = "";
  let decisionKey = "";

  // Only the idempotency UUID is persisted in this tab; never a credential.
  const keyName = () => `cp:human-review:${project}:${item}:${sha}`;

  function claimKey() {
    const key = keyName();
    let id = sessionStorage.getItem(key);
    if (!id) {
      id = crypto.randomUUID();
      sessionStorage.setItem(key, id);
    }
    return id;
  }

  function errMsg(e: unknown) {
    return e instanceof Error ? e.message : "审核操作失败";
  }

  function discardLease() {
    sessionStorage.removeItem(keyName());
    assignment = null;
    retry = true;
    perCriterion = {};
    resolved = [];
    reason = "";
    problem = "";
    choice = "";
    severity = "HIGH";
    previous = "";
    decisionKey = "";
    renewKey = "";
    renewSeq = "";
    remainingSec = null;
  }

  function fail(e: unknown) {
    if (
      e instanceof ReviewFailure &&
      [
        "LEASE_EXPIRED",
        "EXECUTION_REVOKED",
        "STALE_FENCE",
        "FORBIDDEN",
        "AUTHENTICATION_REQUIRED",
        "NOT_FOUND",
        "NOT_CLAIMED",
        "RECONCILIATION_REQUIRED",
        "CANDIDATE_MISMATCH",
      ].includes(e.code)
    ) {
      discardLease();
      notice = `${errMsg(e)}；恢复资格或完成独立对账后，可重新领取。`;
    } else {
      notice = errMsg(e);
    }
  }

  $effect(() => {
    const expiry = assignment?.execution?.lease_expires_at;
    if (!expiry || complete) {
      remainingSec = null;
      return;
    }
    const deadline = Date.parse(expiry);
    const update = () => {
      const left = Math.max(0, Math.floor((deadline - Date.now()) / 1000));
      remainingSec = left;
      if (left <= 0 && !busy) {
        discardLease();
        notice = "审核租约已到期，旧表单失效。完成独立对账后可重新领取。";
      }
    };
    update();
    const timer = setInterval(update, 1000);
    return () => clearInterval(timer);
  });

  function formatCountdown(sec: number | null): string {
    if (sec === null) return "—";
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }

  async function claim() {
    if (busy || complete) return;
    busy = true;
    notice = "";
    try {
      const r = await desk.review("claim", {
        project_id: project,
        work_item_id: item,
        idempotency_key: claimKey(),
      });
      if (r.execution?.candidate_sha !== sha) {
        throw new Error("候选提交已变化，请刷新详情，勿审核旧提交。");
      }
      perCriterion = Object.fromEntries(
        r.criteria.map((c: any) => [c.id, { outcome: "", ids: [] }]),
      );
      assignment = r;
      feedback.toast("已领取审核租约");
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  async function renew() {
    if (!assignment || busy || complete) return;
    const ex = assignment.execution;
    busy = true;
    try {
      const seq = (BigInt(ex.heartbeat_seq) + 1n).toString();
      if (renewSeq !== seq) {
        renewKey = crypto.randomUUID();
        renewSeq = seq;
      }
      const updated = await desk.review("renew", {
        project_id: project,
        execution_id: ex.id,
        fence: ex.fence,
        heartbeat_seq: seq,
        idempotency_key: renewKey,
      });
      if (assignment?.execution.id === updated.id) {
        assignment.execution = updated;
        notice = "审核租约已续期。";
        feedback.toast("审核租约已续期");
      }
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  function toggleEvidence(cid: string, id: string) {
    const entry = perCriterion[cid];
    entry.ids = entry.ids.includes(id)
      ? entry.ids.filter((x) => x !== id)
      : [...entry.ids, id];
  }

  async function loadMoreEvidence() {
    if (busy || !assignment?.next_cursor) return;
    busy = true;
    notice = "";
    try {
      const page = await desk.review("evidence", {
        project_id: project,
        execution_id: assignment.execution.id,
        cursor: assignment.next_cursor,
      });
      assignment.evidence = page.items;
      assignment.next_cursor = page.next_cursor;
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  async function submitReview(e: Event) {
    e.preventDefault();
    if (busy || complete || !assignment) return;
    busy = true;
    notice = "";
    try {
      if (
        !choice ||
        !reason.trim() ||
        Object.values(perCriterion).some((c) => !c.outcome)
      ) {
        throw new Error("请完成逐项审阅，并填写最终结论与审查说明。");
      }
      if (
        choice === "APPROVE" &&
        Object.values(perCriterion).some(
          (c) => c.outcome !== "PASS" || (!aiNative && !c.ids.length),
        )
      ) {
        throw new Error(
          aiNative
            ? "批准 Review 时，每条验收标准都必须为审查通过。"
            : "批准时，每条验收标准都必须为通过并至少勾选 1 条已核验证据。",
        );
      }
      const findings = [];
      if (choice === "REQUEST_CHANGES") {
        if (!problem.trim()) throw new Error("请描述要求修复的问题。");
        const bytes = await crypto.subtle.digest(
          "SHA-256",
          new TextEncoder().encode(`${item}\n${problem.trim()}`),
        );
        findings.push({
          severity,
          description: problem.trim(),
          location: null,
          reproduction: null,
          fingerprint: Array.from(new Uint8Array(bytes), (b) =>
            b.toString(16).padStart(2, "0"),
          ).join(""),
        });
      }
      const body = {
        project_id: project,
        execution_id: assignment.execution.id,
        fence: assignment.execution.fence,
        target_sha: sha,
        verdict: choice,
        summary: reason.trim(),
        findings,
        resolved_finding_ids: resolved,
        criterion_results: Object.entries(perCriterion).map(
          ([criterion_id, c]) => ({
            criterion_id,
            conclusion: c.outcome,
            evidence_ids: c.ids,
          }),
        ),
        evidence_ids: [
          ...new Set(Object.values(perCriterion).flatMap((c) => c.ids)),
        ],
      };
      const stable = JSON.stringify(body);
      if (previous !== stable) {
        previous = stable;
        decisionKey = crypto.randomUUID();
      }
      const out = await desk.review("submit", {
        ...body,
        idempotency_key: decisionKey,
      });
      complete = true;
      sessionStorage.removeItem(keyName());
      notice = `已记录审核决定：${out.review?.id ?? "已提交"}。实际阶段以工作台进度为准。`;
      feedback.toast(
        choice === "APPROVE"
          ? aiNative
            ? "已提交 Review 结论，仍须最终 Test"
            : "已提交批准结论"
          : "已要求修改并退回开发",
      );
    } catch (err) {
      fail(err);
    } finally {
      busy = false;
    }
  }
</script>

<section class="panel" aria-label="人工审核" style="margin-top:14px;">
  <div class="ph">
    <Icon name="eye" size={15} />
    <h3>人工代码审查</h3>
    <code class="mono muted">{shortSha(sha)}</code>
    <div class="r">
      {#if assignment && !complete}
        <span class="bd" class:warn={(remainingSec ?? 999) < 120}>
          租约剩余 {formatCountdown(remainingSec)}
        </span>
        <button type="button" class="btn sm" disabled={busy} onclick={renew}>
          续期审核租约
        </button>
      {/if}
    </div>
  </div>

  <div class="pb">
    {#if !assignment}
      <p class="small muted" style="margin:0 0 10px;">
        审查将为你签发独立租约，并锁定当前候选提交 <code class="mono"
          >{sha}</code
        >。{aiNative
          ? "现有可信证据可选引用，最终 Test 在 Review 通过后进行。"
          : "旧流程批准前须逐项引用已核验证据。"}
      </p>
      <button
        type="button"
        class="btn pri"
        disabled={busy || complete}
        onclick={claim}
      >
        {busy ? "领取中…" : retry ? "重新领取此候选" : "领取此候选并查看证据"}
      </button>
    {:else if !complete}
      {#if assignment.next_cursor}
        <div class="row" style="margin-bottom: 12px;">
          <span class="small muted"
            >当前已载入 {assignment.evidence?.length ?? 0} 条已核验证据</span
          >
          <button
            type="button"
            class="btn sm"
            disabled={busy}
            onclick={loadMoreEvidence}
          >
            下一页证据（保留当前勾选）
          </button>
        </div>
      {/if}

      <form onsubmit={submitReview}>
        <div style="margin-bottom: 14px;">
          <div class="small" style="font-weight:600; margin-bottom:6px;">
            {aiNative
              ? "逐项审查验收标准（可选引用现有可信证据，最终 Test 尚未完成）"
              : "逐项核对验收标准与关联证据"}
          </div>
          {#each assignment.criteria as c (c.id)}
            <div class="acc" style="flex-direction:column; gap:8px;">
              <div
                class="row"
                style="width:100%; justify-content:space-between;"
              >
                <div>
                  <span class="id">{c.id}</span>
                  <span>{c.text}</span>
                </div>
                <div
                  class="verdict"
                  role="group"
                  aria-label={`验收标准 ${c.id}`}
                >
                  <button
                    type="button"
                    class:on={perCriterion[c.id]?.outcome === "PASS"}
                    class="p"
                    onclick={() => (perCriterion[c.id].outcome = "PASS")}
                  >
                    通过
                  </button>
                  <button
                    type="button"
                    class:on={perCriterion[c.id]?.outcome === "FAIL"}
                    class="f"
                    onclick={() => (perCriterion[c.id].outcome = "FAIL")}
                  >
                    不通过
                  </button>
                  <button
                    type="button"
                    class:on={perCriterion[c.id]?.outcome === "UNKNOWN"}
                    class="u"
                    onclick={() => (perCriterion[c.id].outcome = "UNKNOWN")}
                  >
                    待确认
                  </button>
                </div>
              </div>
              <div class="row" style="gap:8px; padding-left:4px;">
                {#if (assignment.evidence ?? []).length === 0}
                  <span class="small faint"
                    >{aiNative
                      ? "暂无已核验的证据；可依据实际代码逐项审查，最终 Test 仍必须真实验收。"
                      : "暂无已独立核验的证据（请先在上方核验证据）"}</span
                  >
                {:else}
                  {#each assignment.evidence as ev (ev.id)}
                    <label class="chk small">
                      <input
                        type="checkbox"
                        checked={perCriterion[c.id]?.ids.includes(ev.id)}
                        onchange={() => toggleEvidence(c.id, ev.id)}
                      />
                      <span>
                        {ev.kind}
                        {ev.check_key ? ` / ${ev.check_key}` : ""}
                        （{ev.conclusion}）
                      </span>
                    </label>
                  {/each}
                {/if}
              </div>
            </div>
          {/each}
        </div>

        {#if (assignment.findings ?? []).length > 0}
          <div class="field">
            <label>标记已解决的历史发现</label>
            {#each assignment.findings as f (f.id)}
              <label class="chk">
                <input
                  type="checkbox"
                  checked={resolved.includes(f.id)}
                  onchange={() =>
                    (resolved = resolved.includes(f.id)
                      ? resolved.filter((x) => x !== f.id)
                      : [...resolved, f.id])}
                />
                <span>
                  <span class="bd bad"
                    >{SEVERITY_LABEL[f.severity] ?? f.severity}</span
                  >
                  {f.description}
                </span>
              </label>
            {/each}
          </div>
        {/if}

        <div class="field">
          <label>审查结论</label>
          <div class="seg">
            <button
              type="button"
              class:on={choice === "APPROVE"}
              onclick={() => (choice = "APPROVE")}
            >
              批准通过 <code class="code-tag">APPROVE</code>
            </button>
            <button
              type="button"
              class:on={choice === "REQUEST_CHANGES"}
              onclick={() => (choice = "REQUEST_CHANGES")}
            >
              要求修改 <code class="code-tag">REQUEST_CHANGES</code>
            </button>
          </div>
        </div>

        {#if choice === "REQUEST_CHANGES"}
          <div class="grid2">
            <div class="field">
              <label for="cp-rev-sev">问题严重度</label>
              <select id="cp-rev-sev" class="inp" bind:value={severity}>
                <option value="BLOCKER">阻断 (BLOCKER)</option>
                <option value="HIGH">高 (HIGH)</option>
                <option value="MEDIUM">中 (MEDIUM)</option>
                <option value="LOW">低 (LOW)</option>
                <option value="INFO">提示 (INFO)</option>
              </select>
            </div>
            <div class="field">
              <label for="cp-rev-prob">需修复问题描述</label>
              <input
                id="cp-rev-prob"
                class="inp"
                bind:value={problem}
                placeholder="具体指出未满足的条件或缺陷…"
                required
              />
            </div>
          </div>
        {/if}

        <div class="field">
          <label for="cp-rev-summary">审查理由与结论说明</label>
          <textarea
            id="cp-rev-summary"
            class="inp"
            style="min-height: 70px; font-family: inherit;"
            bind:value={reason}
            placeholder="简述本次实际代码审查的依据与结论…"
            required
          ></textarea>
        </div>

        <button type="submit" class="btn pri" disabled={busy}>
          {busy ? "提交中…" : "提交审核结论"}
        </button>
      </form>
    {/if}

    {#if notice}
      <p
        class="small"
        role="status"
        style="margin: 10px 0 0; color: var(--muted);"
      >
        {notice}
      </p>
    {/if}
  </div>
</section>
