<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    title,
    wide = false,
    onClose,
    children,
    footer,
  }: {
    title: string;
    wide?: boolean;
    onClose: () => void;
    children: Snippet;
    footer?: Snippet;
  } = $props();

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onClose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div
  class="modal-wrap"
  role="presentation"
  onclick={(e) => {
    if (e.target === e.currentTarget) onClose();
  }}
>
  <div
    class="modal"
    class:wide
    role="dialog"
    aria-modal="true"
    aria-label={title}
  >
    <div class="mh">
      <h3>{title}</h3>
      <button
        type="button"
        class="btn ghost sm x"
        aria-label="关闭弹窗"
        onclick={onClose}
      >
        <Icon name="x" size={14} />
      </button>
    </div>
    <div class="mb">
      {@render children()}
    </div>
    {#if footer}
      <div class="mf">
        {@render footer()}
      </div>
    {/if}
  </div>
</div>
