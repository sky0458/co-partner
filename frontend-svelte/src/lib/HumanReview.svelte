<script lang="ts">
  import type { LiveDesk } from "./live";
  let {
    desk,
    project,
    item,
    sha,
  }: { desk: LiveDesk; project: string; item: string; sha: string } = $props();
  let assignment = $state<any>(null),
    busy = $state(false),
    notice = $state(""),
    complete = $state(false);
  let reason = $state(""),
    choice = $state(""),
    problem = $state(""),
    severity = $state("HIGH");
  let perCriterion = $state<Record<string, { outcome: string; ids: string[] }>>(
    {},
  );
  let resolved = $state<string[]>([]);
  // Only the idempotency UUID is persisted in this tab; it is not a credential.
  // The server revalidates the authenticated principal and fence on every replay.
  function claimKey() {
    const key = "cp:human-review:" + project + ":" + item + ":" + sha;
    let id = sessionStorage.getItem(key);
    if (!id) {
      id = crypto.randomUUID();
      sessionStorage.setItem(key, id);
    }
    return id;
  }
  let previous = "",
    decisionKey = "";
  function err(e: unknown) {
    return e instanceof Error ? e.message : "审核操作失败";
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
      if (r.execution?.candidate_sha !== sha)
        throw new Error("候选已变，请刷新详情，勿审核旧提交。");
      perCriterion = Object.fromEntries(
        r.criteria.map((c: any) => [c.id, { outcome: "", ids: [] }]),
      );
      assignment = r;
    } catch (e) {
      notice = err(e);
    } finally {
      busy = false;
    }
  }
  function mark(cid: string, id: string) {
    const a = perCriterion[cid];
    a.ids = a.ids.includes(id) ? a.ids.filter((x) => x !== id) : [...a.ids, id];
  }
  async function more() {
    if (busy || !assignment?.next_cursor) return;
    busy = true;
    notice = "";
    try {
      const page = await desk.review("evidence", {
        project_id: project,
        execution_id: assignment.execution.id,
        cursor: assignment.next_cursor,
      });
      // Replace rather than append arbitrarily large pages; per-criterion selections persist separately.
      assignment.evidence = page.items;
      assignment.next_cursor = page.next_cursor;
    } catch (e) {
      notice = err(e);
    } finally {
      busy = false;
    }
  }
  async function decide() {
    if (busy || complete || !assignment) return;
    busy = true;
    notice = "";
    try {
      if (
        !choice ||
        !reason.trim() ||
        Object.values(perCriterion).some((c) => !c.outcome)
      )
        throw new Error("请完成逐项审阅，并填写自己作出的结论和理由。");
      if (
        choice === "APPROVE" &&
        Object.values(perCriterion).some(
          (c) => c.outcome !== "PASS" || !c.ids.length,
        )
      )
        throw new Error("通过的每个验收项都必须引用真实证据。");
      const findings = [];
      if (choice === "REQUEST_CHANGES") {
        if (!problem.trim()) throw new Error("请描述要求修复的问题。");
        const bytes = await crypto.subtle.digest(
          "SHA-256",
          new TextEncoder().encode(item + "\n" + problem.trim()),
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
      notice =
        "已记录审核决定：" +
        (out.review?.id ?? "已提交") +
        "。实际阶段以工作台进度为准。";
    } catch (e) {
      notice = err(e);
    } finally {
      busy = false;
    }
  }
</script>

<section aria-label="人工审核" class="review">
  <p><strong>独立人工审核</strong> · 候选 <code>{sha}</code></p>
  {#if !assignment}<button disabled={busy || complete} onclick={claim}
      >领取此候选并查看证据</button
    >
  {:else if !complete}<small
      >租约到期：{assignment.execution
        .lease_expires_at}；提交后会重新核验权限和候选。</small
    >
    {#if assignment.next_cursor}<button disabled={busy} onclick={more}
        >下一页证据（保留当前勾选）</button
      >{/if}
    {#each assignment.criteria as c (c.id)}<fieldset>
        <legend>{c.text}（{c.id}）</legend>
        <label
          >结论 <select bind:value={perCriterion[c.id].outcome}
            ><option value="">请选择</option><option value="PASS">通过</option
            ><option value="FAIL">不通过</option><option value="UNKNOWN"
              >无法判断</option
            ></select
          ></label
        >
        {#each assignment.evidence as ev (ev.id)}<label class="ev"
            ><input
              type="checkbox"
              checked={perCriterion[c.id].ids.includes(ev.id)}
              onchange={() => mark(c.id, ev.id)}
            />
            {ev.check_key ?? ev.kind} · {ev.source} · {ev.conclusion} ·
            <code>{ev.id}</code></label
          >{/each}
      </fieldset>{/each}
    {#each assignment.findings as f (f.id)}<label class="ev"
        ><input type="checkbox" bind:group={resolved} value={f.id} />
        确认已解决：{f.description ?? f.id}</label
      >{/each}
    <label
      >本人决定 <select bind:value={choice}
        ><option value="">请选择</option><option value="APPROVE">通过</option
        ><option value="REQUEST_CHANGES">要求修改</option></select
      ></label
    >
    <label
      >审核理由<textarea bind:value={reason} maxlength="4096"></textarea></label
    >
    {#if choice === "REQUEST_CHANGES"}<label
        >问题描述<textarea bind:value={problem} maxlength="4096"
        ></textarea></label
      >
      <label
        >严重程度<select bind:value={severity}
          >{#each ["BLOCKER", "HIGH", "MEDIUM", "LOW", "INFO"] as level}<option
              value={level}>{level}</option
            >{/each}</select
        ></label
      >{/if}
    <button disabled={busy || !choice || !reason.trim()} onclick={decide}
      >以当前身份提交审核</button
    >{/if}
  {#if notice}<p aria-live="polite">{notice}</p>{/if}
</section>

<style>
  .review {
    border-inline-start: 2px solid currentColor;
    margin-block: 1rem;
    padding-inline: 0.8rem;
  }
  .review label,
  .review small,
  .ev {
    display: block;
    margin: 0.35rem 0;
  }
  .review fieldset {
    margin: 0.5rem 0;
  }
  .review code {
    overflow-wrap: anywhere;
  }
  .review textarea {
    display: block;
    width: 100%;
  }
</style>
