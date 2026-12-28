<script lang="ts">
  import type { LiveDesk, Row, View } from "$lib/live";
  import {
    PHASE_LABEL,
    exactTime,
    freshKey,
    relativeTime,
    shortSha,
  } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon, { type IconName } from "$lib/ui/Icon.svelte";

  let {
    desk,
    inbox,
    onOpenRequirement,
    onOpenConnection,
  }: {
    desk: LiveDesk;
    inbox: View;
    onOpenRequirement: (
      projectId: string,
      requirementId: string,
      tab?: string,
      intent?: "reconcile" | "decision" | "review",
    ) => void;
    onOpenConnection: (agentId: string) => void;
  } = $props();

  let busyId = $state("");

  const KIND_META: Record<
    string,
    { label: string; icon: IconName; bg: string; color: string }
  > = {
    reconcile: {
      label: "待对账",
      icon: "alert",
      bg: "var(--bad-soft)",
      color: "var(--bad)",
    },
    decision: {
      label: "待你决策",
      icon: "help",
      bg: "var(--warn-soft)",
      color: "var(--warn)",
    },
    blocked: {
      label: "执行阻塞",
      icon: "alert",
      bg: "var(--bad-soft)",
      color: "var(--bad)",
    },
    review: {
      label: "待审查",
      icon: "eye",
      bg: "var(--info-soft)",
      color: "var(--info)",
    },
    paused: {
      label: "已暂停",
      icon: "pause",
      bg: "var(--warn-soft)",
      color: "var(--warn)",
    },
    expiringKey: {
      label: "密钥即将过期",
      icon: "key",
      bg: "var(--warn-soft)",
      color: "var(--warn)",
    },
  };

  async function resumePaused(row: Row) {
    if (busyId) return;
    busyId = row.id;
    try {
      if (row.scope === "run") {
        await desk.manage("business", {
          action: "runResume",
          input: {
            project_id: row.projectId,
            run_id: row.runId,
            expected_revision: String(row.runRevision),
            idempotency_key: freshKey("run-resume"),
            reason: "从待处理中心恢复运行",
          },
        });
        feedback.toast("已恢复运行");
      } else {
        await desk.manage("business", {
          action: "workResume",
          input: {
            project_id: row.projectId,
            work_item_id: row.itemId,
            expected_revision: String(row.itemRevision),
            idempotency_key: freshKey("work-resume"),
            reason: "从待处理中心恢复工作项",
          },
        });
        feedback.toast("已恢复工作项");
      }
    } catch (e) {
      feedback.toast(e instanceof Error ? e.message : "恢复失败", {
        tone: "error",
      });
    } finally {
      busyId = "";
    }
  }
</script>

<div class="page-h">
  <div>
    <h1>待我处理</h1>
    <p>集中展示跨项目的待对账、待决策、阻塞、待审查、已暂停与即将过期密钥。</p>
  </div>
  <div class="acts">
    {#if inbox.state === "error"}
      <button type="button" class="btn" onclick={() => desk.retryErrors()}>
        重试读取
      </button>
    {/if}
  </div>
</div>

<div class="panel">
  <div class="ph">
    <h3>待办队列</h3>
    <span class="bd">{inbox.meta.total ?? inbox.rows.length} 项</span>
  </div>
  {#if inbox.state === "loading" && inbox.rows.length === 0}
    <div class="empty">正在读取实时待办…</div>
  {:else if inbox.rows.length === 0}
    <div class="empty" style="padding: 48px 16px;">
      <div style="margin-bottom: 6px; color: var(--ok);">
        <Icon name="checkCircle" size={26} />
      </div>
      <div style="font-weight: 600; color: var(--text);">全部已清空</div>
      <div class="small muted mt12" style="margin-top: 4px;">
        当前没有需要人工介入的事项。
      </div>
    </div>
  {:else}
    {#each inbox.rows as row (row.id)}
      {@const meta = KIND_META[row.kind] ?? KIND_META.blocked}
      <div class="inbox-i">
        <div class="ic" style="background:{meta.bg};color:{meta.color};">
          <Icon name={meta.icon} size={16} />
        </div>
        <div style="min-width:0;flex:1;">
          <div class="row" style="gap:6px;">
            <span class="bd">{meta.label}</span>
            {#if row.projectName}
              <span class="small muted">{row.projectName}</span>
            {/if}
            {#if row.kind === "expiringKey"}
              <span class="bd-t">
                {row.actorLabel} · {row.clientLabel}（{row.label}）
              </span>
            {:else}
              <span class="bd-t">{row.requirementTitle}</span>
            {/if}
          </div>
          <div class="sub">
            {#if row.kind === "reconcile"}
              执行 <code class="mono"
                >{String(row.executionId).slice(0, 8)}</code
              >
              （{PHASE_LABEL[row.phase] ?? row.phase} · {row.agentLabel}）状态
              <code class="mono">{row.state}</code>，需独立对账后方能推进
            {:else if row.kind === "decision"}
              {row.question}
            {:else if row.kind === "blocked"}
              阶段 {PHASE_LABEL[row.phase] ?? row.phase}
              <code class="code-tag">{row.phase}</code>
              · {row.blockReason || "执行阻塞，请查看详情"}
            {:else if row.kind === "review"}
              候选 <code class="mono">{shortSha(row.candidateSha)}</code>
              等待 Review
            {:else if row.kind === "paused"}
              {row.scope === "run"
                ? "整个运行轮次已暂停"
                : `${PHASE_LABEL[row.phase] ?? row.phase} 工作项已暂停`}
            {:else if row.kind === "expiringKey"}
              将于 {exactTime(row.expires, true)} 到期（{relativeTime(
                row.expires,
                true,
              )}）
            {/if}
            {#if row.at && row.kind !== "expiringKey"}
              · <span title={exactTime(row.at)}>{relativeTime(row.at)}</span>
            {/if}
          </div>
        </div>
        <div class="acts">
          {#if row.kind === "reconcile"}
            <button
              type="button"
              class="btn pri sm"
              onclick={() =>
                onOpenRequirement(
                  row.projectId,
                  row.requirementId,
                  "overview",
                  "reconcile",
                )}
            >
              去对账
            </button>
          {:else if row.kind === "decision"}
            <button
              type="button"
              class="btn pri sm"
              onclick={() =>
                onOpenRequirement(
                  row.projectId,
                  row.requirementId,
                  "overview",
                  "decision",
                )}
            >
              做决策
            </button>
          {:else if row.kind === "review"}
            <button
              type="button"
              class="btn pri sm"
              onclick={() =>
                onOpenRequirement(
                  row.projectId,
                  row.requirementId,
                  "evidence",
                  "review",
                )}
            >
              开始审查
            </button>
          {:else if row.kind === "paused"}
            <button
              type="button"
              class="btn sm"
              disabled={busyId === row.id}
              onclick={() => resumePaused(row)}
            >
              <Icon name="play" size={12} />
              恢复
            </button>
            <button
              type="button"
              class="btn ghost sm"
              onclick={() =>
                onOpenRequirement(row.projectId, row.requirementId)}
            >
              查看
            </button>
          {:else if row.kind === "expiringKey"}
            <button
              type="button"
              class="btn pri sm"
              onclick={() => onOpenConnection(row.actorId)}
            >
              前往轮换
            </button>
          {:else}
            <button
              type="button"
              class="btn sm"
              onclick={() =>
                onOpenRequirement(row.projectId, row.requirementId)}
            >
              查看详情
            </button>
          {/if}
        </div>
      </div>
    {/each}
  {/if}
</div>
