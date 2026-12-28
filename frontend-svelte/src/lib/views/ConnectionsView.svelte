<script lang="ts">
  import {
    initial,
    type LiveDesk,
    type Query,
    type Row,
    type View,
  } from "$lib/live";
  import {
    CAPABILITY_PRESETS,
    ENGINE_PRESETS,
    ROLE_TEMPLATES,
    colorFor,
    exactTime,
    freshKey,
    relativeTime,
  } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Modal from "$lib/ui/Modal.svelte";

  let {
    desk,
    executors,
    projects,
    selectedAgentId,
    isAdmin,
    wizardOpen = false,
    onSelectAgent,
    onOpenWizard,
    onCloseWizard,
    onOpenProjectMembers,
  }: {
    desk: LiveDesk;
    executors: Row[];
    projects: Row[];
    selectedAgentId: string | null;
    isAdmin: boolean;
    wizardOpen?: boolean;
    onSelectAgent: (agentId: string) => void;
    onOpenWizard: () => void;
    onCloseWizard: () => void;
    onOpenProjectMembers: (projectId: string) => void;
  } = $props();

  const clientsQuery: Query = { topic: "manageClients", limit: 100 };
  const keysQuery: Query = { topic: "manageKeys", limit: 100 };
  let clientsView = $state<View>(initial());
  let keysView = $state<View>(initial());
  let invitesView = $state<View>(initial());

  // Create executor modal
  let createExecOpen = $state(false);
  let newExecName = $state("");
  let newExecEngine = $state("claude-code");
  let newExecModel = $state("");
  let newExecCaps = $state<string[]>(["develop"]);
  let newExecProject = $state("");
  let newExecRoleTpl = $state("dev");

  // Profile edit state
  let renameOpen = $state(false);
  let renameVal = $state("");
  let profileEngine = $state("");
  let profileModel = $state("");
  let profileCaps = $state<string[]>([]);
  let profileNewCap = $state("");
  let profileHydratedId = $state("");

  // Client invitation wizard state
  let wizStep = $state<1 | 2 | 3>(1);
  let wizActorId = $state("");
  let wizReadOnly = $state(false);
  let wizResult = $state<{
    id: string;
    invitation_url: string;
    expires_sec: number;
  } | null>(null);

  // Key issue / rotate modal
  let keyModal = $state<
    | { mode: "create"; clientId: string; clientLabel: string }
    | {
        mode: "rotate";
        clientId: string;
        clientLabel: string;
        keyId: string;
        oldLabel: string;
      }
    | null
  >(null);
  let keyLabel = $state("");
  let keyTtlDays = $state<number>(90);
  let keyGraceSec = $state<number>(3600);
  let secretReceipt = $state<{
    title: string;
    value: string;
    hint: string;
  } | null>(null);

  let busy = $state(false);

  $effect(() => {
    if (!isAdmin) return;
    const u1 = desk.observe(clientsQuery, (v) => {
      clientsView = v;
    });
    const u2 = desk.observe(keysQuery, (v) => {
      keysView = v;
    });
    const u3 = desk.observe(
      { topic: "manageClientInvitations", limit: 100 },
      (v) => {
        invitesView = v;
      },
    );
    return () => {
      u1();
      u2();
      u3();
    };
  });

  const activeAgentId = $derived(selectedAgentId || executors[0]?.id || null);
  const activeAgent = $derived(
    executors.find((e) => e.id === activeAgentId) ?? null,
  );

  $effect(() => {
    const ag = activeAgent;
    if (!ag) return;
    const sig = `${ag.id}:${ag.profileRevision ?? ""}:${ag.engine ?? ""}:${ag.model ?? ""}`;
    if (profileHydratedId !== sig) {
      profileEngine = ag.engine ?? "";
      profileModel = ag.model ?? "";
      profileCaps = Array.isArray(ag.capabilities) ? [...ag.capabilities] : [];
      profileHydratedId = sig;
    }
  });

  $effect(() => {
    if (wizardOpen) {
      wizStep = 1;
      wizActorId =
        activeAgent && Boolean(activeAgent.enabled)
          ? activeAgent.id
          : (executors.find((e) => Boolean(e.enabled))?.id ?? "");
      wizReadOnly = false;
      wizResult = null;
      busy = false;
    }
  });

  const agentClients = $derived(
    clientsView.rows.filter((c) => c.actor === activeAgentId),
  );
  const agentKeys = $derived(
    keysView.rows.filter((k) => k.actorId === activeAgentId),
  );
  const agentInvites = $derived(
    invitesView.rows.filter((i) => i.actor === activeAgentId),
  );

  function keyCountFor(agentId: string) {
    return keysView.rows.filter(
      (k) =>
        k.actorId === agentId &&
        !k.revoked &&
        Boolean(k.clientEnabled) &&
        (!k.expires || k.expires * 1000 > Date.now()),
    ).length;
  }

  async function copyText(val: string, label = "已复制") {
    try {
      await navigator.clipboard.writeText(val);
      feedback.toast(label);
    } catch {
      feedback.toast("无法访问剪贴板，请手动复制", { tone: "error" });
    }
  }

  async function submitCreateExecutor(e: Event) {
    e.preventDefault();
    if (!newExecName.trim() || busy) return;
    busy = true;
    try {
      const created = await desk.manage("identity", {
        operation_id: crypto.randomUUID(),
        command: { action: "createExecutor", display: newExecName.trim() },
      });
      const id = created?.id;
      if (id && newExecEngine.trim()) {
        await desk.manage("business", {
          action: "executorRegister",
          input: {
            principal_id: id,
            idempotency_key: freshKey("exec-reg"),
            engine: newExecEngine.trim(),
            model_label: newExecModel.trim() || null,
            capabilities: newExecCaps,
            enabled: true,
            expected_revision: null,
            reason: "创建代理时初始化引擎档案",
          },
        });
      }
      if (id && newExecProject) {
        const proj = projects.find((p) => p.id === newExecProject);
        const tpl = ROLE_TEMPLATES.find((t) => t.key === newExecRoleTpl);
        if (proj && tpl) {
          await desk.manage("business", {
            action: "memberSet",
            input: {
              project_id: proj.id,
              idempotency_key: freshKey("exec-mem"),
              expected_revision: String(proj.revision),
              principal_id: id,
              roles: [...tpl.roles],
              enabled: true,
              reason: "创建代理时授权初始项目角色",
            },
          });
        }
      }
      createExecOpen = false;
      newExecName = "";
      newExecModel = "";
      feedback.toast("代理已创建");
      if (id) onSelectAgent(id);
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "创建代理失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function saveProfile(e: Event) {
    e.preventDefault();
    if (!activeAgent || !profileEngine.trim() || busy) return;
    busy = true;
    try {
      await desk.manage("business", {
        action: "executorRegister",
        input: {
          principal_id: activeAgent.id,
          idempotency_key: freshKey("exec-prof"),
          engine: profileEngine.trim(),
          model_label: profileModel.trim() || null,
          capabilities: profileCaps,
          enabled: true,
          expected_revision: activeAgent.profileRevision
            ? String(activeAgent.profileRevision)
            : null,
          reason: "通过工作台更新代理引擎与能力档案",
        },
      });
      feedback.toast("代理档案已保存");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "保存档案失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function submitRename(e: Event) {
    e.preventDefault();
    if (!activeAgent || !renameVal.trim() || busy) return;
    busy = true;
    try {
      await desk.manage("identity", {
        operation_id: crypto.randomUUID(),
        command: {
          action: "rename",
          id: activeAgent.id,
          display: renameVal.trim(),
        },
      });
      renameOpen = false;
      feedback.toast("代理名称已更新");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "重命名失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  function disableExecutor() {
    if (!activeAgent) return;
    feedback.ask({
      title: `永久停用代理「${activeAgent.label}」`,
      body: "停用主体后该代理及其全部 MCP Access Key 将立即失效，且无法重新启用（保留历史审计记录）。",
      confirmLabel: "确认永久停用",
      danger: true,
      requireTyped: "DISABLE",
      onConfirm: async () => {
        await desk.manage("business", {
          action: "principalDisable",
          input: {
            principal_id: activeAgent.id,
            idempotency_key: freshKey("prin-dis"),
            reason: "通过连接与权限页永久停用代理",
          },
        });
        feedback.toast(`代理「${activeAgent.label}」已停用`);
      },
    });
  }

  async function generateInvite() {
    if (!wizActorId || busy) return;
    busy = true;
    try {
      const res = await desk.manage("identity", {
        operation_id: crypto.randomUUID(),
        command: {
          action: "inviteClient",
          actor_id: wizActorId,
          read_only: wizReadOnly,
        },
      });
      wizResult = res;
      wizStep = 3;
      feedback.toast("已生成 15 分钟一次性接入链接");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "生成邀请失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  function revokeInvitation(invId: string) {
    feedback.ask({
      title: "撤销未使用的接入邀请",
      body: "撤销后该一次性邀请链接将立即失效，无法再登记新客户端。",
      confirmLabel: "确认撤销",
      danger: true,
      onConfirm: async () => {
        await desk.manage("identity", {
          operation_id: crypto.randomUUID(),
          command: { action: "revokeClientInvitation", id: invId },
        });
        feedback.toast("邀请已撤销");
      },
    });
  }

  function disableClient(client: Row) {
    feedback.ask({
      title: `停用客户端「${client.label}」`,
      body: "停用后该客户端下所有 Access Key 将立即失效，无法再访问 MCP 接口。",
      confirmLabel: "确认停用",
      danger: true,
      onConfirm: async () => {
        await desk.manage("identity", {
          operation_id: crypto.randomUUID(),
          command: { action: "disableClient", id: client.id },
        });
        desk.refreshObservation(clientsQuery);
        desk.refreshObservation(keysQuery);
        feedback.toast(`客户端「${client.label}」已停用`);
      },
    });
  }

  function openCreateKey(client: Row) {
    keyModal = {
      mode: "create",
      clientId: client.id,
      clientLabel: client.label,
    };
    keyLabel = `${client.label} key`;
    keyTtlDays = 90;
    keyGraceSec = 0;
  }

  function openRotateKey(keyRow: Row) {
    keyModal = {
      mode: "rotate",
      clientId: keyRow.clientId,
      clientLabel: keyRow.clientLabel,
      keyId: keyRow.id,
      oldLabel: keyRow.label,
    };
    keyLabel = `${keyRow.label} (rotated)`;
    keyTtlDays = 90;
    keyGraceSec = 3600;
  }

  async function submitKeyModal(e: Event) {
    e.preventDefault();
    if (!keyModal || !keyLabel.trim() || busy) return;
    busy = true;
    const modal = keyModal;
    const graceSec = keyGraceSec;
    const expires_sec =
      keyTtlDays > 0
        ? Math.floor(Date.now() / 1000) + keyTtlDays * 86400
        : null;
    try {
      const cmd =
        modal.mode === "create"
          ? {
              action: "createKey",
              client_id: modal.clientId,
              label: keyLabel.trim(),
              expires_sec,
            }
          : {
              action: "rotateKey",
              client_id: modal.clientId,
              id: modal.keyId,
              label: keyLabel.trim(),
              expires_sec,
              grace_seconds: graceSec > 0 ? graceSec : null,
            };
      const res = await desk.manage("identity", {
        operation_id: crypto.randomUUID(),
        command: cmd,
      });
      const wasRotate = modal.mode === "rotate";
      const graceNote =
        wasRotate && graceSec > 0
          ? `旧密钥保留 ${Math.round(graceSec / 3600)} 小时宽限期后自动失效。`
          : wasRotate
            ? "旧密钥已立即吊销。"
            : "";
      keyModal = null;
      if (res?.access_key) {
        secretReceipt = {
          title: wasRotate
            ? "密钥已轮换 — 新 Access Key"
            : "已签发新 Access Key",
          value: res.access_key,
          hint: `密钥仅显示这一次，请立即配置到对应客户端的 Bearer Token 中。${graceNote}`,
        };
      }
      // Preserve the one-time receipt independent of WS delivery, then retire
      // stale capabilities in the same turn. Only the new snapshot is authoritative.
      desk.refreshObservation(keysQuery);
      feedback.toast(wasRotate ? "密钥已轮换" : "已签发新密钥");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "密钥操作失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  function revokeKey(k: Row) {
    feedback.ask({
      title: `废弃密钥「${k.label}」`,
      body: "废弃后使用此密钥的客户端将立即失去访问权限。",
      confirmLabel: "立即废弃",
      danger: true,
      onConfirm: async () => {
        await desk.manage("identity", {
          operation_id: crypto.randomUUID(),
          command: { action: "revokeKey", client_id: k.clientId, id: k.id },
        });
        desk.refreshObservation(keysQuery);
        feedback.toast("密钥已废弃");
      },
    });
  }

  function deleteKey(k: Row) {
    feedback.ask({
      title: `删除密钥记录「${k.label}」`,
      body: "将从数据库移除该密钥记录（审计事件仍保留）。",
      confirmLabel: "确认删除",
      danger: true,
      onConfirm: async () => {
        await desk.manage("identity", {
          operation_id: crypto.randomUUID(),
          command: { action: "deleteKey", client_id: k.clientId, id: k.id },
        });
        desk.refreshObservation(keysQuery);
        feedback.toast("密钥已删除");
      },
    });
  }

  function keyStatus(k: Row): { label: string; cls: string } {
    if (k.revoked) return { label: "已废弃", cls: "" };
    if (!Boolean(k.clientEnabled)) return { label: "客户端已停用", cls: "" };
    const nowSec = Date.now() / 1000;
    if (k.expires && k.expires <= nowSec)
      return { label: "已过期", cls: "bad" };
    if (Boolean(k.inGrace)) return { label: "宽限中", cls: "warn" };
    if (k.expires && k.expires - nowSec <= 7 * 86400)
      return { label: "即将过期", cls: "warn" };
    return { label: "有效", cls: "ok" };
  }
</script>

<div class="page-h">
  <div>
    <h1>连接与权限</h1>
    <p>
      以执行代理为中心，统一管理引擎档案、客户端接入邀请与 Access Key 生命周期。
    </p>
  </div>
  {#if isAdmin}
    <div class="acts">
      <button
        type="button"
        class="btn"
        onclick={() => {
          newExecName = "";
          newExecEngine = "claude-code";
          newExecModel = "";
          newExecCaps = ["develop"];
          newExecProject = projects[0]?.id ?? "";
          createExecOpen = true;
        }}
      >
        <Icon name="plus" size={14} /> 新建代理
      </button>
      <button type="button" class="btn pri" onclick={onOpenWizard}>
        <Icon name="plug" size={14} /> 接入新客户端
      </button>
    </div>
  {/if}
</div>

{#if !isAdmin}
  <div class="callout warn">
    <Icon name="alert" size={16} />
    <div class="grow">连接与密钥管理仅限管理员访问。</div>
  </div>
{:else if executors.length === 0}
  <div class="panel">
    <div class="empty" style="padding: 48px 16px;">
      <div style="font-weight: 600; color: var(--text);">暂无执行代理</div>
      <div class="small muted" style="margin-top:4px;">
        先创建一个执行代理，再为其生成一次性客户端接入邀请。
      </div>
      <button
        type="button"
        class="btn pri mt12"
        onclick={() => (createExecOpen = true)}
      >
        <Icon name="plus" size={14} /> 新建代理
      </button>
    </div>
  </div>
{:else}
  <div class="split">
    <!-- Left Rail: Executors -->
    <div class="panel">
      <div class="ph">
        <h3>执行代理</h3>
        <span class="bd">{executors.length}</span>
      </div>
      <div class="pb" style="padding:8px;">
        {#each executors as ag (ag.id)}
          <button
            type="button"
            class="list-i"
            class:on={ag.id === activeAgentId}
            onclick={() => onSelectAgent(ag.id)}
          >
            <span class="av" style="background:{colorFor(ag.id)};">
              {String(ag.label ?? "?")
                .slice(0, 1)
                .toUpperCase()}
            </span>
            <div style="flex:1; min-width:0;">
              <div
                style="font-weight:550; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
              >
                {ag.label}
              </div>
              <div class="s">
                {ag.engine ?? "未登记引擎"} · {keysView.state === "live"
                  ? keyCountFor(ag.id)
                  : "…"} 把有效密钥
              </div>
            </div>
            {#if !Boolean(ag.enabled)}
              <span class="bd">已停用</span>
            {:else if Number(ag.inflight ?? 0) > 0}
              <span class="bd info">{ag.inflight} 运行中</span>
            {/if}
          </button>
        {/each}
      </div>
    </div>

    <!-- Right Pane: Selected Executor Details -->
    {#if activeAgent}
      <div style="display:grid; gap:16px; min-width:0;">
        <!-- Identity & Engine Profile -->
        <div class="panel">
          <div class="ph">
            <span class="av" style="background:{colorFor(activeAgent.id)};">
              {String(activeAgent.label ?? "?")
                .slice(0, 1)
                .toUpperCase()}
            </span>
            <h3>{activeAgent.label}</h3>
            <span
              class="bd"
              class:ok={Boolean(activeAgent.enabled)}
              class:bad={!Boolean(activeAgent.enabled)}
            >
              {Boolean(activeAgent.enabled) ? "已启用" : "已永久停用"}
            </span>
            <div class="r">
              {#if Boolean(activeAgent.enabled)}
                <button
                  type="button"
                  class="btn sm"
                  onclick={() => {
                    renameVal = activeAgent.label ?? "";
                    renameOpen = true;
                  }}
                >
                  重命名
                </button>
                <button
                  type="button"
                  class="btn pri sm"
                  onclick={() => {
                    wizActorId = activeAgent.id;
                    onOpenWizard();
                  }}
                >
                  <Icon name="plug" size={12} /> 接入客户端
                </button>
              {/if}
            </div>
          </div>
          <div class="pb">
            <div class="small muted mono" style="margin-bottom:12px;">
              主体 UUID：{activeAgent.id}
            </div>
            {#if Boolean(activeAgent.enabled)}
              <form onsubmit={saveProfile}>
                <div class="grid2">
                  <div class="field">
                    <label for="cp-ag-eng"
                      >执行引擎 <code class="code-tag">engine</code></label
                    >
                    <input
                      id="cp-ag-eng"
                      class="inp mono"
                      bind:value={profileEngine}
                      list="cp-conn-engines"
                      placeholder="例如：claude-code / codex-cli"
                      required
                    />
                    <datalist id="cp-conn-engines">
                      {#each ENGINE_PRESETS as ep (ep)}
                        <option value={ep}></option>
                      {/each}
                    </datalist>
                  </div>
                  <div class="field">
                    <label for="cp-ag-model">模型标注（选填）</label>
                    <input
                      id="cp-ag-model"
                      class="inp mono"
                      bind:value={profileModel}
                      placeholder="例如：claude-sonnet-4"
                    />
                  </div>
                </div>
                <div class="field">
                  <label
                    >技术能力标签 <code class="code-tag">capabilities</code
                    ></label
                  >
                  <div>
                    {#each profileCaps as cap (cap)}
                      <span class="tag mono">
                        {cap}
                        <button
                          type="button"
                          onclick={() =>
                            (profileCaps = profileCaps.filter(
                              (c) => c !== cap,
                            ))}
                        >
                          ×
                        </button>
                      </span>
                    {/each}
                  </div>
                  <div class="row" style="gap:6px; margin-top:6px;">
                    <input
                      class="inp mono"
                      style="width:180px;"
                      bind:value={profileNewCap}
                      placeholder="添加能力标签"
                      list="cp-conn-caps"
                    />
                    <datalist id="cp-conn-caps">
                      {#each CAPABILITY_PRESETS as c (c)}
                        <option value={c}></option>
                      {/each}
                    </datalist>
                    <button
                      type="button"
                      class="btn sm"
                      onclick={() => {
                        const c = profileNewCap.trim();
                        if (c && !profileCaps.includes(c))
                          profileCaps = [...profileCaps, c];
                        profileNewCap = "";
                      }}
                    >
                      添加
                    </button>
                    <button
                      type="submit"
                      class="btn pri sm"
                      style="margin-left:auto;"
                      disabled={busy || !profileEngine.trim()}
                    >
                      保存档案
                    </button>
                  </div>
                </div>
              </form>
            {/if}

            <!-- Project Memberships -->
            <div style="border-top:1px solid var(--line); padding-top:12px;">
              <div class="small" style="font-weight:600; margin-bottom:6px;">
                已授权项目
              </div>
              {#if Array.isArray(activeAgent.projects) && activeAgent.projects.length > 0}
                <div class="row" style="gap:8px;">
                  {#each activeAgent.projects as mp (mp.projectId)}
                    <button
                      type="button"
                      class="btn sm"
                      onclick={() => onOpenProjectMembers(mp.projectId)}
                    >
                      <span>{mp.projectName}</span>
                      <span class="faint mono">
                        ({(mp.roles ?? []).join(", ")})
                      </span>
                    </button>
                  {/each}
                </div>
              {:else}
                <div class="small faint">
                  尚未加入任何项目，请前往「项目 → 成员与角色」为其授权。
                </div>
              {/if}
            </div>
          </div>
        </div>

        <!-- Clients & Access Keys -->
        <div class="panel">
          <div class="ph">
            <h3>已登记客户端与 Access Key</h3>
            <span class="bd"
              >{clientsView.state === "live" ? agentClients.length : "…"} 个客户端</span
            >
          </div>
          {#if clientsView.state !== "live" || keysView.state !== "live"}
            <!-- A committed key operation invalidates old capabilities. Do not
                 render false current status or actions while the new snapshot
                 is pending, including during reconnect. -->
            <div class="empty" role="status" data-testid="key-sync">
              {#if clientsView.state === "error" || keysView.state === "error"}
                密钥状态同步失败。
                <button
                  type="button"
                  class="btn sm"
                  onclick={() => desk.retryErrors()}
                >
                  重试
                </button>
              {:else if clientsView.state === "forbidden" || keysView.state === "forbidden"}
                无权查看客户端与密钥状态。
              {:else}
                正在同步客户端和密钥状态…
              {/if}
            </div>
          {:else if agentClients.length === 0}
            <div class="empty">
              该代理尚未登记任何 MCP
              客户端。点击「接入新客户端」生成一次性邀请链接。
            </div>
          {:else}
            <div class="pb" style="display:grid; gap:14px;">
              {#each agentClients as client (client.id)}
                {@const cKeys = agentKeys.filter(
                  (k) => k.clientId === client.id,
                )}
                <div
                  data-client-id={client.id}
                  style="border:1px solid var(--line); border-radius:9px; overflow:hidden;"
                >
                  <div
                    class="row"
                    style="padding:10px 14px; background:var(--panel-2); border-bottom:1px solid var(--line); justify-content:space-between;"
                  >
                    <div>
                      <strong>{client.label}</strong>
                      {#if client.version}
                        <code class="code-tag">v{client.version}</code>
                      {/if}
                      <span
                        class="bd"
                        class:brand={!Boolean(client.readOnly)}
                        style="margin-left:6px;"
                      >
                        {Boolean(client.readOnly) ? "仅只读" : "读写权限"}
                      </span>
                      {#if !Boolean(client.enabled)}
                        <span class="bd bad" style="margin-left:4px;"
                          >已停用</span
                        >
                      {/if}
                      <div class="small faint">
                        创建于 {exactTime(client.created, true)}
                        {#if client.lastUsed}
                          · 最近使用 {relativeTime(client.lastUsed, true)}
                        {/if}
                      </div>
                    </div>
                    {#if Boolean(client.enabled) && Boolean(activeAgent.enabled)}
                      <div class="row" style="gap:6px;">
                        <button
                          type="button"
                          class="btn sm"
                          onclick={() => openCreateKey(client)}
                        >
                          <Icon name="key" size={12} /> 签发密钥
                        </button>
                        <button
                          type="button"
                          class="btn danger sm"
                          onclick={() => disableClient(client)}
                        >
                          停用客户端
                        </button>
                      </div>
                    {/if}
                  </div>
                  {#if cKeys.length === 0}
                    <div class="empty" style="padding:14px;">
                      该客户端下暂无密钥。
                    </div>
                  {:else}
                    <table class="tb">
                      <thead>
                        <tr>
                          <th>密钥标签</th>
                          <th>状态</th>
                          <th>最近使用</th>
                          <th>到期时间</th>
                          <th style="text-align:right;">操作</th>
                        </tr>
                      </thead>
                      <tbody>
                        {#each cKeys as k (k.id)}
                          {@const st = keyStatus(k)}
                          {@const active =
                            !k.revoked &&
                            Boolean(k.clientEnabled) &&
                            (!k.expires || k.expires * 1000 > Date.now())}
                          <tr data-key-id={k.id}>
                            <td>
                              <div style="font-weight:500;">{k.label}</div>
                              <div class="small faint mono">
                                {String(k.id).slice(0, 8)}
                              </div>
                            </td>
                            <td>
                              <span class={`bd ${st.cls}`}>{st.label}</span>
                            </td>
                            <td class="small muted">
                              {k.lastUsed
                                ? relativeTime(k.lastUsed, true)
                                : "尚未使用"}
                            </td>
                            <td class="small muted">
                              {k.expires
                                ? exactTime(k.expires, true)
                                : "长期有效"}
                            </td>
                            <td style="text-align:right; white-space:nowrap;">
                              {#if active && Boolean(activeAgent.enabled)}
                                <button
                                  type="button"
                                  class="btn sm"
                                  onclick={() => openRotateKey(k)}
                                >
                                  轮换
                                </button>
                                <button
                                  type="button"
                                  class="btn danger sm"
                                  onclick={() => revokeKey(k)}
                                >
                                  废弃
                                </button>
                              {/if}
                              <button
                                type="button"
                                class="btn ghost sm"
                                onclick={() => deleteKey(k)}
                              >
                                删除
                              </button>
                            </td>
                          </tr>
                        {/each}
                      </tbody>
                    </table>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </div>

        <!-- Client Invitations -->
        {#if agentInvites.length > 0}
          <div class="panel">
            <div class="ph">
              <h3>客户端接入邀请记录</h3>
              <span class="bd">{agentInvites.length}</span>
            </div>
            <table class="tb">
              <thead>
                <tr>
                  <th>邀请 ID</th>
                  <th>权限上限</th>
                  <th>状态</th>
                  <th>到期时间</th>
                  <th style="text-align:right;">操作</th>
                </tr>
              </thead>
              <tbody>
                {#each agentInvites as inv (inv.id)}
                  {@const pending =
                    !inv.consumed &&
                    !inv.revoked &&
                    inv.expires * 1000 > Date.now()}
                  <tr>
                    <td class="mono">{String(inv.id).slice(0, 8)}</td>
                    <td>{Boolean(inv.readOnly) ? "仅只读" : "读写"}</td>
                    <td>
                      {#if inv.consumed}
                        <span class="bd ok">已登记</span>
                      {:else if inv.revoked}
                        <span class="bd">已撤销</span>
                      {:else if pending}
                        <span class="bd info">待使用</span>
                      {:else}
                        <span class="bd">已过期</span>
                      {/if}
                    </td>
                    <td class="small muted">{exactTime(inv.expires, true)}</td>
                    <td style="text-align:right;">
                      {#if pending}
                        <button
                          type="button"
                          class="btn danger sm"
                          onclick={() => revokeInvitation(inv.id)}
                        >
                          撤销
                        </button>
                      {:else}
                        <span class="small faint">—</span>
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}

        <!-- Danger zone: Disable principal -->
        {#if Boolean(activeAgent.enabled)}
          <div class="danger-zone">
            <div class="dz">
              <div style="flex:1;">
                <div style="font-weight:600; color:var(--bad);">
                  永久停用此代理
                </div>
                <div class="small muted">
                  停用后所有关联客户端与 Access Key
                  将立即失效，且该代理不可恢复。
                </div>
              </div>
              <button
                type="button"
                class="btn danger"
                onclick={disableExecutor}
              >
                永久停用代理
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<!-- Create Executor Modal -->
{#if createExecOpen}
  <Modal title="新建执行代理" onClose={() => !busy && (createExecOpen = false)}>
    <form id="cp-exec-create" onsubmit={submitCreateExecutor}>
      <div class="field">
        <label for="cp-ec-name">代理名称</label>
        <input
          id="cp-ec-name"
          class="inp"
          bind:value={newExecName}
          placeholder="例如：Claude Dev Agent"
          maxlength="200"
          required
        />
      </div>
      <div class="grid2">
        <div class="field">
          <label for="cp-ec-eng">执行引擎</label>
          <input
            id="cp-ec-eng"
            class="inp mono"
            bind:value={newExecEngine}
            list="cp-conn-engines"
            required
          />
        </div>
        <div class="field">
          <label for="cp-ec-mod">模型标注（选填）</label>
          <input
            id="cp-ec-mod"
            class="inp mono"
            bind:value={newExecModel}
            placeholder="例如：claude-sonnet-4"
          />
        </div>
      </div>
      {#if projects.length > 0}
        <div class="grid2">
          <div class="field mb0">
            <label for="cp-ec-proj">立即加入项目（选填）</label>
            <select id="cp-ec-proj" class="inp" bind:value={newExecProject}>
              <option value="">暂不加入项目</option>
              {#each projects as p (p.id)}
                <option value={p.id}>{p.label}</option>
              {/each}
            </select>
          </div>
          {#if newExecProject}
            <div class="field mb0">
              <label for="cp-ec-tpl">初始角色模板</label>
              <select id="cp-ec-tpl" class="inp" bind:value={newExecRoleTpl}>
                {#each ROLE_TEMPLATES as t (t.key)}
                  <option value={t.key}>{t.label}</option>
                {/each}
              </select>
            </div>
          {/if}
        </div>
      {/if}
    </form>
    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={busy}
        onclick={() => (createExecOpen = false)}
      >
        取消
      </button>
      <button
        type="submit"
        form="cp-exec-create"
        class="btn pri"
        disabled={busy || !newExecName.trim()}
      >
        {busy ? "创建中…" : "创建代理"}
      </button>
    {/snippet}
  </Modal>
{/if}

<!-- Rename Executor Modal -->
{#if renameOpen}
  <Modal title="重命名代理" onClose={() => !busy && (renameOpen = false)}>
    <form id="cp-exec-ren" onsubmit={submitRename}>
      <div class="field mb0">
        <label for="cp-er-name">新显示名称</label>
        <input
          id="cp-er-name"
          class="inp"
          bind:value={renameVal}
          maxlength="200"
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
        form="cp-exec-ren"
        class="btn pri"
        disabled={busy || !renameVal.trim()}
      >
        {busy ? "保存中…" : "确认修改"}
      </button>
    {/snippet}
  </Modal>
{/if}

<!-- 3-Step Client Onboarding Wizard -->
{#if wizardOpen}
  <Modal title="接入新 MCP 客户端" onClose={() => !busy && onCloseWizard()}>
    <div class="wiz">
      <div class:on={wizStep === 1} class:done={wizStep > 1}>1. 选择代理</div>
      <div class:on={wizStep === 2} class:done={wizStep > 2}>2. 权限上限</div>
      <div class:on={wizStep === 3}>3. 一次性邀请链接</div>
    </div>

    {#if wizStep === 1}
      <p class="desc">
        选择该客户端要代表的执行代理身份。实际可操作项目仍由项目成员角色控制。
      </p>
      <div class="field mb0">
        <label for="cp-wiz-actor">执行代理</label>
        <select id="cp-wiz-actor" class="inp" bind:value={wizActorId}>
          {#each executors.filter((e) => Boolean(e.enabled)) as ag (ag.id)}
            <option value={ag.id}>
              {ag.label}{ag.engine ? ` (${ag.engine})` : ""}
            </option>
          {/each}
        </select>
      </div>
    {:else if wizStep === 2}
      <p class="desc">
        为该客户端设置接入权限上限（不会超越代理在各项目中被授予的角色）。
      </p>
      <label class="choice" class:on={!wizReadOnly}>
        <input
          type="radio"
          name="cp-wiz-ro"
          checked={!wizReadOnly}
          onchange={() => (wizReadOnly = false)}
        />
        <div>
          <b>完整代理权限（可读写）</b>
          <span>允许按项目角色领取任务、上报证据、提交候选与审查</span>
        </div>
      </label>
      <label class="choice" class:on={wizReadOnly}>
        <input
          type="radio"
          name="cp-wiz-ro"
          checked={wizReadOnly}
          onchange={() => (wizReadOnly = true)}
        />
        <div>
          <b>仅只读观察（Read-Only）</b>
          <span>仅允许调用只读查询工具，禁止任何写操作与任务领取</span>
        </div>
      </label>
    {:else if wizStep === 3 && wizResult}
      <div class="callout warn">
        <Icon name="alert" size={16} />
        <div class="grow small">
          此邀请链接仅显示这一次，有效期 15 分钟（至 {exactTime(
            wizResult.expires_sec,
            true,
          )}），在目标客户端或浏览器打开 <code>/connect</code> 完成一次性登记即可获得
          Access Key。
        </div>
      </div>
      <div class="field mb0">
        <label>一次性接入链接</label>
        <div class="secret">
          <output data-testid="client-invitation-url"
            >{wizResult.invitation_url}</output
          >
          <button
            type="button"
            class="btn sm"
            onclick={() =>
              copyText(wizResult!.invitation_url, "已复制邀请链接")}
          >
            <Icon name="copy" size={12} /> 复制
          </button>
        </div>
      </div>
    {/if}

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onCloseWizard}>
        {wizStep === 3 ? "完成" : "取消"}
      </button>
      {#if wizStep === 1}
        <button
          type="button"
          class="btn pri"
          disabled={!wizActorId}
          onclick={() => (wizStep = 2)}
        >
          下一步
        </button>
      {:else if wizStep === 2}
        <button
          type="button"
          class="btn"
          disabled={busy}
          onclick={() => (wizStep = 1)}
        >
          上一步
        </button>
        <button
          type="button"
          class="btn pri"
          disabled={busy}
          onclick={generateInvite}
        >
          {busy ? "生成中…" : "生成一次性邀请链接"}
        </button>
      {/if}
    {/snippet}
  </Modal>
{/if}

<!-- Create / Rotate Key Modal -->
{#if keyModal}
  <Modal
    title={keyModal.mode === "rotate"
      ? `轮换密钥：${keyModal.oldLabel}`
      : `为「${keyModal.clientLabel}」签发新密钥`}
    onClose={() => !busy && (keyModal = null)}
  >
    <form id="cp-key-form" onsubmit={submitKeyModal}>
      <div class="field">
        <label for="cp-km-label">新密钥标签</label>
        <input
          id="cp-km-label"
          class="inp"
          bind:value={keyLabel}
          maxlength="96"
          required
        />
      </div>
      <div class="field">
        <label>新密钥有效期</label>
        <div class="seg">
          <button
            type="button"
            class:on={keyTtlDays === 30}
            onclick={() => (keyTtlDays = 30)}
          >
            30 天
          </button>
          <button
            type="button"
            class:on={keyTtlDays === 90}
            onclick={() => (keyTtlDays = 90)}
          >
            90 天
          </button>
          <button
            type="button"
            class:on={keyTtlDays === 365}
            onclick={() => (keyTtlDays = 365)}
          >
            1 年
          </button>
          <button
            type="button"
            class:on={keyTtlDays === 0}
            onclick={() => (keyTtlDays = 0)}
          >
            长期有效
          </button>
        </div>
      </div>

      {#if keyModal.mode === "rotate"}
        <div class="field mb0">
          <label>旧密钥平滑宽限期</label>
          <div class="seg">
            <button
              type="button"
              class:on={keyGraceSec === 0}
              onclick={() => (keyGraceSec = 0)}
            >
              立即失效
            </button>
            <button
              type="button"
              class:on={keyGraceSec === 3600}
              onclick={() => (keyGraceSec = 3600)}
            >
              保留 1 小时
            </button>
            <button
              type="button"
              class:on={keyGraceSec === 86400}
              onclick={() => (keyGraceSec = 86400)}
            >
              保留 24 小时
            </button>
          </div>
          <div class="hint">
            宽限期内旧密钥仍可完成正在进行的调用，到期后自动失效（期间也可随时手动废弃）。
          </div>
        </div>
      {/if}
    </form>

    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={busy}
        onclick={() => (keyModal = null)}
      >
        取消
      </button>
      <button
        type="submit"
        form="cp-key-form"
        class="btn pri"
        disabled={busy || !keyLabel.trim()}
      >
        {busy
          ? "签发中…"
          : keyModal?.mode === "rotate"
            ? "确认轮换"
            : "签发密钥"}
      </button>
    {/snippet}
  </Modal>
{/if}

<!-- One-Time Secret Receipt Modal -->
{#if secretReceipt}
  <Modal title={secretReceipt.title} onClose={() => (secretReceipt = null)}>
    <div class="callout warn">
      <Icon name="alert" size={16} />
      <div class="grow small">{secretReceipt.hint}</div>
    </div>
    <div class="field mb0">
      <label>Access Key（仅显示一次）</label>
      <div class="secret">
        <output data-testid="access-key-secret">{secretReceipt.value}</output>
        <button
          type="button"
          class="btn sm"
          onclick={() => copyText(secretReceipt!.value, "已复制 Access Key")}
        >
          <Icon name="copy" size={12} /> 复制
        </button>
      </div>
    </div>
    {#snippet footer()}
      <button
        type="button"
        class="btn pri"
        onclick={() => (secretReceipt = null)}
      >
        我已保存
      </button>
    {/snippet}
  </Modal>
{/if}
