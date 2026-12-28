<script lang="ts">
  import type { LiveDesk, Row, TrustedHead } from "$lib/live";
  import {
    DELIVERY_MODE_LABEL,
    DELIVERY_STATE_LABEL,
    freshKey,
    shortSha,
  } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    desk,
    projectId,
    run,
    deliverItem,
    deliveries,
    verifiedEvidence,
    allowedModes,
    isOwner,
    trustedHead,
  }: {
    desk: LiveDesk;
    projectId: string;
    run: Row | null;
    deliverItem: Row | null;
    deliveries: Row[];
    verifiedEvidence: Row[];
    allowedModes: string[];
    isOwner: boolean;
    trustedHead: TrustedHead | null | undefined;
  } = $props();

  let mode = $state("MANUAL_ACCEPT");
  let candidateSha = $state("");
  let expectedTargetSha = $state("");
  let prepareReason = $state("");
  let busy = $state(false);

  let confirmOutcome = $state<"ACCEPTED" | "FAILED" | "UNKNOWN">("ACCEPTED");
  let observedSha = $state("");
  let externalRef = $state("");
  let confirmReason = $state("");
  let selectedEvidence = $state<string[]>([]);

  const activeDelivery = $derived(
    deliveries.find((d) =>
      ["AUTHORIZED", "IN_FLIGHT", "UNKNOWN"].includes(d.data?.state),
    ) ?? null,
  );

  $effect(() => {
    if (allowedModes.length > 0 && !allowedModes.includes(mode)) {
      mode = allowedModes[0];
    }
  });

  $effect(() => {
    const sha = deliverItem?.data?.candidateSha ?? "";
    if (sha && !candidateSha) candidateSha = sha;
  });

  $effect(() => {
    const head = trustedHead?.sha ?? run?.data?.baseSha ?? "";
    if (head && !expectedTargetSha) expectedTargetSha = head;
  });

  $effect(() => {
    if (activeDelivery && !observedSha) {
      observedSha = activeDelivery.data?.candidateSha ?? "";
    }
  });

  function submitPrepare(e: Event) {
    e.preventDefault();
    if (!run || !prepareReason.trim() || busy) return;
    feedback.ask({
      title: "发起交付授权",
      body: `将以「${DELIVERY_MODE_LABEL[mode] ?? mode}」模式授权候选 ${shortSha(candidateSha)} 交付至目标分支（期望基准 ${shortSha(expectedTargetSha)}）。此操作会记录正式 OWNER 交付授权。`,
      confirmLabel: "确认授权",
      onConfirm: async () => {
        busy = true;
        try {
          await desk.manage("business", {
            action: "deliveryPrepare",
            input: {
              project_id: projectId,
              idempotency_key: freshKey("deliv-prep"),
              run_id: run.data.id,
              expected_revision: String(run.data.revision),
              candidate_sha: candidateSha.trim(),
              expected_target_sha: expectedTargetSha.trim(),
              mode,
              reason: prepareReason.trim(),
            },
          });
          prepareReason = "";
          feedback.toast("已创建交付授权");
        } finally {
          busy = false;
        }
      },
    });
  }

  function submitConfirm(e: Event) {
    e.preventDefault();
    if (!activeDelivery || !confirmReason.trim() || busy) return;
    const d = activeDelivery.data;
    feedback.ask({
      title:
        confirmOutcome === "ACCEPTED" ? "确认最终交付完成" : "记录交付确认结果",
      body:
        confirmOutcome === "ACCEPTED"
          ? `确认后该轮次将进入 DONE 终态（交付记录 ${String(d.id).slice(0, 8)}）。此操作不可撤销。`
          : `将交付记录 ${String(d.id).slice(0, 8)} 标记为 ${confirmOutcome}。`,
      confirmLabel: "确认提交",
      danger: confirmOutcome !== "ACCEPTED",
      onConfirm: async () => {
        busy = true;
        try {
          await desk.manage("business", {
            action: "deliveryConfirm",
            input: {
              project_id: projectId,
              idempotency_key: freshKey("deliv-conf"),
              delivery_id: d.id,
              expected_revision: String(d.revision),
              outcome: confirmOutcome,
              observed_sha: observedSha.trim() || null,
              external_ref: externalRef.trim() || null,
              evidence_ids: selectedEvidence,
              reason: confirmReason.trim(),
            },
          });
          confirmReason = "";
          externalRef = "";
          selectedEvidence = [];
          feedback.toast(
            confirmOutcome === "ACCEPTED" ? "交付已确认完成" : "已记录交付状态",
          );
        } finally {
          busy = false;
        }
      },
    });
  }
</script>

<section class="panel" style="margin-top:14px;">
  <div class="ph">
    <Icon name="shield" size={15} />
    <h3>交付授权与确认</h3>
    {#if activeDelivery}
      <span class="bd brand">
        {DELIVERY_STATE_LABEL[activeDelivery.data.state] ??
          activeDelivery.data.state}
      </span>
    {/if}
  </div>
  <div class="pb">
    {#if deliveries.length > 0}
      <table class="tb" style="margin-bottom: 14px;">
        <thead>
          <tr>
            <th>交付记录</th>
            <th>模式</th>
            <th>状态</th>
            <th>候选 / 目标</th>
          </tr>
        </thead>
        <tbody>
          {#each deliveries as row (row.id)}
            {@const d = row.data}
            <tr>
              <td class="mono">{String(d.id).slice(0, 8)}</td>
              <td>
                {DELIVERY_MODE_LABEL[d.mode] ?? d.mode}
                <code class="code-tag">{d.mode}</code>
              </td>
              <td>
                <span
                  class="bd"
                  class:ok={d.state === "ACCEPTED"}
                  class:bad={d.state === "FAILED"}
                  class:warn={d.state === "UNKNOWN" || d.state === "IN_FLIGHT"}
                  class:brand={d.state === "AUTHORIZED"}
                >
                  {DELIVERY_STATE_LABEL[d.state] ?? d.state}
                </span>
              </td>
              <td class="mono small">
                {shortSha(d.candidateSha)} → {shortSha(
                  d.observedSha ?? d.expectedTargetSha,
                )}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}

    {#if !isOwner}
      <p class="small muted mb0">仅项目所有者（OWNER）可发起交付授权与确认。</p>
    {:else if activeDelivery}
      <form onsubmit={submitConfirm}>
        <div class="grid2">
          <div class="field">
            <label for="cp-deliv-outcome">确认结果</label>
            <select
              id="cp-deliv-outcome"
              class="inp"
              bind:value={confirmOutcome}
            >
              <option value="ACCEPTED">确认交付通过 (ACCEPTED)</option>
              <option value="FAILED">交付失败 (FAILED)</option>
              <option value="UNKNOWN">状态未明 (UNKNOWN)</option>
            </select>
          </div>
          <div class="field">
            <label for="cp-deliv-obs">实际观测提交 SHA（选填）</label>
            <input
              id="cp-deliv-obs"
              class="inp mono"
              bind:value={observedSha}
              placeholder="40 位完整 Git SHA"
            />
          </div>
        </div>
        <div class="grid2">
          <div class="field">
            <label for="cp-deliv-ext">外部关联标识（如 PR / Release URL）</label
            >
            <input
              id="cp-deliv-ext"
              class="inp"
              bind:value={externalRef}
              placeholder="可选"
            />
          </div>
          <div class="field">
            <label for="cp-deliv-creason">确认说明（必填）</label>
            <input
              id="cp-deliv-creason"
              class="inp"
              bind:value={confirmReason}
              placeholder="例如：已完成独立复核并认可发布"
              required
            />
          </div>
        </div>
        {#if verifiedEvidence.length > 0}
          <div class="field">
            <label>引用已核验证据（可选）</label>
            <div class="row" style="gap:8px;">
              {#each verifiedEvidence as ev (ev.id)}
                <label class="chk small">
                  <input
                    type="checkbox"
                    checked={selectedEvidence.includes(ev.data.id)}
                    onchange={() =>
                      (selectedEvidence = selectedEvidence.includes(ev.data.id)
                        ? selectedEvidence.filter((x) => x !== ev.data.id)
                        : [...selectedEvidence, ev.data.id])}
                  />
                  <span>{ev.data.kind} {ev.data.checkKey ?? ""}</span>
                </label>
              {/each}
            </div>
          </div>
        {/if}
        <button
          type="submit"
          class="btn pri"
          disabled={busy || !confirmReason.trim()}
        >
          {busy ? "提交中…" : "提交交付确认"}
        </button>
      </form>
    {:else if run && run.data.state === "ACTIVE" && deliverItem && deliverItem.data.phase === "DELIVER"}
      <form onsubmit={submitPrepare}>
        <div class="grid2">
          <div class="field">
            <label for="cp-deliv-mode">交付模式</label>
            <select id="cp-deliv-mode" class="inp" bind:value={mode}>
              {#each allowedModes.length ? allowedModes : ["MANUAL_ACCEPT"] as m (m)}
                <option value={m}>
                  {DELIVERY_MODE_LABEL[m] ?? m} ({m})
                </option>
              {/each}
            </select>
          </div>
          <div class="field">
            <label for="cp-deliv-preason">授权理由（必填）</label>
            <input
              id="cp-deliv-preason"
              class="inp"
              bind:value={prepareReason}
              placeholder="例如：独立审查已通过，授权交付"
              required
            />
          </div>
        </div>
        <div class="grid2">
          <div class="field">
            <label for="cp-deliv-csha">候选提交 SHA</label>
            <input
              id="cp-deliv-csha"
              class="inp mono"
              bind:value={candidateSha}
              placeholder="40 位完整 Git SHA"
              required
            />
          </div>
          <div class="field">
            <label for="cp-deliv-tsha">
              预期目标分支 HEAD SHA
              {#if trustedHead}
                <span class="faint">（自动读取：{trustedHead.subject}）</span>
              {/if}
            </label>
            <input
              id="cp-deliv-tsha"
              class="inp mono"
              bind:value={expectedTargetSha}
              placeholder="40 位完整 Git SHA"
              required
            />
          </div>
        </div>
        <button
          type="submit"
          class="btn pri"
          disabled={busy ||
            !candidateSha.trim() ||
            !expectedTargetSha.trim() ||
            !prepareReason.trim()}
        >
          {busy ? "授权中…" : "发起交付授权"}
        </button>
      </form>
    {:else}
      <p class="small muted mb0">
        当前需求尚未进入可交付状态（需所有前置工作项完成真实 Review 与
        Test，且运行处于进行中）。
      </p>
    {/if}
  </div>
</section>
