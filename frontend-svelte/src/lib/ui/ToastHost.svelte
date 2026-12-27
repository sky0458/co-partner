<script lang="ts">
  import { feedback } from "$lib/toasts.svelte";
</script>

{#if feedback.toasts.length > 0}
  <div class="toasts" role="status" aria-live="polite">
    {#each feedback.toasts as t (t.id)}
      <div class="toast" class:err={t.tone === "error"}>
        <span>{t.message}</span>
        {#if t.undo}
          <button
            type="button"
            onclick={async () => {
              const fn = t.undo;
              feedback.dismiss(t.id);
              try {
                await fn?.();
              } catch (e) {
                feedback.toast(
                  e instanceof Error ? e.message : "撤销操作失败",
                  { tone: "error" },
                );
              }
            }}
          >
            撤销
          </button>
        {/if}
      </div>
    {/each}
  </div>
{/if}
