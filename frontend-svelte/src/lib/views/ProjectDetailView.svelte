<script lang="ts">
  import { initial, type LiveDesk, type Row, type View } from "$lib/live";
  import { ROLE_INFO, ROLE_TEMPLATES, freshKey, shortSha } from "$lib/labels";
  import { router, type ProjectTab } from "$lib/router.svelte";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Modal from "$lib/ui/Modal.svelte";
  import ProjectPolicyEditor from "./ProjectPolicyEditor.svelte";
  import ProjectHistoryTab from "./ProjectHistoryTab.svelte";

  let {
    desk,
    projectId,
    tab,
    allProjects,
    trustedRepositories,
    executors,
    currentPrincipalId,
    isAdmin,
    onBack,
  }: {
    desk: LiveDesk;
    projectId: string;
    tab: ProjectTab;
    allProjects: Row[];
    trustedRepositories: string[];
    executors: Row[];
    currentPrincipalId: string;
    isAdmin: boolean;
    onBack: () => void;
  } = $props();

  let manageProject = $state<View>(initial());
  let projectFallback = $state<View>(initial());
  let members = $state<View>(initial());

  let renameOpen = $state(false);
  let renameVal = $state("");
  let busy = $state(false);

  let memberModal = $state<{
    mode: "add" | "edit";
    principalId: string;
    label: string;
    roles: string[];
  } | null>(null);
  let memberReason = $state("");

  let historyImportOpen = $state(false);

  $effect(() => {
    const pid = projectId;
    if (!pid) return;
    manageProject = initial();
    return desk.observe(
      { topic: "manageProject", project: pid, limit: 1 },
      (v) => {
        manageProject = v;
      },
    );
  });

  $effect(() => {
    const pid = projectId;
    if (!pid) return;
    projectFallback = initial();
    return desk.observe({ topic: "projects", project: pid, limit: 1 }, (v) => {
      projectFallback = v;
    });
  });

  $effect(() => {
    const pid = projectId;
    if (!pid || tab !== "members") return;
    members = initial();
    return desk.observe(
      { topic: "manageMembers", project: pid, limit: 100 },
      (v) => {
        members = v;
      },
    );
  });

  const isOwner = $derived(
    manageProject.state === "live" && manageProject.rows.length > 0,
  );
  const proj = $derived(
    manageProject.rows[0] ?? projectFallback.rows[0] ?? null,
  );
  const trustedHead = $derived(proj?.trustedHead ?? null);

  function setTab(next: ProjectTab) {
    router.navigate({ section: "projects", projectId, projectTab: next });
  }

  async function submitRename(e: Event) {
    e.preventDefault();
    if (!proj || !renameVal.trim() || busy) return;
    busy = true;
    try {
      await desk.manage("business", {
        action: "projectRename",
        input: {
          project_id: projectId,
          expected_revision: String(proj.revision),
          idempotency_key: freshKey("proj-ren"),
          name: renameVal.trim(),
        },
      });
      renameOpen = false;
      feedback.toast("项目名称已更新");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "重命名失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  function toggleProjectEnabled() {
    if (!proj || busy) return;
    const nextEnabled = !Boolean(proj.enabled);
    feedback.ask({
      title: nextEnabled ? "重新启用项目" : "停用项目",
      body: nextEnabled
        ? "启用后，代理可以继续领取该项目的待执行工作项。"
        : "停用后将暂停该项目的新任务派发（不会强行终止已在宿主机运行中的进程）。",
      confirmLabel: nextEnabled ? "确认启用" : "确认停用",
      danger: !nextEnabled,
      onConfirm: async () => {
        await desk.manage("business", {
          action: "projectEnabled",
          input: {
            project_id: projectId,
            expected_revision: String(proj.revision),
            idempotency_key: freshKey("proj-en"),
            enabled: nextEnabled,
            reason: nextEnabled ? "工作台重新启用项目" : "工作台停用项目",
          },
        });
        feedback.toast(nextEnabled ? "项目已启用" : "项目已停用");
      },
    });
  }

  function openAddMember() {
    const existingIds = new Set(members.rows.map((m) => m.id));
    const candidate = executors.find(
      (e) => Boolean(e.enabled) && !existingIds.has(e.id),
    );
    memberModal = {
      mode: "add",
      principalId: candidate?.id ?? "",
      label: candidate?.label ?? "",
      roles: ["DEVELOPER"],
    };
    memberReason = "";
  }

  function openEditMember(row: Row) {
    memberModal = {
      mode: "edit",
      principalId: row.id,
      label: row.label,
      roles: Array.isArray(row.roles) ? [...row.roles] : [],
    };
    memberReason = "";
  }

  function toggleRole(role: string) {
    if (!memberModal) return;
    memberModal.roles = memberModal.roles.includes(role)
      ? memberModal.roles.filter((r) => r !== role)
      : [...memberModal.roles, role];
  }

  async function saveMember(e: Event) {
    e.preventDefault();
    if (!memberModal || !proj || !memberModal.principalId || busy) return;
    if (memberModal.roles.length === 0) {
      feedback.toast("至少选择一个项目角色；如需移除成员请使用「移出项目」", {
        tone: "error",
      });
      return;
    }
    busy = true;
    try {
      await desk.manage("business", {
        action: "memberSet",
        input: {
          project_id: projectId,
          idempotency_key: freshKey("mem-set"),
          expected_revision: String(proj.revision),
          principal_id: memberModal.principalId,
          roles: memberModal.roles,
          enabled: true,
          reason: memberReason.trim() || "通过工作台调整项目成员角色",
        },
      });
      memberModal = null;
      feedback.toast("成员角色已更新");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "保存成员失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  function removeMember(row: Row) {
    if (!proj) return;
    feedback.ask({
      title: "移出项目成员",
      body: `将撤销「${row.label}」在此项目的全部角色权限，该代理将不再能访问或领取此项目任务。`,
      confirmLabel: "确认移出",
      danger: true,
      onConfirm: async () => {
        await desk.manage("business", {
          action: "memberSet",
          input: {
            project_id: projectId,
            idempotency_key: freshKey("mem-rm"),
            expected_revision: String(proj.revision),
            principal_id: row.id,
            roles: [],
            enabled: false,
            reason: "通过工作台移出项目成员",
          },
        });
        feedback.toast(`已移出 ${row.label}`);
      },
    });
  }
</script>

<div class="page-h">
  <div>
    <div class="row" style="gap:8px; margin-bottom:4px;">
      <button type="button" class="btn ghost sm" onclick={onBack}>
        <Icon name="arrowLeft" size={13} /> 返回项目列表
      </button>
      {#if proj}
        <code class="mono faint">{proj.slug}</code>
        <span
          class="bd"
          class:ok={Boolean(proj.enabled)}
          class:warn={!Boolean(proj.enabled)}
        >
          {Boolean(proj.enabled) ? "已启用" : "已停用"}
        </span>
      {/if}
    </div>
    <h1>{proj?.label ?? "加载项目…"}</h1>
  </div>
  {#if isOwner && proj}
    <div class="acts">
      <button
        type="button"
        class="btn"
        onclick={() => {
          renameVal = proj.label ?? "";
          renameOpen = true;
        }}
      >
        <Icon name="edit" size={14} /> 重命名
      </button>
    </div>
  {/if}
</div>

<div
  class="tabs"
  style="margin-bottom: 16px; border-bottom: 1px solid var(--line);"
>
  <button
    type="button"
    class:on={tab === "overview"}
    onclick={() => setTab("overview")}
  >
    概览
  </button>
  <button
    type="button"
    class:on={tab === "members"}
    onclick={() => setTab("members")}
  >
    成员与角色
  </button>
  <button
    type="button"
    class:on={tab === "policy"}
    onclick={() => setTab("policy")}
  >
    执行策略
  </button>
  <button
    type="button"
    class:on={tab === "history"}
    onclick={() => setTab("history")}
  >
    历史
  </button>
</div>

{#if tab === "overview"}
  {#if proj}
    <div style="display:grid; gap:16px; max-width:860px;">
      <div class="panel">
        <div class="ph"><h3>仓库与分支基线</h3></div>
        <div class="pb">
          <dl class="kv">
            <dt>项目 ID</dt>
            <dd class="mono">{proj.id}</dd>
            <dt>短标识</dt>
            <dd class="mono">{proj.slug}</dd>
            <dt>受信仓库</dt>
            <dd class="mono">{proj.repository}</dd>
            <dt>目标分支</dt>
            <dd class="mono">{proj.baseRef ?? proj.ref ?? "—"}</dd>
            <dt>当前分支 HEAD</dt>
            <dd>
              {#if trustedHead}
                <code class="mono">{shortSha(trustedHead.sha)}</code>
                <span class="muted" style="margin-left:6px;">
                  {trustedHead.subject}
                </span>
              {:else}
                <span class="faint">未获取到本地受信仓库 HEAD</span>
              {/if}
            </dd>
            <dt>策略版本</dt>
            <dd class="mono">v{proj.policyVersion}（修订 #{proj.revision}）</dd>
          </dl>
        </div>
      </div>

      {#if isOwner}
        <div class="panel">
          <div class="ph"><h3>项目状态控制</h3></div>
          <div class="pb row" style="justify-content:space-between;">
            <div>
              <div style="font-weight:600;">允许代理领取并执行该项目任务</div>
              <div class="small muted">
                停用项目后，所有代理无法新领取该项目的工作项；既有运行保持当前状态。
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="项目启用状态"
              aria-checked={Boolean(proj.enabled)}
              class="switch"
              class:on={Boolean(proj.enabled)}
              onclick={toggleProjectEnabled}
            ></button>
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <div class="panel"><div class="empty">正在载入项目概览…</div></div>
  {/if}
{:else if tab === "members"}
  {#if !isOwner && manageProject.state === "forbidden"}
    <div class="callout warn">
      <Icon name="alert" size={16} />
      <div class="grow">仅项目所有者（OWNER）可查看与管理成员角色。</div>
    </div>
  {:else}
    <div class="panel" style="max-width:920px;">
      <div class="ph">
        <h3>项目成员与代理角色</h3>
        <span class="bd">{members.rows.length} 名</span>
        <div class="r">
          {#if isOwner}
            <button type="button" class="btn pri sm" onclick={openAddMember}>
              <Icon name="plus" size={12} /> 添加代理成员
            </button>
          {/if}
        </div>
      </div>
      {#if members.state === "loading" && members.rows.length === 0}
        <div class="empty">正在读取成员列表…</div>
      {:else if members.rows.length === 0}
        <div class="empty">暂无成员。</div>
      {:else}
        <table class="tb">
          <thead>
            <tr>
              <th>成员</th>
              <th>类型</th>
              <th>角色权限</th>
              <th style="text-align:right;">操作</th>
            </tr>
          </thead>
          <tbody>
            {#each members.rows as m (m.id)}
              <tr>
                <td>
                  <div style="font-weight:550;">
                    {m.label}
                    {#if m.id === currentPrincipalId}
                      <span class="bd brand" style="margin-left:6px;">本人</span
                      >
                    {/if}
                  </div>
                  {#if m.engine}
                    <div class="small muted mono">
                      {m.engine}{m.model ? ` · ${m.model}` : ""}
                    </div>
                  {/if}
                </td>
                <td>
                  <span class="bd">
                    {m.kind === "HUMAN" ? "管理员" : "执行代理"}
                  </span>
                </td>
                <td>
                  {#each m.roles ?? [] as r (r)}
                    <span class="tag" title={ROLE_INFO[r]?.desc ?? r}>
                      {ROLE_INFO[r]?.label ?? r}
                      <code class="code-tag">{r}</code>
                    </span>
                  {/each}
                </td>
                <td style="text-align:right; white-space:nowrap;">
                  {#if isOwner}
                    <button
                      type="button"
                      class="btn sm"
                      onclick={() => openEditMember(m)}
                    >
                      调整角色
                    </button>
                    {#if m.id !== currentPrincipalId}
                      <button
                        type="button"
                        class="btn danger sm"
                        onclick={() => removeMember(m)}
                      >
                        移出
                      </button>
                    {/if}
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  {/if}
{:else if tab === "policy"}
  {#if isOwner && manageProject.rows[0]?.policy}
    <ProjectPolicyEditor
      {desk}
      {projectId}
      revision={manageProject.rows[0].revision}
      policyVersion={manageProject.rows[0].policyVersion}
      initialPolicy={manageProject.rows[0].policy}
    />
  {:else if manageProject.state === "forbidden"}
    <div class="callout warn">
      <Icon name="alert" size={16} />
      <div class="grow">仅项目所有者（OWNER）可查看并修改执行策略。</div>
    </div>
  {:else}
    <div class="panel"><div class="empty">正在读取项目策略…</div></div>
  {/if}
{:else}
  <ProjectHistoryTab
    {desk}
    {projectId}
    projectSlug={proj?.slug ?? ""}
    executableProjects={allProjects}
    {trustedRepositories}
    ownerPrincipalId={currentPrincipalId}
    {isAdmin}
    importOpen={historyImportOpen}
    onOpenImport={() => (historyImportOpen = true)}
    onCloseImport={() => (historyImportOpen = false)}
  />
{/if}

{#if renameOpen}
  <Modal title="重命名项目" onClose={() => !busy && (renameOpen = false)}>
    <form id="cp-proj-ren" onsubmit={submitRename}>
      <div class="field mb0">
        <label for="cp-pr-val">新项目名称</label>
        <input
          id="cp-pr-val"
          class="inp"
          bind:value={renameVal}
          maxlength="1024"
          required
        />
      </div>
    </form>
    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={busy}
        onclick={() => (renameOpen = false)}
      >
        取消
      </button>
      <button
        type="submit"
        form="cp-proj-ren"
        class="btn pri"
        disabled={busy || !renameVal.trim()}
      >
        {busy ? "保存中…" : "确认修改"}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if memberModal}
  <Modal
    title={memberModal.mode === "add"
      ? "添加代理成员"
      : `调整角色：${memberModal.label}`}
    wide
    onClose={() => !busy && (memberModal = null)}
  >
    <form id="cp-mem-form" onsubmit={saveMember}>
      {#if memberModal.mode === "add"}
        <div class="field">
          <label for="cp-mem-pick">选择代理</label>
          <select
            id="cp-mem-pick"
            class="inp"
            bind:value={memberModal.principalId}
            required
          >
            <option value="">请选择一个已启用的代理…</option>
            {#each executors.filter((e) => Boolean(e.enabled)) as e (e.id)}
              <option value={e.id}>
                {e.label}{e.engine ? ` (${e.engine})` : ""}
              </option>
            {/each}
          </select>
        </div>
      {/if}

      <div class="field">
        <label>常用角色模板（一键填入）</label>
        <div class="row" style="gap:6px;">
          {#each ROLE_TEMPLATES as tpl (tpl.key)}
            <button
              type="button"
              class="btn sm"
              onclick={() => {
                if (memberModal) memberModal.roles = [...tpl.roles];
              }}
            >
              {tpl.label}
            </button>
          {/each}
        </div>
      </div>

      <div class="field">
        <label>高级：具体项目角色</label>
        <div class="roles">
          {#each Object.entries(ROLE_INFO) as [code, info] (code)}
            {@const checked = memberModal.roles.includes(code)}
            <button
              type="button"
              class="role"
              class:on={checked}
              onclick={() => toggleRole(code)}
            >
              <input type="checkbox" {checked} tabindex="-1" />
              <div>
                <b>{info.label} <code class="code-tag">{code}</code></b>
                <span>{info.desc}</span>
              </div>
            </button>
          {/each}
        </div>
      </div>

      <div class="field mb0">
        <label for="cp-mem-reason">变更说明（选填）</label>
        <input
          id="cp-mem-reason"
          class="inp"
          bind:value={memberReason}
          placeholder="例如：授权该代理负责此项目的代码开发与验证"
        />
      </div>
    </form>

    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={busy}
        onclick={() => (memberModal = null)}
      >
        取消
      </button>
      <button
        type="submit"
        form="cp-mem-form"
        class="btn pri"
        disabled={busy ||
          !memberModal?.principalId ||
          memberModal.roles.length === 0}
      >
        {busy ? "保存中…" : "保存成员权限"}
      </button>
    {/snippet}
  </Modal>
{/if}
