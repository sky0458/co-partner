<script lang="ts">
  import { initial, type LiveDesk, type View } from "$lib/live";
  import { defaultPolicyPreset, freshKey } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Modal from "$lib/ui/Modal.svelte";
  import ProjectHistoryTab from "./ProjectHistoryTab.svelte";

  let {
    desk,
    projectsView,
    ownerPrincipalId,
    isAdmin,
    createOpen = false,
    onCloseCreate,
    onOpenCreate,
    onSelectProject,
  }: {
    desk: LiveDesk;
    projectsView: View;
    ownerPrincipalId: string;
    isAdmin: boolean;
    createOpen?: boolean;
    onCloseCreate: () => void;
    onOpenCreate: () => void;
    onSelectProject: (projectId: string) => void;
  } = $props();

  let subView = $state<"active" | "history">("active");
  let projectPage = $state(0);
  let pagedView = $state<View>(initial());
  let importOpen = $state(false);
  let name = $state("");
  let slug = $state("");
  let repoUrl = $state("");
  let targetRef = $state("refs/heads/main");
  let preset = $state<"strict" | "relaxed">("relaxed");
  let busy = $state(false);

  $effect(() => {
    if (projectPage === 0) {
      pagedView = initial();
      return;
    }
    return desk.observe(
      { topic: "projects", page: projectPage, limit: 100 },
      (v) => {
        pagedView = v;
      },
    );
  });

  const activeProjectsView = $derived(
    projectPage === 0 ? projectsView : pagedView,
  );
  const trustedRepos = $derived(projectsView.meta.trustedRepositories ?? []);

  $effect(() => {
    if (createOpen) {
      name = "";
      slug = "";
      repoUrl = trustedRepos[0] ?? "";
      targetRef = "refs/heads/main";
      preset = "relaxed";
      busy = false;
    }
  });

  function autoSlug(val: string) {
    if (!slug || slug === slugify(name)) {
      slug = slugify(val);
    }
    name = val;
  }

  function slugify(s: string) {
    return s
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 64);
  }

  async function submitCreate(e: Event) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    try {
      const res = await desk.manage("business", {
        action: "projectCreate",
        input: {
          idempotency_key: freshKey("proj-create"),
          slug: slug.trim(),
          name: name.trim(),
          repository_url: repoUrl.trim(),
          target_ref: targetRef.trim(),
          owner_principal_id: ownerPrincipalId,
          policy: defaultPolicyPreset(preset === "strict"),
        },
      });
      feedback.toast("项目已创建");
      onCloseCreate();
      const newId = res?.project?.id;
      if (newId) onSelectProject(newId);
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "创建项目失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }
</script>

<div class="page-h">
  <div>
    <h1>项目</h1>
    <p>管理受信 Git 仓库绑定、成员角色、执行门禁策略与历史记录。</p>
  </div>
  <div class="acts">
    <div class="seg" role="group" aria-label="项目目录视图">
      <button
        type="button"
        class:on={subView === "active"}
        onclick={() => (subView = "active")}
      >
        正式项目
      </button>
      <button
        type="button"
        class:on={subView === "history"}
        onclick={() => (subView = "history")}
      >
        历史归档
      </button>
    </div>
    {#if isAdmin}
      <button
        type="button"
        class="btn"
        onclick={() => {
          subView = "history";
          importOpen = true;
        }}
      >
        <Icon name="archive" size={14} /> 补录历史
      </button>
      <button type="button" class="btn pri" onclick={onOpenCreate}>
        <Icon name="plus" size={14} /> 新建项目
      </button>
    {/if}
  </div>
</div>

{#if subView === "history"}
  <ProjectHistoryTab
    {desk}
    projectId={null}
    executableProjects={projectsView.rows}
    trustedRepositories={trustedRepos}
    {ownerPrincipalId}
    {isAdmin}
    {importOpen}
    onOpenImport={() => (importOpen = true)}
    onCloseImport={() => (importOpen = false)}
  />
{:else if activeProjectsView.state === "loading" && activeProjectsView.rows.length === 0}
  <div class="panel"><div class="empty">正在读取项目列表…</div></div>
{:else if activeProjectsView.rows.length === 0}
  <div class="panel">
    <div class="empty" style="padding: 48px 16px;">
      <div style="font-weight: 600; color: var(--text);">暂无项目</div>
      <div class="small muted" style="margin-top: 4px;">
        创建一个绑定受信 Git 仓库的项目以开始派发需求。
      </div>
      {#if isAdmin}
        <button type="button" class="btn pri mt12" onclick={onOpenCreate}>
          <Icon name="plus" size={14} /> 新建项目
        </button>
      {/if}
    </div>
  </div>
{:else}
  <div class="pgrid">
    {#each activeProjectsView.rows as p (p.id)}
      <button type="button" class="pcard" onclick={() => onSelectProject(p.id)}>
        <div class="row" style="justify-content:space-between; gap:8px;">
          <strong style="font-size:15px;">{p.label}</strong>
          <span
            class="bd"
            class:ok={Boolean(p.enabled)}
            class:warn={!Boolean(p.enabled)}
          >
            {Boolean(p.enabled) ? "已启用" : "已停用"}
          </span>
        </div>
        <div
          class="small faint mono"
          style="margin-top:4px; overflow:hidden; text-overflow:ellipsis;"
        >
          {p.slug} · {p.ref ?? "refs/heads/..."}
        </div>
        <div
          class="small muted mono"
          style="margin-top:2px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
          title={p.repository}
        >
          {p.repository}
        </div>
        <div class="stat-row" style="flex-wrap:wrap;">
          <div><b>{p.requirements ?? 0}</b>需求</div>
          <div><b>{p.active ?? 0}</b>进行中</div>
          <div><b>{p.done ?? 0}</b>平台完成</div>
          <div><b>{p.externalCompleted ?? 0}</b>外部完成</div>
          <div><b>{p.superseded ?? 0}</b>已被替代</div>
          <div><b>{p.members ?? 0}</b>成员</div>
          {#if Number(p.inflight ?? 0) > 0}
            <div>
              <b style="color:var(--info);">{p.inflight}</b>执行中
            </div>
          {/if}
        </div>
      </button>
    {/each}
  </div>
  {#if (activeProjectsView.meta.total ?? 0) > 100}
    <div class="row mt16" style="justify-content:space-between;">
      <span class="small muted">
        共 {activeProjectsView.meta.total} 个项目 · 第 {projectPage + 1} 页
      </span>
      <div class="row" style="gap:6px;">
        <button
          type="button"
          class="btn sm"
          disabled={projectPage === 0}
          onclick={() => projectPage--}
        >
          上一页
        </button>
        <button
          type="button"
          class="btn sm"
          disabled={(projectPage + 1) * 100 >=
            (activeProjectsView.meta.total ?? 0)}
          onclick={() => projectPage++}
        >
          下一页
        </button>
      </div>
    </div>
  {/if}
{/if}

{#if createOpen}
  <Modal title="新建项目" onClose={() => !busy && onCloseCreate()}>
    <form id="cp-proj-create" onsubmit={submitCreate}>
      <div class="field">
        <label for="cp-pc-name">项目名称</label>
        <input
          id="cp-pc-name"
          class="inp"
          value={name}
          oninput={(e) => autoSlug(e.currentTarget.value)}
          placeholder="例如：Co-Partner 控制台"
          required
        />
      </div>
      <div class="field">
        <label for="cp-pc-slug">短标识（小写字母、数字、连字符）</label>
        <input
          id="cp-pc-slug"
          class="inp mono"
          bind:value={slug}
          pattern="[a-z0-9-]+"
          placeholder="例如：co-partner-web"
          required
        />
      </div>
      <div class="field">
        <label for="cp-pc-repo">受信 Git 仓库</label>
        {#if trustedRepos.length > 0}
          <select
            id="cp-pc-repo"
            class="inp mono"
            bind:value={repoUrl}
            required
          >
            {#each trustedRepos as r (r)}
              <option value={r}>{r}</option>
            {/each}
          </select>
        {:else}
          <input
            id="cp-pc-repo"
            class="inp mono"
            bind:value={repoUrl}
            placeholder="https://github.com/org/repo.git"
            required
          />
          <div class="hint">服务端需预先在受信仓库清单中配置该仓库。</div>
        {/if}
      </div>
      <div class="field">
        <label for="cp-pc-ref">目标基准分支</label>
        <input
          id="cp-pc-ref"
          class="inp mono"
          bind:value={targetRef}
          pattern="refs/heads/.+"
          placeholder="refs/heads/main"
          required
        />
      </div>
      <div class="field mb0">
        <label>初始执行门禁模板</label>
        <div class="seg">
          <button
            type="button"
            class:on={preset === "strict"}
            onclick={() => (preset = "strict")}
          >
            显式独立（2 人独立 Review + 独立 Test）
          </button>
          <button
            type="button"
            class:on={preset === "relaxed"}
            onclick={() => (preset = "relaxed")}
          >
            默认通用 Agent（Review 与 Test 可由同一代理完成）
          </button>
        </div>
        <div class="hint">
          默认顺序：开发 → Review → Test →
          交付。仍需真实审查、测试证据与交付授权。创建后可在「执行策略」配置独立性，且你本人自动成为项目所有者。
        </div>
      </div>
    </form>

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onCloseCreate}>
        取消
      </button>
      <button
        type="submit"
        form="cp-proj-create"
        class="btn pri"
        disabled={busy || !name.trim() || !slug.trim() || !repoUrl.trim()}
      >
        {busy ? "创建中…" : "创建项目"}
      </button>
    {/snippet}
  </Modal>
{/if}
