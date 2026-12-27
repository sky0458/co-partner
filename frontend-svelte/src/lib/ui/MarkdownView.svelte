<script lang="ts">
  import { parseMarkdownBlocks, splitInlineCode } from "$lib/labels";

  let { text = "" }: { text?: string } = $props();
  const blocks = $derived(parseMarkdownBlocks(text));
</script>

<div class="md">
  {#if blocks.length === 0}
    <p class="faint">暂无正文内容。</p>
  {:else}
    {#each blocks as block, i (i)}
      {#if block.kind === "h3"}
        <h3>{block.text}</h3>
      {:else if block.kind === "pre"}
        <pre>{block.text}</pre>
      {:else if block.kind === "ul"}
        <ul>
          {#each block.items as item, j (j)}
            <li>
              {#each splitInlineCode(item) as seg, k (k)}
                {#if seg.code}<code>{seg.text}</code>{:else}{seg.text}{/if}
              {/each}
            </li>
          {/each}
        </ul>
      {:else}
        <p>
          {#each splitInlineCode(block.text) as seg, k (k)}
            {#if seg.code}<code>{seg.text}</code>{:else}{seg.text}{/if}
          {/each}
        </p>
      {/if}
    {/each}
  {/if}
</div>
