<script lang="ts">
  import { onMount } from "svelte";
  import "../theme.css";
  import {
    LiveDesk,
    initial,
    type ConnectionStatus,
    type Row,
    type View,
  } from "$lib/live";
  import { getWebStatus, type WebSession } from "$lib/webSession";
  import { router, type NavSection } from "$lib/router.svelte";
  import { colorFor } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon, { type IconName } from "$lib/ui/Icon.svelte";
  import ToastHost from "$lib/ui/ToastHost.svelte";
  import ConfirmModal from "$lib/ui/ConfirmModal.svelte";
  import CommandPalette from "$lib/ui/CommandPalette.svelte";
  import AuthGate from "$lib/views/AuthGate.svelte";
  import InboxView from "$lib/views/InboxView.svelte";
  import RequirementsView from "$lib/views/RequirementsView.svelte";
  import RequirementDrawer from "$lib/views/RequirementDrawer.svelte";
  import RequirementModals, {
    type RequirementModalKind,
  } from "$lib/views/RequirementModals.svelte";
  import ProjectsView from "$lib/views/ProjectsView.svelte";
  import ProjectDetailView from "$lib/views/ProjectDetailView.svelte";
  import ConnectionsView from "$lib/views/ConnectionsView.svelte";
  import SettingsView from "$lib/views/SettingsView.svelte";

  const desk = new LiveDesk();

  let authState = $state<"loading" | "ready" | "error">("loading");
  let loginCsrf = $state("");
  let session = $state<WebSession | null>(null);
  let sessionError = $state("");
  let connStatus = $state<ConnectionStatus>("offline");

  let theme = $state<"system" | "light" | "dark">("system");
  let cmdOpen = $state(false);
  let reqModal = $state<RequirementModalKind | null>(null);
  let createProjectOpen = $state(false);
  let clientWizardOpen = $state(false);

  // Drawer overlay state (synced with URL when on /requirements/:pid/:rid)
  let drawerTarget = $state<{
    projectId: string;
    requirementId: string;
    tab?: "overview" | "spec" | "timeline" | "evidence" | "audit";
    intent?: "reconcile" | "decision" | "review" | null;
  } | null>(null);

  // Shared live projections (3 baseline slots)
  let projectsView = $state<View>(initial());
  let inboxView = $state<View>(initial());
  let executorsView = $state<View>(initial());
  let cachedRequirements = $state<Row[]>([]);

  let authSequence = 0;
  let channel: BroadcastChannel | undefined;
  let mounted = false;

  function applyTheme(mode: "system" | "light" | "dark") {
    theme = mode;
    try {
      localStorage.setItem("cp-theme", mode);
    } catch {
      // Ignore storage errors
    }
    const dark =
      mode === "dark" ||
      (mode === "system" &&
        typeof window !== "undefined" &&
        window.matchMedia?.("(prefers-color-scheme: dark)").matches);
    if (typeof document !== "undefined") {
      document.documentElement.dataset.theme = dark ? "dark" : "light";
    }
  }

  function toggleQuickTheme() {
    const isDark =
      typeof document !== "undefined" &&
      document.documentElement.dataset.theme === "dark";
    applyTheme(isDark ? "light" : "dark");
  }

  function clearAuthenticatedScope() {
    projectsView = initial();
    inboxView = initial();
    executorsView = initial();
    cachedRequirements = [];
    drawerTarget = null;
    reqModal = null;
    createProjectOpen = false;
    clientWizardOpen = false;
    cmdOpen = false;
  }

  function activateSession(s: WebSession, broadcast = false) {
    if (!mounted) return;
    const changed =
      session?.session_id !== s.session_id || session?.csrf !== s.csrf;
    if (changed) {
      clearAuthenticatedScope();
      desk.loginWeb(s.csrf);
    }
    session = s;
    loginCsrf = "";
    authState = "ready";
    sessionError = "";
    if (broadcast) {
      ++authSequence;
      channel?.postMessage("changed");
    }
  }

  function dropSession(broadcast = false) {
    clearAuthenticatedScope();
    router.navigate({ section: "requirements" }, { replace: true });
    desk.logout();
    session = null;
    if (broadcast) {
      ++authSequence;
      channel?.postMessage("changed");
    }
  }

  async function verifySession() {
    const seq = ++authSequence;
    try {
      const res = await getWebStatus();
      if (!mounted || seq !== authSequence) return;
      authState = "ready";
      sessionError = "";
      if (res.authenticated) {
        activateSession(res.session, false);
      } else {
        if (session) dropSession(false);
        loginCsrf = res.csrf;
      }
    } catch {
      if (mounted && seq === authSequence) {
        dropSession(false);
        authState = "error";
        sessionError = "无法确认登录状态，请检查服务是否可用后重试。";
      }
    }
  }

  async function signOut() {
    try {
      await desk.web("logout", {});
    } catch {
      // Clear locally regardless of network outcome
    }
    dropSession(true);
    await verifySession();
  }

  onMount(() => {
    mounted = true;
    router.syncFromBrowser();

    try {
      const saved = localStorage.getItem("cp-theme");
      if (saved === "light" || saved === "dark" || saved === "system") {
        applyTheme(saved);
      } else {
        applyTheme("system");
      }
    } catch {
      applyTheme("system");
    }

    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    const onMq = () => {
      if (theme === "system") applyTheme("system");
    };
    mq?.addEventListener?.("change", onMq);

    desk.onConnectionChange = (st) => {
      connStatus = st;
    };
    desk.onWebSessionLost = () => {
      dropSession(true);
      void verifySession();
    };

    if (typeof BroadcastChannel !== "undefined") {
      channel = new BroadcastChannel("co-partner-web-session");
      channel.onmessage = () => {
        void verifySession();
      };
    }

    const onPopstate = () => {
      router.syncFromBrowser();
    };
    window.addEventListener("popstate", onPopstate);

    const onKeydown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        if (!session) return;
        e.preventDefault();
        cmdOpen = !cmdOpen;
      }
    };
    window.addEventListener("keydown", onKeydown);

    void verifySession();

    return () => {
      mounted = false;
      mq?.removeEventListener?.("change", onMq);
      window.removeEventListener("popstate", onPopstate);
      window.removeEventListener("keydown", onKeydown);
      channel?.close();
      desk.logout();
    };
  });

  // Subscribe to baseline projections when signed in
  $effect(() => {
    if (!session) return;
    const u1 = desk.observe({ topic: "projects", limit: 100 }, (v) => {
      projectsView = v;
    });
    const u2 = desk.observe({ topic: "inbox", limit: 50 }, (v) => {
      inboxView = v;
    });
    const u3 = desk.observe({ topic: "executors", limit: 100 }, (v) => {
      executorsView = v;
    });
    return () => {
      u1();
      u2();
      u3();
    };
  });

  // Keep drawerTarget synced with URL deep links (/requirements/:pid/:rid)
  $effect(() => {
    const st = router.state;
    if (
      st.section === "requirements" &&
      st.requirementProjectId &&
      st.requirementId
    ) {
      if (
        drawerTarget?.projectId !== st.requirementProjectId ||
        drawerTarget?.requirementId !== st.requirementId
      ) {
        drawerTarget = {
          projectId: st.requirementProjectId,
          requirementId: st.requirementId,
        };
      }
    } else if (
      st.section === "requirements" &&
      !st.requirementId &&
      drawerTarget
    ) {
      drawerTarget = null;
    }
  });

  function goSection(sec: NavSection) {
    drawerTarget = null;
    router.navigate({ section: sec });
  }

  function openRequirement(
    projectId: string,
    requirementId: string,
    tab?: string,
    intent?: "reconcile" | "decision" | "review",
  ) {
    drawerTarget = {
      projectId,
      requirementId,
      tab: (tab as any) ?? "overview",
      intent: intent ?? null,
    };
    if (router.state.section === "requirements") {
      router.navigate({
        section: "requirements",
        requirementProjectId: projectId,
        requirementId,
      });
    }
  }

  function closeDrawer() {
    drawerTarget = null;
    if (router.state.section === "requirements" && router.state.requirementId) {
      router.navigate({ section: "requirements" });
    }
  }

  const inboxCount = $derived(
    Number(inboxView.meta.total ?? inboxView.rows.length ?? 0),
  );

  const activeProject = $derived(
    router.state.projectId
      ? (projectsView.rows.find((p) => p.id === router.state.projectId) ?? null)
      : null,
  );

  const navItems = $derived.by(() => {
    const items: Array<{
      key: NavSection;
      label: string;
      icon: IconName;
      badge?: number;
    }> = [
      { key: "inbox", label: "待我处理", icon: "inbox", badge: inboxCount },
      { key: "requirements", label: "需求", icon: "board" },
      { key: "projects", label: "项目", icon: "folder" },
    ];
    if (session?.admin) {
      items.push({ key: "connections", label: "连接与权限", icon: "plug" });
    }
    items.push({ key: "settings", label: "设置", icon: "gear" });
    return items;
  });

  const breadcrumb = $derived.by(() => {
    const s = router.state;
    if (s.section === "inbox") return ["工作台", "待我处理"];
    if (s.section === "requirements") return ["工作台", "需求"];
    if (s.section === "projects") {
      if (s.projectId)
        return ["工作台", "项目", activeProject?.label ?? "项目详情"];
      return ["工作台", "项目"];
    }
    if (s.section === "connections") return ["工作台", "连接与权限"];
    return ["工作台", "设置"];
  });

  const connLabel = $derived(
    connStatus === "connected"
      ? "实时同步中"
      : connStatus === "reconnecting"
        ? "重连中…"
        : "已断开",
  );
</script>

<svelte:head>
  <title>Co-Partner 工作台</title>
</svelte:head>

{#if authState === "loading"}
  <div class="auth-screen">
    <div class="auth-box" style="text-align:center;">
      <div class="cp-logo" style="justify-content:center;">
        <div class="cp-logo-mark">CP</div>
        <span>Co-Partner</span>
      </div>
      <p class="small muted">正在验证登录状态…</p>
    </div>
  </div>
{:else if authState === "error"}
  <div class="auth-screen">
    <div class="auth-box">
      <div class="cp-logo" style="padding: 0 0 8px;">
        <div class="cp-logo-mark">CP</div>
        <span>Co-Partner</span>
      </div>
      <h1>连接检查失败</h1>
      <p class="small muted">{sessionError}</p>
      <button
        type="button"
        class="btn pri"
        style="width:100%; justify-content:center;"
        onclick={verifySession}
      >
        重新检查
      </button>
    </div>
  </div>
{:else if !session}
  <AuthGate
    csrf={loginCsrf}
    onSession={(s) => activateSession(s, true)}
    onRefresh={verifySession}
  />
{:else}
  <div class="cp-app">
    <!-- Left Sidebar -->
    <aside class="cp-side" aria-label="主导航">
      <div class="cp-logo">
        <div class="cp-logo-mark">CP</div>
        <span>Co-Partner</span>
      </div>

      {#each navItems as item (item.key)}
        <button
          type="button"
          class="cp-nav"
          class:on={router.state.section === item.key}
          onclick={() => goSection(item.key)}
        >
          <Icon name={item.icon} size={15} />
          <span>{item.label}</span>
          {#if item.badge && item.badge > 0}
            <span class="cnt">{item.badge}</span>
          {/if}
        </button>
      {/each}

      {#if projectsView.rows.length > 0}
        <h6>项目</h6>
        {#each projectsView.rows.slice(0, 8) as p (p.id)}
          <button
            type="button"
            class="cp-nav"
            class:on={router.state.section === "projects" &&
              router.state.projectId === p.id}
            onclick={() =>
              router.navigate({
                section: "projects",
                projectId: p.id,
                projectTab: "overview",
              })}
          >
            <span class="dot" style="background:{colorFor(p.id)};"></span>
            <span
              style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
            >
              {p.label}
            </span>
          </button>
        {/each}
      {/if}

      <div class="foot">
        <div class="row" style="padding: 4px 8px; gap: 8px; flex-wrap:nowrap;">
          <span class="av" style="background:{colorFor(session.principal_id)};">
            {session.display_name.slice(0, 1).toUpperCase()}
          </span>
          <div style="flex:1; min-width:0;">
            <div
              class="small"
              style="font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
            >
              {session.display_name}
            </div>
            <div class="small faint mono">{session.login}</div>
          </div>
          <button
            type="button"
            class="btn ghost sm"
            title="切换亮 / 暗色主题"
            aria-label="切换主题"
            onclick={toggleQuickTheme}
          >
            <Icon name={theme === "dark" ? "sun" : "moon"} size={14} />
          </button>
          <button
            type="button"
            class="btn ghost sm"
            title="退出登录"
            aria-label="退出登录"
            onclick={signOut}
          >
            <Icon name="logout" size={14} />
          </button>
        </div>
      </div>
    </aside>

    <!-- Main Workspace -->
    <div class="cp-main">
      <header class="cp-top">
        <nav class="cp-crumb" aria-label="面包屑导航">
          {#each breadcrumb as part, idx (idx)}
            {#if idx > 0}<span>/</span>{/if}
            {#if idx === breadcrumb.length - 1}
              <b>{part}</b>
            {:else}
              <span>{part}</span>
            {/if}
          {/each}
        </nav>

        <button
          type="button"
          class="cp-search-trigger"
          onclick={() => (cmdOpen = true)}
        >
          <Icon name="search" size={14} />
          <span>跳转或操作…</span>
          <kbd>⌘K</kbd>
        </button>

        <button
          type="button"
          class={`cp-live ${connStatus}`}
          title={connStatus === "connected"
            ? "WebSocket 实时增量同步正常"
            : "点击立即重试连接"}
          onclick={() => {
            if (connStatus !== "connected") desk.reconnectNow();
          }}
        >
          <span class="dot"></span>
          <span>{connLabel}</span>
        </button>

        <button
          type="button"
          class="btn pri sm"
          onclick={() => (reqModal = { kind: "create" })}
        >
          <Icon name="plus" size={13} /> 新建需求
        </button>
      </header>

      <main class="cp-content">
        {#if router.state.section === "inbox"}
          <InboxView
            {desk}
            inbox={inboxView}
            onOpenRequirement={openRequirement}
            onOpenConnection={(agentId) =>
              router.navigate({ section: "connections", agentId })}
          />
        {:else if router.state.section === "requirements"}
          <RequirementsView
            {desk}
            projects={projectsView.rows}
            executors={executorsView.rows}
            selectedRequirementId={drawerTarget?.requirementId ?? null}
            onSelectRequirement={(pid, rid) => openRequirement(pid, rid)}
            onNewRequirement={(defaultProjectId) =>
              (reqModal = { kind: "create", defaultProjectId })}
            onLoadedRows={(rows) => (cachedRequirements = rows)}
          />
        {:else if router.state.section === "projects"}
          {#if router.state.projectId}
            <ProjectDetailView
              {desk}
              projectId={router.state.projectId}
              tab={router.state.projectTab}
              allProjects={projectsView.rows}
              trustedRepositories={projectsView.meta.trustedRepositories ?? []}
              executors={executorsView.rows}
              currentPrincipalId={session.principal_id}
              isAdmin={session.admin}
              onBack={() => router.navigate({ section: "projects" })}
            />
          {:else}
            <ProjectsView
              {desk}
              {projectsView}
              ownerPrincipalId={session.principal_id}
              isAdmin={session.admin}
              createOpen={createProjectOpen}
              onOpenCreate={() => (createProjectOpen = true)}
              onCloseCreate={() => (createProjectOpen = false)}
              onSelectProject={(projectId) =>
                router.navigate({
                  section: "projects",
                  projectId,
                  projectTab: "overview",
                })}
            />
          {/if}
        {:else if router.state.section === "connections"}
          <ConnectionsView
            {desk}
            executors={executorsView.rows}
            projects={projectsView.rows}
            selectedAgentId={router.state.agentId}
            isAdmin={session.admin}
            wizardOpen={clientWizardOpen}
            onSelectAgent={(agentId) =>
              router.navigate({ section: "connections", agentId })}
            onOpenWizard={() => (clientWizardOpen = true)}
            onCloseWizard={() => (clientWizardOpen = false)}
            onOpenProjectMembers={(projectId) =>
              router.navigate({
                section: "projects",
                projectId,
                projectTab: "members",
              })}
          />
        {:else}
          <SettingsView
            {desk}
            {session}
            {theme}
            onThemeChange={applyTheme}
            onSessionUpdated={verifySession}
            onSignedOut={() => {
              dropSession(true);
              void verifySession();
            }}
          />
        {/if}
      </main>
    </div>

    <!-- Mobile Bottom Nav -->
    <nav class="cp-bottom-nav" aria-label="移动端导航">
      {#each navItems as item (item.key)}
        <button
          type="button"
          class:on={router.state.section === item.key}
          onclick={() => goSection(item.key)}
        >
          <Icon name={item.icon} size={17} />
          <span>{item.label}</span>
        </button>
      {/each}
    </nav>
  </div>

  <!-- Wide Expandable Requirement Drawer -->
  {#if drawerTarget}
    <RequirementDrawer
      {desk}
      projectId={drawerTarget.projectId}
      requirementId={drawerTarget.requirementId}
      initialTab={drawerTarget.tab ?? "overview"}
      initialIntent={drawerTarget.intent ?? null}
      currentPrincipalId={session.principal_id}
      onClose={closeDrawer}
      onOpenModal={(m) => (reqModal = m)}
    />
  {/if}

  <!-- Requirement Action Modals -->
  <RequirementModals
    {desk}
    modal={reqModal}
    projects={projectsView.rows}
    onClose={() => (reqModal = null)}
    onCreated={(pid, rid) => openRequirement(pid, rid)}
  />

  <!-- Command Palette -->
  <CommandPalette
    open={cmdOpen}
    projects={projectsView.rows}
    executors={executorsView.rows}
    requirements={cachedRequirements}
    isAdmin={session.admin}
    onClose={() => (cmdOpen = false)}
    onOpenRequirement={(pid, rid) => openRequirement(pid, rid)}
    onOpenProject={(pid) =>
      router.navigate({
        section: "projects",
        projectId: pid,
        projectTab: "overview",
      })}
    onOpenExecutor={(aid) =>
      router.navigate({ section: "connections", agentId: aid })}
    onNewRequirement={() => (reqModal = { kind: "create" })}
    onNewProject={() => {
      router.navigate({ section: "projects" });
      createProjectOpen = true;
    }}
    onNewClient={() => {
      router.navigate({ section: "connections" });
      clientWizardOpen = true;
    }}
    onToggleTheme={toggleQuickTheme}
  />

  <ToastHost />
  <ConfirmModal />
{/if}
