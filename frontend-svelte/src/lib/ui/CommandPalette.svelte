<script lang="ts">
  import type { Row } from "$lib/live";
  import { REQ_STATUS_LABEL } from "$lib/labels";
  import Icon from "./Icon.svelte";

  let {
    open,
    projects,
    executors,
    requirements,
    isAdmin,
    onClose,
    onOpenRequirement,
    onOpenProject,
    onOpenExecutor,
    onNewRequirement,
    onNewProject,
    onNewClient,
    onToggleTheme,
  }: {
    open: boolean;
    projects: Row[];
    executors: Row[];
    requirements: Row[];
    isAdmin: boolean;
    onClose: () => void;
    onOpenRequirement: (projectId: string, reqId: string) => void;
    onOpenProject: (projectId: string) => void;
    onOpenExecutor: (agentId: string) => void;
    onNewRequirement: () => void;
    onNewProject: () => void;
    onNewClient: () => void;
    onToggleTheme: () => void;
  } = $props();

  let query = $state("");
  let inputEl = $state<HTMLInputElement>();

  $effect(() => {
    if (open) {
      query = "";
      queueMicrotask(() => inputEl?.focus());
    }
  });

  const q = $derived(query.trim().toLowerCase());

  const matchedReqs = $derived(
    requirements
      .filter(
        (r) =>
          !q ||
          String(r.title ?? "")
            .toLowerCase()
            .includes(q) ||
          String(r.project ?? "")
            .toLowerCase()
            .includes(q) ||
          String(r.id ?? "")
            .toLowerCase()
            .includes(q),
      )
      .slice(0, 8),
  );

  const matchedProjects = $derived(
    projects
      .filter(
        (p) =>
          !q ||
          String(p.label ?? "")
            .toLowerCase()
            .includes(q) ||
          String(p.slug ?? "")
            .toLowerCase()
            .includes(q),
      )
      .slice(0, 6),
  );

  const matchedExecutors = $derived(
    executors
      .filter(
        (a) =>
          !q ||
          String(a.label ?? "")
            .toLowerCase()
            .includes(q) ||
          String(a.engine ?? "")
            .toLowerCase()
            .includes(q),
      )
      .slice(0, 6),
  );

  function run(fn: () => void) {
    onClose();
    fn();
  }
</script>

{#if open}
  <div
    class="modal-wrap"
    role="presentation"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
  >
    <div
      class="modal"
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label="快捷跳转与操作"
      onkeydown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <input
        bind:this={inputEl}
        class="cmd-inp"
        bind:value={query}
        placeholder="搜索需求、项目、代理，或执行快捷操作…"
      />
      <div class="cmd-list">
        <div class="cmd-g">快捷操作</div>
        <button
          type="button"
          class="cmd-i"
          onclick={() => run(onNewRequirement)}
        >
          <Icon name="plus" size={14} />
          <span>新建需求</span>
          <span class="r">需求</span>
        </button>
        {#if isAdmin}
          <button type="button" class="cmd-i" onclick={() => run(onNewProject)}>
            <Icon name="folder" size={14} />
            <span>新建项目</span>
            <span class="r">项目</span>
          </button>
          <button type="button" class="cmd-i" onclick={() => run(onNewClient)}>
            <Icon name="plug" size={14} />
            <span>接入新客户端（生成一次性邀请）</span>
            <span class="r">连接</span>
          </button>
        {/if}
        <button type="button" class="cmd-i" onclick={() => run(onToggleTheme)}>
          <Icon name="moon" size={14} />
          <span>切换亮 / 暗色主题</span>
          <span class="r">外观</span>
        </button>

        {#if matchedReqs.length > 0}
          <div class="cmd-g">需求</div>
          {#each matchedReqs as r (r.id)}
            <button
              type="button"
              class="cmd-i"
              onclick={() => run(() => onOpenRequirement(r.projectId, r.id))}
            >
              <Icon name="board" size={14} />
              <span
                style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;"
              >
                {r.title}
              </span>
              <span class="r">
                {r.project} · {REQ_STATUS_LABEL[r.status] ?? r.status}
              </span>
            </button>
          {/each}
        {/if}

        {#if matchedProjects.length > 0}
          <div class="cmd-g">项目</div>
          {#each matchedProjects as p (p.id)}
            <button
              type="button"
              class="cmd-i"
              onclick={() => run(() => onOpenProject(p.id))}
            >
              <Icon name="folder" size={14} />
              <span>{p.label}</span>
              <span class="r mono">{p.slug}</span>
            </button>
          {/each}
        {/if}

        {#if matchedExecutors.length > 0}
          <div class="cmd-g">代理</div>
          {#each matchedExecutors as a (a.id)}
            <button
              type="button"
              class="cmd-i"
              onclick={() => run(() => onOpenExecutor(a.id))}
            >
              <Icon name="plug" size={14} />
              <span>{a.label}</span>
              <span class="r mono">{a.engine ?? "未登记引擎"}</span>
            </button>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}
