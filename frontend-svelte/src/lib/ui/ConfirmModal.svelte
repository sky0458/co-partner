<script lang="ts">
  import { feedback } from "$lib/toasts.svelte";
  import Modal from "./Modal.svelte";

  let typed = $state("");
  let busy = $state(false);

  const req = $derived(feedback.confirm);
  const canConfirm = $derived(
    !busy && (!req?.requireTyped || typed.trim() === req.requireTyped),
  );

  $effect(() => {
    // Reset input whenever a new confirmation request opens.
    if (req) {
      typed = "";
      busy = false;
    }
  });

  async function submit() {
    if (!req || !canConfirm) return;
    busy = true;
    try {
      await req.onConfirm();
      feedback.closeConfirm();
    } catch (e) {
      feedback.toast(e instanceof Error ? e.message : "操作失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }
</script>

{#if req}
  <Modal title={req.title} onClose={() => !busy && feedback.closeConfirm()}>
    <p class="desc" style="white-space: pre-wrap;">{req.body}</p>
    {#if req.requireTyped}
      <div class="field mb0">
        <label for="cp-confirm-typed">
          请输入 <code>{req.requireTyped}</code> 以确认此操作
        </label>
        <input
          id="cp-confirm-typed"
          class="inp"
          bind:value={typed}
          placeholder={req.requireTyped}
          disabled={busy}
        />
      </div>
    {/if}
    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={busy}
        onclick={() => feedback.closeConfirm()}
      >
        取消
      </button>
      <button
        type="button"
        class="btn"
        class:danger={req.danger}
        class:solid={req.danger}
        class:pri={!req.danger}
        disabled={!canConfirm}
        onclick={submit}
      >
        {busy ? "处理中…" : req.confirmLabel}
      </button>
    {/snippet}
  </Modal>
{/if}
