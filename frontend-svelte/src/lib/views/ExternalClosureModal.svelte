<script lang="ts">
  import Modal from "$lib/ui/Modal.svelte";
  import { freshKey } from "$lib/labels";
  import type { LiveDesk } from "$lib/live";
  import { feedback } from "$lib/toasts.svelte";

  let {
    desk,
    target,
    current,
    onClose,
    onSuccess,
  }: {
    desk: LiveDesk;
    target: {
      project_id: string;
      requirement_id: string;
      expected_revision: string;
      expected_version: string;
      expected_run_revision?: string;
      title: string;
    };
    current: boolean;
    onClose: () => void;
    onSuccess: () => void;
  } = $props();
  let disposition = $state<"EXTERNAL_COMPLETED" | "SUPERSEDED" | "">("");
  let reason = $state("");
  let occurred = $state("");
  let refs = $state([{ id: crypto.randomUUID(), label: "", uri: "" }]);
  let confirmed = $state(false);
  let busy = $state(false);
  let error = $state("");
  let previous = "",
    key = "";
  const size = (s: string) => new TextEncoder().encode(s).length;
  function validUrl(value: string) {
    try {
      const u = new URL(value);
      return (
        u.protocol === "https:" &&
        !!u.hostname &&
        !u.username &&
        !u.password &&
        !value.includes("?") &&
        !value.includes("#") &&
        size(value) <= 2048
      );
    } catch {
      return false;
    }
  }
  const valid = $derived(
    !!disposition &&
      !!reason.trim() &&
      size(reason.trim()) <= 4096 &&
      refs.length >= 1 &&
      refs.length <= 20 &&
      refs.every(
        (r) =>
          !!r.label.trim() &&
          size(r.label.trim()) <= 512 &&
          validUrl(r.uri.trim()),
      ) &&
      (!occurred ||
        (Number.isFinite(Date.parse(occurred)) &&
          Date.parse(occurred) <= Date.now())),
  );
  async function submit(e: Event) {
    e.preventDefault();
    if (busy || !current || !confirmed || !valid) return;
    busy = true;
    error = "";
    try {
      const { title: _, ...input } = target;
      const body = {
        ...input,
        disposition,
        reason: reason.trim(),
        evidence_refs: refs.map((r) => ({
          label: r.label.trim(),
          uri: r.uri.trim(),
          sha256: null,
        })),
        ...(occurred ? { occurred_at: new Date(occurred).toISOString() } : {}),
      };
      const signature = JSON.stringify(body);
      if (signature !== previous) {
        key = freshKey("external-close");
        previous = signature;
      }
      await desk.manage("business", {
        action: "requirementCloseExternal",
        input: { ...body, idempotency_key: key },
      });
      feedback.toast("外部结案事实已记录；等待实时状态刷新。");
      onSuccess();
    } catch (e) {
      error = e instanceof Error ? e.message : "外部结案失败，请核实实时状态。";
    } finally {
      busy = false;
    }
  }
</script>

<Modal title="外部结案" onClose={() => !busy && onClose()}>
  <form id="cp-external-close" onsubmit={submit} style="display:grid;gap:12px;">
    <div class="callout warn">
      仅记录真实外部事实，不生成平台开发、Review、Test
      或交付成功记录。尚未执行的当前 READY
      计划将取消；历史运行、证据和版本保留，不删除数据。
    </div>
    <div class="small muted">{target.title} · v{target.expected_version}</div>
    <div class="field">
      <label for="cp-close-disposition">结案类型（必选）</label><select
        id="cp-close-disposition"
        class="inp"
        bind:value={disposition}
        disabled={busy || !current}
        ><option value="">请选择</option><option value="EXTERNAL_COMPLETED"
          >外部完成</option
        ><option value="SUPERSEDED">已被替代</option></select
      >
    </div>
    <div class="field">
      <label for="cp-close-reason">真实结案原因</label><textarea
        class="inp"
        id="cp-close-reason"
        rows="3"
        maxlength="4096"
        required
        bind:value={reason}
        disabled={busy || !current}
      ></textarea>
    </div>
    <div class="field">
      <label for="cp-close-time">实际发生时间（可选，当前时区）</label><input
        type="datetime-local"
        class="inp"
        id="cp-close-time"
        bind:value={occurred}
        disabled={busy || !current}
      />
      <p class="small muted">
        时间不确定时留空，不编造历史时间。系统独立记录结案时间。
      </p>
    </div>
    <div class="sec-t">
      外部证据指针（1–20 条 HTTPS 链接，不含账号凭据、查询参数或片段）
    </div>
    {#each refs as ref, i (ref.id)}
      <div class="panel">
        <div class="pb" style="display:grid;gap:8px;">
          <div class="field">
            <label for={`cp-close-label-${i}`}>证据 {i + 1} 名称</label><input
              class="inp"
              id={`cp-close-label-${i}`}
              bind:value={ref.label}
              required
              maxlength="512"
              disabled={busy || !current}
            />
          </div>
          <div class="field">
            <label for={`cp-close-url-${i}`}>证据 {i + 1} HTTPS 地址</label
            ><input
              class="inp"
              type="url"
              id={`cp-close-url-${i}`}
              bind:value={ref.uri}
              required
              maxlength="2048"
              disabled={busy || !current}
            />
          </div>
          <button
            type="button"
            class="btn ghost sm"
            disabled={refs.length === 1 || busy || !current}
            onclick={() => (refs = refs.filter((r) => r.id !== ref.id))}
            >移除此证据</button
          >
        </div>
      </div>
    {/each}
    <button
      class="btn sm"
      type="button"
      disabled={refs.length >= 20 || busy || !current}
      onclick={() =>
        (refs = [...refs, { id: crypto.randomUUID(), label: "", uri: "" }])}
      >添加证据链接</button
    >
    <label class="chk"
      ><input
        type="checkbox"
        bind:checked={confirmed}
        disabled={busy || !current}
      /> 我确认上述外部事实真实，且不将其冒充平台验收或交付结果。</label
    >
    {#if !current}<div class="callout warn">
        当前版本、运行状态或权限已改变，请关闭并重新检查。
      </div>{/if}
    {#if error}<div class="callout bad" role="alert">{error}</div>{/if}
  </form>
  {#snippet footer()}
    <button class="btn" type="button" disabled={busy} onclick={onClose}
      >取消</button
    >
    <button
      class="btn pri"
      type="submit"
      form="cp-external-close"
      disabled={busy || !current || !valid || !confirmed}
      >{busy ? "记录中…" : "确认外部结案"}</button
    >
  {/snippet}
</Modal>
