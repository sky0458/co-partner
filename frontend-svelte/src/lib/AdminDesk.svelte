<script lang="ts">
  import HistoryDesk from "./HistoryDesk.svelte";
  import PrincipalPicker from "./PrincipalPicker.svelte";
  import { tick } from "svelte";
  import { Button } from "flowbite-svelte";
  import {
    initial,
    type LiveDesk,
    type Row,
    type View,
    type Query,
  } from "$lib/live";
  let {
    desk,
    projects,
    sessionChanged,
  }: { desk: LiveDesk; projects: Row[]; sessionChanged: () => Promise<void> } =
    $props();
  type Tab =
    | "projects"
    | "members"
    | "requirements"
    | "users"
    | "invites"
    | "clients"
    | "keys"
    | "clientInvites"
    | "reconcile"
    | "decisions"
    | "sessions"
    | "history";
  let tab = $state<Tab>("projects"),
    page = $state(0),
    sessionSearch = $state(""),
    projectId = $state(""),
    me = $state<View>(initial()),
    projectData = $state<View>(initial()),
    list = $state<View>(initial()),
    detail = $state<View>(initial()),
    editing = $state(""),
    formLoaded = $state("");
  let busy = $state(false),
    notice = $state(""),
    secret = $state<{ label: string; value: string; client?: boolean } | null>(
      null,
    ),
    pending = $state<{
      kind: "identity" | "business";
      body: object;
      signature: string;
    } | null>(null);
  let slug = $state(""),
    projectName = $state(""),
    repo = $state(""),
    baseRef = $state("refs/heads/main"),
    ownerId = $state(""),
    policyText = $state("");
  const defaultPolicy = {
    allowed_engines: ["native", "human-review"],
    allowed_capabilities: ["develop", "validate", "review", "deliver"],
    allowed_paths: ["**"],
    max_parallel_executions: 3,
    max_attempts_per_phase: 8,
    max_failed_attempts_per_item: 10,
    lease: {
      default_seconds: 300,
      min_seconds: 60,
      max_seconds: 900,
      hard_deadline_seconds: 3600,
    },
    retry: {
      base_seconds: 10,
      max_seconds: 300,
      max_reconciliation_seconds: 1800,
    },
    validation: {
      required: [
        {
          check_key: "test",
          kind: "TEST",
          allowed_sources: ["trusted-validator"],
        },
      ],
    },
    review: {
      min_distinct_approvals: 1,
      blocking_severities: ["BLOCKER", "HIGH"],
      independent: true,
    },
    delivery: {
      allowed_modes: ["MANUAL_ACCEPT"],
      require_owner_authorization: true,
    },
    resource_policy: { require_isolated_worktree: true, exclusive_keys: [] },
  };
  let memberId = $state(""),
    roles = $state<string[]>(["READER"]);
  const allRoles = [
    "OWNER",
    "EDITOR",
    "DISPATCHER",
    "DEVELOPER",
    "VALIDATOR",
    "REVIEWER",
    "VERIFIER",
    "READER",
  ];
  let title = $state(""),
    body = $state(""),
    priority = $state(50),
    reqRepo = $state(""),
    reqRef = $state("refs/heads/main"),
    criteria = $state<{ id: string; text: string }[]>([]),
    references = $state<
      { label: string; uri: string; sha256: string | null }[]
    >([]),
    commit = $state("");
  let chosenUser = $state(""),
    humanLogin = $state(""),
    personDisplay = $state(""),
    inviteAdmin = $state(false),
    engine = $state("native"),
    model = $state(""),
    caps = $state("develop"),
    profileRevision = $state<string | null>(null),
    profileEnabled = $state(true);
  let clientActor = $state(""),
    rotatePassword = $state(""),
    readOnly = $state(true),
    keyName = $state(""),
    validity = $state("90"),
    forClient = $state("");
  // A confirmed command may arrive before the next WebSocket snapshot. Never
  // re-enable actions on the superseded public ID in this interval.
  let retiredKeys = $state<Record<string, "revoked" | "deleted">>({});
  const expiry = () =>
    validity === "never"
      ? null
      : Math.floor(Date.now() / 1000) + Number(validity) * 86400;
  const moment = (v: number | null) =>
    v ? new Date(v * 1000).toLocaleString() : "—";
  const labels: Record<Tab, string> = {
    history: "历史补录",
    sessions: "Web 会话",
    projects: "项目",
    members: "成员与角色",
    requirements: "需求",
    users: "用户与代理",
    invites: "邀请",
    clients: "接入客户端",
    clientInvites: "接入邀请",
    keys: "访问密钥",
    reconcile: "停止对账",
    decisions: "待决策",
  };
  const current = $derived(me.rows[0]),
    pr = $derived(projectData.rows[0]),
    selectedRequirement = $derived(detail.rows[0]);
  let admin = $derived(!!(me.state === "live" && current?.admin));
  const requirementRepositories = $derived(
    (list.meta.boundRepositories ?? pr?.boundRepositories ?? []) as string[],
  );
  const key = () => crypto.randomUUID();
  $effect(() => desk.observe({ topic: "manageMe", limit: 1 }, (v) => (me = v)));
  $effect(() => {
    const p = projectId;
    if (!p) {
      projectData = initial();
      return;
    }
    return desk.observe(
      { topic: "manageProject", project: p, limit: 1 },
      (v) => (projectData = v),
    );
  });
  $effect(() => {
    const p = projectId,
      t = tab,
      qpage = page;
    const topics: Partial<Record<Tab, Query["topic"]>> = {
      sessions: "webSessions",
      members: "manageMembers",
      requirements: "manageRequirements",
      users: "manageUsers",
      invites: "manageInvites",
      clients: "manageClients",
      keys: "manageKeys",
      clientInvites: "manageClientInvitations",
      reconcile: "manageReconcile",
      decisions: "manageDecisions",
    };
    const topic = topics[t];
    list = initial();
    if (
      !topic ||
      (["members", "requirements", "reconcile", "decisions"].includes(t) && !p)
    )
      return;
    return desk.observe(
      {
        topic,
        page: qpage,
        limit: 24,
        ...(t === "sessions" && sessionSearch.trim()
          ? { keyword: sessionSearch.trim() }
          : {}),
        ...(["members", "requirements", "reconcile", "decisions"].includes(t)
          ? { project: p }
          : {}),
      },
      (v) => (list = v),
    );
  });
  $effect(() => {
    const p = projectId,
      id = editing;
    detail = initial();
    if (!p || !id) return;
    return desk.observe(
      { topic: "manageRequirement", project: p, requirement: id, limit: 1 },
      (v) => (detail = v),
    );
  });
  $effect(() => {
    const v = detail.rows[0];
    if (detail.state === "live" && v && v.id !== formLoaded) {
      title = v.label;
      body = v.body;
      priority = v.priority;
      reqRepo = v.base?.repository_url ?? "";
      reqRef = v.base?.base_ref ?? "refs/heads/main";
      criteria = v.criteria.map((x: { id: string; text: string }) => ({
        ...x,
      }));
      references = v.references.map(
        (x: { label: string; uri: string; sha256: string | null }) => ({
          ...x,
        }),
      );
      formLoaded = v.id;
    }
  });
  function switchTab(t: Tab) {
    if (t === tab) return;
    // Clear the prior topic before Svelte renders the next branch: rows are
    // typed by topic and must never be interpreted using another schema.
    list = initial();
    detail = initial();
    rotatePassword = "";
    clientActor = "";
    forClient = "";
    keyName = "";
    tab = t;
    page = 0;
    notice = "";
    editing = "";
    formLoaded = "";
    secret = null;
    pending = null;
  }
  function chooseProject(p: string) {
    if (p === projectId) return;
    list = initial();
    projectData = initial();
    detail = initial();
    projectId = p;
    editing = "";
    formLoaded = "";
    page = 0;
    policyText = "";
    pending = null;
    notice = "";
  }
  function selectRequirement(row: Row) {
    editing = row.id;
    formLoaded = "";
    notice = "";
    commit = "";
  }
  function newRequirement() {
    editing = "";
    formLoaded = "";
    title = "";
    body = "";
    priority = 50;
    const defaultRepository = list.meta.defaultRepository ?? pr?.repository;
    reqRepo = requirementRepositories.includes(defaultRepository)
      ? defaultRepository
      : "";
    reqRef = list.meta.defaultBaseRef ?? pr?.baseRef ?? "refs/heads/main";
    criteria = [{ id: key(), text: "" }];
    references = [];
    commit = "";
  }
  function pickUser(row: Row) {
    chosenUser = row.id;
    personDisplay = row.label;
    engine = row.kind === "HUMAN" ? "human-review" : (row.engine ?? "native");
    model = row.model ?? "";
    caps =
      row.kind === "HUMAN"
        ? "review"
        : row.capabilities?.join(",") || "develop";
    profileRevision = row.profileRevision ?? null;
    profileEnabled = row.profileEnabled !== 0;
    notice = "";
  }
  function selectMember(row: Row) {
    memberId = row.id;
    roles = [...row.roles];
  }
  function toggleRole(role: string) {
    roles = roles.includes(role)
      ? roles.filter((x) => x !== role)
      : [...roles, role];
  }
  async function mutate(
    kind: "identity" | "business",
    action: string,
    input: Record<string, unknown>,
  ) {
    if (busy) return;
    busy = true;
    notice = "";
    secret = null;
    const signature = JSON.stringify({ kind, action, input });
    const envelope =
      kind === "identity"
        ? { operation_id: key(), command: { action, ...input } }
        : { action, input: { ...input, idempotency_key: key() } };
    if (!pending || pending.signature !== signature)
      pending = { kind, body: envelope, signature };
    try {
      const v = await desk.manage(kind, pending!.body);
      pending = null;
      if (
        kind === "identity" &&
        ["rotateKey", "revokeKey", "deleteKey"].includes(action) &&
        typeof input.id === "string"
      )
        retiredKeys = {
          ...retiredKeys,
          [input.id]: action === "deleteKey" ? "deleted" : "revoked",
        };
      notice = v.secretAlreadyShown
        ? "操作已完成。一次性秘密此前已显示，丢失时请撤销并重新登记。"
        : "操作已提交，以下列表通过实时连接回读。";
      if (v.invitation_code)
        secret = { label: "本人登记邀请（24小时）", value: v.invitation_code };
      if (v.access_key)
        secret = {
          label: "访问密钥 · 只显示一次",
          value: v.access_key,
          client: true,
        };
      if (v.invitation_url)
        secret = {
          label: "单次邀请链接 · 15 分钟内有效",
          value: v.invitation_url,
          client: true,
        };
      if (action === "projectCreate") chooseProject(v.project.id);
      if (action === "createExecutor") {
        chosenUser = v.id;
        personDisplay = "";
        profileRevision = null;
      }
      if (action === "requirementCreate") {
        editing = v.requirement.id;
        formLoaded = "";
      }
      if (action === "requirementUpdate") {
        formLoaded = "";
      }
      if (action === "requirementArchive") {
        editing = "";
        formLoaded = "";
      }
    } catch (e) {
      notice = e instanceof Error ? e.message : "操作失败";
    } finally {
      busy = false;
    }
  }
  async function copyClientSecret() {
    // The current one-time receipt is the only source. Never fetch it again,
    // store it, or write the clipboard without an explicit action.
    const receipt = secret;
    if (!receipt?.client) return;
    try {
      await navigator.clipboard.writeText(receipt.value);
      if (secret === receipt) notice = "已复制";
    } catch {
      if (secret === receipt)
        notice = "未能访问剪贴板，请手动复制当前仅本次显示的内容。";
    }
  }
  function business(action: string, input: Record<string, unknown>) {
    void mutate("business", action, input);
  }
  function identity(action: string, input: Record<string, unknown>) {
    void mutate("identity", action, input);
  }
  function confirmAction(message: string, fn: () => void) {
    if (window.confirm(message)) fn();
  }
  function policy() {
    try {
      return policyText ? JSON.parse(policyText) : defaultPolicy;
    } catch {
      notice = "策略 JSON 无效";
      return null;
    }
  }
  function createProject() {
    const p = policy();
    if (!p || !ownerId) {
      notice = "请选择真实项目所有者，检查策略。";
      return;
    }
    business("projectCreate", {
      slug,
      name: projectName,
      repository_url: repo,
      target_ref: baseRef,
      owner_principal_id: ownerId,
      policy: p,
    });
  }
  function saveRequirement() {
    if (
      !projectId ||
      !title.trim() ||
      !criteria.length ||
      criteria.some((x) => !x.text.trim())
    ) {
      notice = "请填写项目、标题及至少一个验收条件。";
      return;
    }
    const input = {
      project_id: projectId,
      title,
      body_markdown: body,
      priority,
      acceptance_criteria: criteria,
      references,
      ...(reqRepo
        ? { repository_base: { repository_url: reqRepo, base_ref: reqRef } }
        : {}),
    };
    if (editing) {
      if (!selectedRequirement || selectedRequirement.archived) return;
      business("requirementUpdate", {
        ...input,
        requirement_id: editing,
        expected_revision: selectedRequirement.revision,
        reason: "Web编辑需求",
      });
    } else business("requirementCreate", input);
  }
  const revisionInput = (row: Row) => ({
    project_id: projectId,
    expected_revision: row.revision,
  });
  function runControl(row: Row, action: string) {
    if (!row.runId) return;
    business(action, {
      project_id: projectId,
      run_id: row.runId,
      expected_revision: row.runRevision,
      reason: "Web生命周期管理",
    });
  }
  let reconciliationReason = $state(""),
    decisionReason = $state(""),
    decisionText = $state("");
  async function stopped(row: Row) {
    if (busy || !reconciliationReason.trim()) return;
    if (
      !window.confirm(
        "作为独立 OWNER，我已亲自核实该具体执行及其所有实际子进程已经停止。未知外部副作用绝不能这样对账。确认提交证据并对账？",
      )
    )
      return;
    busy = true;
    notice = "";
    try {
      const evidence = await desk.manage("business", {
        action: "evidenceAttest",
        input: {
          project_id: projectId,
          idempotency_key: key(),
          run_id: row.run,
          work_item_id: row.item,
          execution_id: row.id,
          candidate_epoch: row.candidateEpoch,
          candidate_sha: row.candidateSha ?? null,
          kind: "RECONCILIATION",
          source: "MANUAL_ATTEST",
          check_key: null,
          external_ref: null,
          uri: null,
          sha256: null,
          conclusion: "PASS",
          source_check_ref: "STOPPED",
          reason: reconciliationReason,
        },
      });
      await desk.manage("business", {
        action: "reconcile",
        input: {
          project_id: projectId,
          idempotency_key: key(),
          execution_id: row.id,
          outcome: "STOPPED",
          evidence_ids: [evidence.id],
          reason: reconciliationReason,
        },
      });
      reconciliationReason = "";
      notice = "独立对账已提交，等待实时回读。";
    } catch (e) {
      notice = e instanceof Error ? e.message : "停止对账失败，保留工作树";
    } finally {
      busy = false;
    }
  }
  function decide(row: Row, option: string | null) {
    if (!decisionReason.trim() || (!option && !decisionText.trim())) return;
    confirmAction("确认以本人身份提交决策？", () =>
      business("decisionResolve", {
        project_id: projectId,
        decision_id: row.id,
        expected_revision: row.revision,
        option_id: option,
        free_text: option ? null : decisionText,
        reason: decisionReason,
      }),
    );
  }
  const projectTabs: Tab[] = [
    "projects",
    "members",
    "requirements",
    "reconcile",
    "decisions",
  ];
  const globalTabs: Tab[] = [
    "users",
    "invites",
    "clients",
    "clientInvites",
    "keys",
    "history",
  ];
  let tabs = $derived([
    ...projectTabs,
    ...(admin ? globalTabs : []),
    "sessions",
  ] as Tab[]);
  function tabKey(e: KeyboardEvent, t: Tab) {
    const i = tabs.indexOf(t),
      target =
        e.key === "ArrowLeft"
          ? tabs[(i + tabs.length - 1) % tabs.length]
          : e.key === "ArrowRight"
            ? tabs[(i + 1) % tabs.length]
            : e.key === "Home"
              ? tabs[0]
              : e.key === "End"
                ? tabs.at(-1)
                : undefined;
    if (!target) return;
    e.preventDefault();
    switchTab(target);
    void tick().then(() =>
      document.getElementById("management-tab-" + target)?.focus(),
    );
  }
  async function revokeSession(row: Row) {
    if (
      busy ||
      !window.confirm(
        "撤销 " + row.label + " 的这个 Web 会话？撤销后需要重新登录。",
      )
    )
      return;
    busy = true;
    try {
      const out = await desk.web("revoke", { session_id: row.id });
      notice = "已撤销会话。";
      if (out.self_revoked) await sessionChanged();
    } catch (e) {
      notice = e instanceof Error ? e.message : "撤销未确认";
    } finally {
      busy = false;
    }
  }
  async function rotate() {
    if (
      busy ||
      !rotatePassword ||
      !window.confirm("轮换签名密钥会使全部 Web 会话失效，确认继续？")
    )
      return;
    const current = rotatePassword;
    rotatePassword = "";
    busy = true;
    try {
      await desk.web("rotate", { current_password: current });
      await sessionChanged();
    } catch (e) {
      notice = e instanceof Error ? e.message : "轮换未确认";
    } finally {
      busy = false;
    }
  }
</script>

<section class="admin-card admin-desk" aria-label="管理工作台">
  <div class="panelhead">
    <div>
      <h2>管理工作台</h2>
      <p>手动操作；所有生命周期变更保留历史与授权审计。</p>
    </div>
    {#if current}<span
        >{current.label} · {admin ? "全局管理员" : "普通授权人"}</span
      >{/if}
  </div>
  {#if me.state === "live"}
    <div role="tablist" class="management-tabs" aria-label="管理分类">
      {#each tabs as t (t)}<button
          type="button"
          id={"management-tab-" + t}
          role="tab"
          aria-selected={t === tab}
          aria-controls="management-content"
          tabindex={t === tab ? 0 : -1}
          onclick={() => switchTab(t)}
          onkeydown={(e) => tabKey(e, t)}>{labels[t]}</button
        >{/each}
    </div>
    <div
      role="tabpanel"
      id="management-content"
      aria-labelledby={"management-tab-" + tab}
    >
      {#if projectTabs.includes(tab)}
        <label
          >当前项目<select
            value={projectId}
            onchange={(e) => chooseProject(e.currentTarget.value)}
            ><option value="">选择有权限的项目</option
            >{#each projects as p}<option value={p.id}>{p.label}</option
              >{/each}{#if projectId && !projects.some((p) => p.id === projectId)}<option
                value={projectId}>{projectId}</option
              >{/if}</select
          ></label
        >
      {/if}
      {#if notice}<p role="status" class="notice">{notice}</p>{/if}
      {#if secret}<div class="admin-secret">
          <b>{secret.label}</b>
          <p>只显示一次，请私下安全保存或交付给目标本人，禁止公开。</p>
          <output class="secret-output">{secret.value}</output>
          {#if secret.client}<button type="button" onclick={copyClientSecret}
              >复制</button
            >{/if}
          <button onclick={() => (secret = null)}>我已保存</button>
        </div>{/if}
      {#if tab === "projects"}
        {#if admin}<details open={!projects.length}>
            <summary>新建项目</summary>
            <form
              class="admin-form"
              onsubmit={(e) => {
                e.preventDefault();
                createProject();
              }}
            >
              <label
                >项目标识<input
                  bind:value={slug}
                  required
                  pattern="[a-z0-9-]+"
                  placeholder="my-project"
                /></label
              >
              <label>项目名称<input bind:value={projectName} required /></label>
              <label
                >可信仓库 URL<select bind:value={repo} required>
                  <option value="">选择已受信的仓库</option>
                  {#each current?.trustedRepositories ?? [] as r}<option
                      value={r}>{r}</option
                    >{/each}
                </select></label
              >
              <small
                >仅显示服务器操作员预先登记的仓库，不接受任意路径。
                {#if !current?.trustedRepositories?.length}请操作员先配置可信仓库。{/if}
              </small>
              <label>默认分支<input bind:value={baseRef} required /></label>
              <label
                >真实项目 OWNER UUID<input
                  bind:value={ownerId}
                  required
                  placeholder="已登记真人UUID"
                /></label
              >
              {#if current}<button
                  type="button"
                  onclick={() => (ownerId = current.id)}
                  >明确指定我本人为新项目 OWNER</button
                >{/if}
              <details>
                <summary>高级项目策略</summary><button
                  type="button"
                  onclick={() =>
                    (policyText = JSON.stringify(defaultPolicy, null, 2))}
                  >载入默认策略</button
                ><textarea
                  rows="12"
                  bind:value={policyText}
                  placeholder="空白则使用上方默认安全策略"
                ></textarea>
              </details>
              <Button
                type="submit"
                disabled={busy || !current?.trustedRepositories?.includes(repo)}
                >创建项目</Button
              >
            </form>
          </details>{/if}
        {#if pr && projectData.state === "live"}
          <h3>{pr.label}</h3>
          <p>{pr.repository} · {pr.baseRef} · {pr.enabled ? "启用" : "停用"}</p>
          <p>项目 UUID：<code>{pr.id}</code></p>
          {#if pr.boundRepositories?.length}
            <p>已绑定可信仓库，可选择独立需求基线。</p>
          {:else}
            <p class="notice">
              待操作员绑定新项目 UUID
              到可信仓库并重载配置。草稿可编辑，但无法激活。
            </p>
          {/if}
          <div class="admin-actions">
            <label>新名称<input bind:value={projectName} /></label><Button
              disabled={busy || !projectName.trim()}
              onclick={() =>
                business("projectRename", {
                  ...revisionInput(pr),
                  name: projectName,
                })}>保存名称</Button
            >
            <button
              disabled={busy}
              onclick={() =>
                confirmAction(
                  pr.enabled
                    ? "停用项目的新执行资格？既有历史保留。"
                    : "重新启用此项目？",
                  () =>
                    business("projectEnabled", {
                      ...revisionInput(pr),
                      enabled: !pr.enabled,
                      reason: "Web项目状态管理",
                    }),
                )}>{pr.enabled ? "停用项目" : "启用项目"}</button
            >
          </div>
          <details>
            <summary>策略与权限</summary><button
              onclick={() => (policyText = JSON.stringify(pr.policy, null, 2))}
              >加载当前策略</button
            ><textarea rows="12" bind:value={policyText}></textarea><Button
              disabled={busy || !policyText}
              onclick={() => {
                let p = policy();
                if (p)
                  business("projectPolicy", {
                    ...revisionInput(pr),
                    policy: p,
                    reason: "Web策略调整",
                  });
              }}>发布新策略版本</Button
            >
          </details>
        {:else if projectId && projectData.state === "forbidden"}<p>
            只有该项目 OWNER 可修改项目配置。
          </p>{/if}
      {:else if tab === "members"}
        <h3>项目授权</h3>
        {#if pr}<form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              business("memberSet", {
                ...revisionInput(pr),
                principal_id: memberId,
                roles,
                enabled: true,
                reason: "Web成员授权",
              });
            }}
          >
            <label
              >已登记主体 UUID<input bind:value={memberId} required /></label
            >
            <div class="admin-roles">
              {#each allRoles as role}<label
                  ><input
                    type="checkbox"
                    checked={roles.includes(role)}
                    onchange={() => toggleRole(role)}
                  />{role}</label
                >{/each}
            </div>
            <Button type="submit" disabled={busy || !roles.length}
              >保存成员角色</Button
            >
          </form>{/if}
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <button onclick={() => selectMember(row)}
                >{row.label} · {row.kind}</button
              ><small
                >{row.id} · {(row.roles ?? []).join(", ") || "无角色"}</small
              >{#if pr && row.roles?.length}<button
                  disabled={busy}
                  onclick={() =>
                    confirmAction("撤销这个主体的全部项目角色？", () =>
                      business("memberSet", {
                        ...revisionInput(pr),
                        principal_id: row.id,
                        enabled: false,
                        roles: [],
                        reason: "Web撤销成员",
                      }),
                    )}>撤销成员</button
                >{/if}
            </article>{/each}
        </div>
      {:else if tab === "requirements"}
        <div class="admin-actions">
          <Button onclick={newRequirement}>新建需求</Button>
        </div>
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <button onclick={() => selectRequirement(row)}
                >{row.label} · {row.archived
                  ? "已归档"
                  : (row.runState ?? "草稿")}</button
              ><small>版本 {row.version} · 修订 {row.revision}</small>
              <div class="admin-actions">
                {#if row.runState === "ACTIVE"}<button
                    onclick={() => runControl(row, "runPause")}>暂停</button
                  >{:else if row.runState === "PAUSED"}<button
                    onclick={() => runControl(row, "runResume")}>恢复</button
                  >{/if}
                {#if ["ACTIVE", "PAUSED"].includes(row.runState)}<button
                    onclick={() =>
                      confirmAction(
                        "取消运行轮次？未停止执行仍需独立对账。",
                        () => runControl(row, "runCancel"),
                      )}>取消轮次</button
                  >{:else if row.runState !== "CANCELLING"}<button
                    onclick={() =>
                      confirmAction(
                        row.archived
                          ? "恢复归档需求？"
                          : "归档需求？全部历史继续保留。",
                        () =>
                          business("requirementArchive", {
                            project_id: projectId,
                            requirement_id: row.id,
                            expected_revision: row.revision,
                            archived: !row.archived,
                            reason: "Web需求归档管理",
                          }),
                      )}>{row.archived ? "恢复需求" : "归档需求"}</button
                  >{/if}
              </div>
            </article>{/each}
        </div>
        {#if projectId && (!editing || selectedRequirement)}
          <form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              saveRequirement();
            }}
          >
            <h3>{editing ? "编辑需求" : "新建需求"}</h3>
            <label
              >标题<input bind:value={title} required maxlength="4096" /></label
            ><label
              >Markdown 正文<textarea rows="8" bind:value={body}
              ></textarea></label
            >
            <label
              >优先级<input
                type="number"
                min="0"
                max="100"
                bind:value={priority}
              /></label
            >
            <label
              >独立需求仓库<select bind:value={reqRepo}>
                <option value="">尚无基线（仅草稿）</option>
                {#each requirementRepositories as r}<option value={r}
                    >{r}</option
                  >{/each}
              </select></label
            ><label>Base Branch<input bind:value={reqRef} /></label>
            {#if !requirementRepositories.length}<small
                >请先完成项目可信仓库绑定；可保存草稿。</small
              >{/if}
            <b>验收条件</b>{#each criteria as criterion, i (criterion.id)}<div
                class="admin-actions"
              >
                <input
                  aria-label={"验收条件 " + (i + 1)}
                  bind:value={criterion.text}
                  required
                /><button
                  type="button"
                  onclick={() =>
                    (criteria = criteria.filter((x) => x.id !== criterion.id))}
                  >移除</button
                >
              </div>{/each}
            <button
              type="button"
              onclick={() =>
                (criteria = [...criteria, { id: key(), text: "" }])}
              >新增验收条件</button
            >
            <details>
              <summary>引用材料</summary>{#each references as ref, i}<label
                  >标签<input bind:value={ref.label} /></label
                ><label>URI<input bind:value={ref.uri} /></label><button
                  type="button"
                  onclick={() =>
                    (references = references.filter((_, j) => j !== i))}
                  >移除引用</button
                >{/each}<button
                type="button"
                onclick={() =>
                  (references = [
                    ...references,
                    { label: "", uri: "", sha256: null },
                  ])}>新增引用</button
              >
            </details>
            <Button
              type="submit"
              disabled={busy || !!selectedRequirement?.archived}
              >{editing ? "保存新版本" : "创建草稿"}</Button
            >
          </form>
          {#if editing && selectedRequirement && !selectedRequirement.archived}<div
              class="admin-actions"
            >
              <label
                >已核验的基准提交 SHA<input
                  bind:value={commit}
                  placeholder="完整40或64位SHA"
                /></label
              ><Button
                disabled={busy ||
                  !pr?.boundRepositories?.includes(
                    selectedRequirement.base?.repository_url,
                  ) ||
                  !/^([0-9a-f]{40}|[0-9a-f]{64})$/.test(commit)}
                onclick={() =>
                  confirmAction(
                    "确认冻结当前需求版本与基准并进入可执行状态？",
                    () =>
                      business("requirementActivate", {
                        project_id: projectId,
                        requirement_id: editing,
                        expected_revision: selectedRequirement.revision,
                        version: selectedRequirement.version,
                        base_sha: commit,
                        plan: null,
                        rerun_from: null,
                      }),
                  )}>转可执行</Button
              >
            </div>{/if}
        {/if}
      {:else if tab === "reconcile"}
        <h3>独立停止对账</h3>
        <p>
          租约失效并不代表真实进程已停止。只有实际独立 OWNER
          核实停止、且无待确认外部事实，才可提交。服务不会代替你确认。
        </p>
        <label
          >真实事实与核验理由<textarea
            bind:value={reconciliationReason}
            rows="3"
          ></textarea></label
        >
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label} · {row.state}</b><small
                >{row.id} · 执行主体 {row.principal}</small
              ><button
                disabled={busy ||
                  row.external ||
                  row.principal === current?.id ||
                  !reconciliationReason.trim()}
                onclick={() => stopped(row)}>本人已核实停止，独立对账</button
              >
            </article>{/each}
        </div>
      {:else if tab === "decisions"}
        <h3>真实待决策事项</h3>
        <label>本人决策理由<input bind:value={decisionReason} /></label><label
          >自由文本（仅允许时）<input bind:value={decisionText} /></label
        >
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label}</b>{#each row.options ?? [] as option}<button
                  disabled={!decisionReason.trim()}
                  onclick={() => decide(row, option.id)}>{option.label}</button
                >{/each}{#if row.freeText}<button
                  disabled={!decisionReason.trim() || !decisionText.trim()}
                  onclick={() => decide(row, null)}>提交本人文本</button
                >{/if}
            </article>{/each}
        </div>
      {:else if tab === "users" && admin}
        <details open>
          <summary>登记新真人或代理</summary>
          <form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              identity("inviteHuman", {
                login: humanLogin,
                display: personDisplay,
                admin: inviteAdmin,
              });
            }}
          >
            <label
              >真人登录名<input
                bind:value={humanLogin}
                required
                pattern="[a-z0-9._-]+"
              /></label
            ><label
              >真人显示名<input bind:value={personDisplay} required /></label
            ><label
              ><input
                type="checkbox"
                bind:checked={inviteAdmin}
              />明确授予全局管理员身份（不继承项目角色）</label
            ><Button type="submit" disabled={busy}>生成本人登记邀请</Button>
          </form>
          <form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              identity("createExecutor", { display: personDisplay });
            }}
          >
            <label
              >独立代理名称<input bind:value={personDisplay} required /></label
            ><Button type="submit" disabled={busy}>新增代理主体</Button>
          </form>
        </details>
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <button onclick={() => pickUser(row)}
                >{row.label} · {row.kind}</button
              ><small
                >{row.id} · {row.login ?? ""} · {row.enabled
                  ? "启用"
                  : "停用"}{row.admin ? " · 管理员" : ""}</small
              >{#if row.enabled && row.id !== current?.id}<button
                  disabled={busy}
                  onclick={() =>
                    confirmAction(
                      "永久停用该主体？相关登录或客户端访问及执行资格将失效，历史记录保留。",
                      () =>
                        business("principalDisable", {
                          principal_id: row.id,
                          reason: "Web主体停用",
                        }),
                    )}>停用主体</button
                >{#if row.kind === "HUMAN"}<button
                    disabled={busy}
                    onclick={() =>
                      confirmAction(
                        row.admin
                          ? "撤销该用户的全局管理员资格？其网页登录会话和发出但未使用的邀请将失效。"
                          : "授予该用户全局管理员资格？该用户需重新登录，现有项目角色不会改变。",
                        () =>
                          identity("setAdministrator", {
                            id: row.id,
                            admin: !row.admin,
                          }),
                      )}>{row.admin ? "撤销管理员" : "授予管理员"}</button
                  >{/if}{/if}
            </article>{/each}
        </div>
        {#if chosenUser}<form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              identity("rename", { id: chosenUser, display: personDisplay });
            }}
          >
            <label>选中主体<input value={chosenUser} readonly /></label><label
              >显示名<input bind:value={personDisplay} required /></label
            ><Button type="submit" disabled={busy}>保存显示名</Button>
          </form>
          <form
            class="admin-form"
            onsubmit={(e) => {
              e.preventDefault();
              business("executorRegister", {
                principal_id: chosenUser,
                engine,
                model_label: model || null,
                capabilities: caps
                  .split(",")
                  .map((x) => x.trim())
                  .filter(Boolean),
                enabled: profileEnabled,
                expected_revision: profileRevision,
                reason: "Web登记能力",
              });
            }}
          >
            <h3>执行器／独立真人审阅员能力</h3>
            <label>引擎<input bind:value={engine} required /></label><label
              >模型标签（真人必须留空）<input bind:value={model} /></label
            ><label>能力（逗号分隔）<input bind:value={caps} required /></label
            ><label
              ><input
                type="checkbox"
                bind:checked={profileEnabled}
              />启用能力档案</label
            ><Button type="submit" disabled={busy}>保存档案</Button>
          </form>{/if}
      {:else if tab === "invites" && admin}
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label} · {row.login}</b><small
                >{row.consumed
                  ? "已登记"
                  : row.revoked
                    ? "已撤销"
                    : "等待本人登记"}{row.admin ? " · 管理员邀请" : ""}</small
              >{#if !row.revoked && !row.consumed}<button
                  onclick={() =>
                    confirmAction("撤销邀请？", () =>
                      identity("revokeInvite", { id: row.id }),
                    )}>撤销邀请</button
                >{/if}
            </article>{/each}
        </div>
      {:else if tab === "clientInvites" && admin}
        <form
          class="admin-form"
          onsubmit={(e) => {
            e.preventDefault();
            if (clientActor)
              identity("inviteClient", {
                actor_id: clientActor,
                read_only: readOnly,
              });
          }}
        >
          <PrincipalPicker
            {desk}
            kind="EXECUTOR"
            label="选择已有代理"
            bind:value={clientActor}
          />
          <label
            >权限上限<select bind:value={readOnly}
              ><option value={true}>只读</option><option value={false}
                >沿用该代理现有项目权限</option
              ></select
            ></label
          >
          <p>
            链接仅可登记一个客户端，15
            分钟后过期。打开预览不会消耗邀请；完成登记后即失效。
          </p>
          <Button type="submit" disabled={busy || !clientActor}
            >生成邀请链接</Button
          >
        </form>
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label}</b><small
                >{row.readOnly ? "只读" : "代理已有权限"} · {row.consumed
                  ? "已登记"
                  : row.revoked
                    ? "已撤销"
                    : "有效期至 " + moment(row.expires)}</small
              >{#if !row.consumed && !row.revoked && row.expires > Date.now() / 1000}<button
                  disabled={busy}
                  onclick={() =>
                    confirmAction("撤销这个尚未使用的邀请？", () =>
                      identity("revokeClientInvitation", { id: row.id }),
                    )}>撤销邀请</button
                >{/if}
            </article>{/each}
        </div>
      {:else if tab === "clients" && admin}
        <button type="button" onclick={() => switchTab("clientInvites")}
          >邀请客户端</button
        >
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label}</b><small
                >{row.actorLabel} · {row.version || "未注明版本"} · {row.readOnly
                  ? "只读"
                  : "代理已有权限"} · {row.enabled ? "已登记" : "已撤销"}</small
              >
              {#if row.enabled}<button
                  onclick={() => {
                    forClient = row.id;
                    keyName = "";
                  }}>新增密钥</button
                ><button
                  disabled={busy}
                  onclick={() =>
                    confirmAction("撤销该客户端？其全部密钥将立即失效。", () =>
                      identity("disableClient", { id: row.id }),
                    )}>撤销客户端</button
                >{/if}
              {#if forClient === row.id && row.enabled}<form
                  class="admin-form"
                  onsubmit={(e) => {
                    e.preventDefault();
                    identity("createKey", {
                      client_id: row.id,
                      label: keyName.trim(),
                      expires_sec: expiry(),
                    });
                    forClient = "";
                  }}
                >
                  <label
                    >密钥名称<input
                      bind:value={keyName}
                      maxlength="96"
                      placeholder="例如：Muse 工作台"
                      required
                    /></label
                  >
                  <label
                    >有效期<select bind:value={validity}
                      ><option value="30">30 天</option><option value="90"
                        >90 天</option
                      ><option value="365">1 年</option><option value="never"
                        >长期有效</option
                      ></select
                    ></label
                  >
                  <button type="submit" disabled={busy || !keyName.trim()}
                    >生成</button
                  ><button type="button" onclick={() => (forClient = "")}
                    >取消</button
                  >
                </form>{/if}
            </article>{/each}
        </div>
      {:else if tab === "keys" && admin}
        <div class="admin-list">
          {#each list.rows.filter((r) => retiredKeys[r.id] !== "deleted") as row (row.id)}<article
              data-key-id={row.id}
            >
              <b>{row.label}</b><small
                >{row.clientLabel} · ID {row.id.slice(0, 8)} · {row.revoked ||
                retiredKeys[row.id] === "revoked"
                  ? "已废弃"
                  : row.expires && row.expires <= Date.now() / 1000
                    ? "已到期"
                    : "有效"} · 到期：{row.expires
                  ? moment(row.expires)
                  : "长期"} · 最后使用：{moment(row.lastUsed)}</small
              >
              {#if !row.revoked && !retiredKeys[row.id]}<button
                  disabled={busy ||
                    (row.expires && row.expires <= Date.now() / 1000)}
                  onclick={() =>
                    confirmAction(
                      "立即轮换？旧密钥将失效，新密钥只显示一次。",
                      () =>
                        identity("rotateKey", {
                          client_id: row.clientId,
                          id: row.id,
                          label: row.label,
                          expires_sec: row.expires,
                        }),
                    )}>轮换密钥</button
                >
                <button
                  disabled={busy}
                  onclick={() =>
                    confirmAction("废弃该密钥？以后不能恢复。", () =>
                      identity("revokeKey", {
                        client_id: row.clientId,
                        id: row.id,
                      }),
                    )}>废弃</button
                >{/if}
              <button
                disabled={busy}
                onclick={() =>
                  confirmAction(
                    "永久删除此密钥？访问将失效，审计记录保留。",
                    () =>
                      identity("deleteKey", {
                        client_id: row.clientId,
                        id: row.id,
                      }),
                  )}>删除</button
              >
            </article>{/each}
        </div>
      {:else if tab === "history" && admin}<HistoryDesk
          {desk}
          project={null}
          onSelect={() => {}}
          executableProjects={projects}
          mode="import"
        />
      {:else if tab === "sessions"}
        <h3>Web 登录会话</h3>
        <p>
          撤销单个会话后，该会话的 JWT 即使未到期也不再可用。请使用会话 ID
          定位，不要粘贴 JWT 原文。
        </p>
        <label class="session-search"
          >查找会话 ID 或姓名<input
            maxlength="200"
            bind:value={sessionSearch}
            oninput={() => (page = 0)}
          /></label
        >
        <div class="admin-list">
          {#each list.rows as row (row.id)}<article>
              <b>{row.label} {row.current ? "· 当前浏览器" : ""}</b><small
                >登录：{new Date(row.created * 1000).toLocaleString()} · 到期：{new Date(
                  row.expires * 1000,
                ).toLocaleString()}</small
              >
              <small>会话 ID：<code>{row.id}</code></small>
              {#if row.revoked}<span>已撤销 {row.reason || ""}</span
                >{:else if row.enabled}<button
                  disabled={busy}
                  onclick={() => revokeSession(row)}>撤销此会话</button
                >{:else}<span>已失效</span>{/if}
            </article>{/each}
        </div>
        {#if admin}<details>
            <summary>紧急撤销全部 Web 会话</summary>
            <form
              class="admin-form"
              onsubmit={(e) => {
                e.preventDefault();
                void rotate();
              }}
            >
              <label
                >管理员当前密码<input
                  type="password"
                  autocomplete="current-password"
                  bind:value={rotatePassword}
                  required
                  maxlength="256"
                /></label
              ><button type="submit" disabled={busy}>轮换 Web 签名密钥</button>
            </form>
          </details>{/if}
      {/if}
      {#if tab !== "projects" && tab !== "history"}<footer
          class="admin-actions"
        >
          <span
            >{list.state === "live" ? "实时回读" : "状态：" + list.state} · {list
              .meta.total ?? 0}项</span
          ><button disabled={!page} onclick={() => page--}>上一页</button
          ><button
            disabled={(page + 1) * 24 >= (list.meta.total ?? 0)}
            onclick={() => page++}>下一页</button
          >
        </footer>{/if}
    </div>
  {:else}<p role="status">
      {me.state === "loading"
        ? "正在读取管理权限…"
        : "当前无法确认管理权限，请检查连接。"}
    </p>{/if}
</section>
