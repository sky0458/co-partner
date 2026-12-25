<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import * as oauthLogin from "$lib/oauth";
  let oauthProfile = $state<oauthLogin.Profile | null>(null),
    oauthStatus = $state("");
  import { getWebStatus, type WebSession } from "$lib/webSession";
  let authMode = $state<"loading" | "web" | "legacy" | "external" | "error">(
      "loading",
    ),
    loginCsrf = $state(""),
    webSession = $state<WebSession | null>(null);
  let nativeSeen = false;
  let authSequence = 0,
    channel: BroadcastChannel | undefined,
    mounted = false;
  function newWebSession(s: WebSession, broadcast = false) {
    if (!mounted) return;
    const changed =
      webSession?.session_id !== s.session_id ||
      webSession?.csrf !== s.csrf ||
      !logged;
    if (changed) {
      clearPassword();
      resetIdentityScope();
      desk.loginWeb(s.csrf);
    }
    webSession = s;
    logged = true;
    loginCsrf = "";
    authMode = "web";
    oauthStatus = "";
    if (broadcast) {
      ++authSequence;
      channel?.postMessage("changed");
    }
  }
  function dropWebSession() {
    clearPassword();
    resetIdentityScope();
    desk.logout();
    webSession = null;
    logged = false;
  }
  async function verifySession() {
    const sequence = ++authSequence;
    try {
      const x = await getWebStatus();
      if (!mounted || sequence !== authSequence) return;
      if (x === null) {
        if (nativeSeen) throw Error();
        const p = await oauthLogin.getProfile();
        if (!mounted || sequence !== authSequence) return;
        if (p?.issuer === p?.origin && p) throw Error();
        oauthProfile = p;
        authMode = p ? "external" : "legacy";
        return;
      }
      nativeSeen = true;
      authMode = "web";
      if (x.authenticated) newWebSession(x.session);
      else {
        if (webSession || logged) dropWebSession();
        loginCsrf = x.csrf;
      }
    } catch {
      if (mounted && sequence === authSequence) {
        dropWebSession();
        authMode = "error";
        oauthStatus = "无法确认登录状态，请重新检查。";
      }
    }
  }
  import HistoryDesk from "$lib/HistoryDesk.svelte";
  import HumanReview from "$lib/HumanReview.svelte";
  import EnrollmentGate from "$lib/EnrollmentGate.svelte";
  import AdminDesk from "$lib/AdminDesk.svelte";
  let manageOpen = $state(false);
  import { Button, Badge } from "flowbite-svelte";
  import {
    LiveDesk,
    initial,
    type Query,
    type View,
    type Row,
  } from "$lib/live";
  import "./workbench.css";
  let desk = new LiveDesk(),
    ready = $state(false),
    token = $state(""),
    logged = $state(false);
  let nav = $state<"tasks" | "projects" | "agents">("tasks"),
    collapsed = $state(false),
    layout = $state<"list" | "board">("list"),
    theme = $state("system");
  let project = $state(""),
    agent = $state(""),
    status = $state(""),
    priority = $state(""),
    keyword = $state(""),
    term = $state(""),
    sort = $state<Query["sort"]>("recent"),
    page = $state(0),
    limit = 24;
  let picked = $state<{ id: string; project: string } | null>(null),
    detailPage = $state(0),
    bodyPage = $state(0),
    activeAgentPage = $state(0),
    detailNode = $state<HTMLElement>(),
    returnFocus: HTMLElement | null = null;
  let tasks = $state<View>(initial()),
    projects = $state<View>(initial()),
    agents = $state<View>(initial()),
    detail = $state<View>(initial()),
    body = $state<View>(initial()),
    activeAgents = $state<View>(initial());
  let catalogPage = $state(0),
    catalog = $state<View>(initial());
  let mobileMenu = $state(false);
  let fullRef = $state<{ id: string; label: string } | null>(null),
    refPage = $state(0),
    refContent = $state<View>(initial());

  const statuses: Record<string, string> = {
    DRAFT: "草稿",
    READY: "待执行",
    ACTIVE: "进行中",
    PAUSED: "已暂停",
    CANCELLING: "取消中",
    CANCELLED: "已取消",
    DONE: "已完成",
  };
  const names = { tasks: "任务总览", projects: "项目", agents: "代理" };
  const fields: Record<string, string> = {
    requirement: "当前需求",
    criterion: "验收条件",
    version: "版本",
    run: "执行轮次",
    item: "工作项",
    execution: "执行记录",
    evidence: "证据 / CI",
    candidate: "候选提交",
    finding: "审阅发现",
    review: "审阅",
    delivery: "交付",
    delivery_ref: "目标引用分片",
    decision: "待决事项",
    audit: "审计事件",
  };
  const fieldNames: Record<string, string> = {
    title: "标题",
    id: "编号",
    text: "说明",
  };
  const modes = { system: "随系统", light: "亮色", dark: "暗色" };
  const appearance = ["system", "light", "dark"] as const;
  function titleOf(s: View) {
    if (s.errorCode === "OBSERVATION_BUSY")
      return "服务正在处理其他观察，请稍后重试";
    if (s.errorCode === "LIMIT_EXCEEDED")
      return "本次观察超过读取预算，请缩小查询范围";
    return {
      loading: "正在读取",
      live: "实时连接",
      stale: "重连中 · 上次快照",
      forbidden: "无权查看",
      error: "读取失败",
      signedOut: "未连接",
    }[s.state];
  }
  const timeFormat = new Intl.DateTimeFormat("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
  function when(t: unknown) {
    return typeof t === "number" && t > 0 ? timeFormat.format(t) : "—";
  }
  let historyProject = $state<Row | null>(null),
    historicRail = $state<View>(initial());
  function showHistory(row: Row | null) {
    selectNav("projects");
    historyProject = row;
  }
  $effect(() => {
    if (!ready || !logged || authMode !== "web") {
      historicRail = initial();
      return;
    }
    return desk.observe(
      { topic: "historyProjects", limit: 7 },
      (v) => (historicRail = v),
    );
  });
  function selectNav(n: "tasks" | "projects" | "agents") {
    manageOpen = false;
    historyProject = null;
    nav = n;
    catalogPage = 0;
    mobileMenu = false;
    clearDetail();
    fullRef = null;
    if (ready) history.replaceState(null, "", n === "tasks" ? "/" : "/" + n);
  }
  function filter(k: "status" | "project" | "agent", v: string) {
    nav = "tasks";
    historyProject = null;
    manageOpen = false;
    page = 0;
    clearDetail();
    if (k === "status") status = v;
    if (k === "project") project = v;
    if (k === "agent") agent = v;
    fullRef = null;
    mobileMenu = false;
  }
  function clearFilters() {
    project = "";
    agent = "";
    status = "";
    priority = "";
    keyword = "";
    term = "";
    page = 0;
    clearDetail();
  }
  function selectDirectory(k: "project" | "agent", row: Row) {
    clearFilters();
    filter(k, row.id);
  }
  function choose(row: Row, event: Event) {
    returnFocus = event.currentTarget as HTMLElement;
    // The old detail and body never remain visible while navigating to another requirement.
    detail = initial();
    body = initial();
    activeAgents = initial();
    activeAgentPage = 0;
    bodyPage = 0;
    picked = { id: row.id, project: row.projectId };
    detailPage = 0;
    void tick().then(() => detailNode?.focus());
  }
  function clearDetail() {
    if (!picked) return;
    picked = null;
    detail = initial();
    body = initial();
    activeAgents = initial();
    activeAgentPage = 0;
    bodyPage = 0;
    void tick().then(() => {
      if (returnFocus?.isConnected) returnFocus.focus();
    });
  }
  function resetIdentityScope() {
    historyProject = null;
    clearFilters();
    fullRef = null;
    refContent = initial();
    refPage = 0;
    catalogPage = 0;
    detail = initial();
    body = initial();
    activeAgents = initial();
    returnFocus = null;
    token = "";
    manageOpen = false;
  }
  function connect() {
    if (!token.trim()) return;
    const credential = token;
    resetIdentityScope();
    desk.login(credential);
    logged = true;
  }
  let passwordPanel = $state(false),
    oldPassword = $state(""),
    nextPassword = $state(""),
    repeatPassword = $state(""),
    passwordBusy = $state(false),
    passwordNotice = $state("");
  function clearPassword() {
    passwordPanel = false;
    oldPassword = "";
    nextPassword = "";
    repeatPassword = "";
    passwordNotice = "";
  }
  async function changePassword() {
    if (passwordBusy) return;
    if (
      nextPassword.length < 14 ||
      nextPassword !== repeatPassword ||
      nextPassword === oldPassword
    ) {
      passwordNotice = "新口令至少14个字符，须一致且与当前口令不同。";
      return;
    }
    passwordBusy = true;
    const current = oldPassword,
      next = nextPassword;
    oldPassword = "";
    nextPassword = "";
    repeatPassword = "";
    try {
      await desk.changePassword(current, next);
      clearPassword();
      if (authMode === "web") {
        dropWebSession();
        channel?.postMessage("changed");
        await verifySession();
      } else await signout();
      oauthStatus =
        "密码已变更，旧授权已撤销，请重新登录。本地保存的恢复凭据未改变。";
    } catch (e) {
      passwordNotice =
        e instanceof Error ? e.message : "修改未确认，请重新登录核实。";
    } finally {
      passwordBusy = false;
    }
  }
  async function signout() {
    if (authMode === "web") {
      ++authSequence;
      try {
        await desk.web("logout", {});
        dropWebSession();
        channel?.postMessage("changed");
        await verifySession();
      } catch {
        await verifySession();
        oauthStatus = "请检查当前登录状态；退出请求未获确认。";
      }
      return;
    }
    clearPassword();
    void oauthLogin.end().catch(() => {
      oauthStatus = "本页已退出；授权服务器未确认撤销。";
    });
    resetIdentityScope();
    desk.logout();
    logged = false;
  }
  onMount(() => {
    ready = true;
    mounted = true;
    desk.onWebSessionLost = () => {
      ++authSequence;
      // WS closure alone does not prove the cookie has expired or grant a new ticket.
      // Check once; do not loop reconnect when an extant session lacks WS rights.
      void (async () => {
        const seq = authSequence;
        try {
          const st = await getWebStatus();
          if (!mounted || seq !== authSequence) return;
          if (st && !st.authenticated) {
            dropWebSession();
            authMode = "web";
            loginCsrf = st.csrf;
            oauthStatus = "会话已失效，请重新登录。";
          } else {
            dropWebSession();
            authMode = "error";
            oauthStatus = "当前会话无法读取工作台，请重新检查登录状态。";
          }
        } catch {
          if (mounted && seq === authSequence) {
            dropWebSession();
            authMode = "error";
            oauthStatus = "无法确认当前会话。";
          }
        }
      })();
    };
    const cb =
      location.pathname === "/oauth/callback" ? new URL(location.href) : null;
    if (cb) history.replaceState(null, "", "/");
    const checkWeb = () => {
      if (authMode === "web" || authMode === "error") void verifySession();
    };
    const visible = () => {
      if (!document.hidden) checkWeb();
    };
    if (typeof BroadcastChannel !== "undefined") {
      channel = new BroadcastChannel("cp-web-session-v1");
      channel.onmessage = () => checkWeb();
    }
    window.addEventListener("focus", checkWeb);
    document.addEventListener("visibilitychange", visible);
    void verifySession().then(async () => {
      const p = oauthProfile;
      if (mounted && cb && p && authMode === "external")
        try {
          await oauthLogin.complete(
            p,
            cb,
            (t) => {
              if (mounted) {
                desk.login(t);
                logged = true;
              }
            },
            () => {
              if (mounted) {
                desk.logout();
                logged = false;
              }
            },
          );
        } catch {
          if (mounted) oauthStatus = "无法完成 OAuth 登录，请重新发起。";
        }
    });
    const path = location.pathname.slice(1);
    if (path === "projects" || path === "agents") nav = path;
    const saved = localStorage.getItem("cp:theme");
    if (saved && Object.hasOwn(modes, saved)) theme = saved;
    return () => {
      desk.onWebSessionLost = undefined;
      mounted = false;
      ++authSequence;
      channel?.close();
      window.removeEventListener("focus", checkWeb);
      document.removeEventListener("visibilitychange", visible);
      desk.logout();
    };
  });
  $effect(() => {
    if (ready) {
      document.documentElement.dataset.theme = theme;
      localStorage.setItem("cp:theme", theme);
    }
  });
  $effect(() => {
    const value = keyword;
    if (value === term) return;
    const timer = setTimeout(() => {
      if (value !== keyword || !logged) return;
      term = value;
      page = 0;
      clearDetail();
    }, 12);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    if (!ready) return;
    return desk.observe(
      {
        topic: "tasks",
        project: project || undefined,
        agent: agent || undefined,
        status: status || undefined,
        priority: priority === "" ? undefined : Number(priority),
        keyword: term.trim() || undefined,
        sort,
        page,
        limit,
      },
      (v) =>
        untrack(() => {
          tasks = v;
          if (v.state === "signedOut") {
            logged = false;
            resetIdentityScope();
          }
        }),
    );
  });
  $effect(() => {
    if (!ready) return;
    return desk.observe(
      { topic: "projects", limit: 100 },
      (v) => (projects = v),
    );
  });
  $effect(() => {
    if (!ready) return;
    return desk.observe(
      { topic: "agents", project: project || undefined, limit: 100 },
      (v) => (agents = v),
    );
  });
  $effect(() => {
    const selected = project;
    if (!ready || !selected) return;
    return desk.observe(
      { topic: "projects", project: selected, limit: 1 },
      (v) =>
        untrack(() => {
          if (project !== selected) return;
          if (
            v.state === "forbidden" ||
            (v.state === "live" &&
              !v.rows.some((r) => r.id === selected && r.enabled))
          ) {
            project = "";
            agent = "";
            page = 0;
            fullRef = null;
            clearDetail();
          }
        }),
    );
  });
  $effect(() => {
    const selected = agent,
      scope = project;
    if (!ready || !selected) return;
    return desk.observe(
      {
        topic: "agents",
        project: scope || undefined,
        agent: selected,
        limit: 1,
      },
      (v) =>
        untrack(() => {
          if (agent !== selected || project !== scope) return;
          if (
            v.state === "forbidden" ||
            (v.state === "live" &&
              !v.rows.some((r) => r.id === selected && r.enabled))
          ) {
            agent = "";
            page = 0;
            clearDetail();
          }
        }),
    );
  });
  $effect(() => {
    if (!ready || nav === "tasks") return;
    return desk.observe(
      { topic: nav, limit: 24, page: catalogPage },
      (v) => (catalog = v),
    );
  });
  $effect(() => {
    if (!ready || !picked) return;
    return desk.observe(
      {
        topic: "detail",
        project: picked.project,
        requirement: picked.id,
        limit: 40,
        page: detailPage,
      },
      (v) =>
        untrack(() => {
          if (detail.meta.bodyVersion !== v.meta.bodyVersion) {
            if (detail.meta.bodyVersion && v.meta.bodyVersion) detailPage = 0;
            bodyPage = 0;
            body = initial();
            activeAgentPage = 0;
            activeAgents = initial();
          }
          detail = v;
          if (v.state === "forbidden" || v.state === "signedOut") clearDetail();
        }),
    );
  });
  $effect(() => {
    const version = detail.meta.bodyVersion;
    if (!ready || !picked || !version) return;
    const target = picked;
    return desk.observe(
      {
        topic: "body",
        project: target.project,
        requirement: target.id,
        version,
        page: bodyPage,
        limit: 1,
      },
      (v) => {
        body = v;
      },
    );
  });
  $effect(() => {
    const version = detail.meta.bodyVersion;
    if (!ready || !picked || !version) return;
    return desk.observe(
      {
        topic: "activeAgents",
        project: picked.project,
        requirement: picked.id,
        version: version,
        page: activeAgentPage,
        limit: 24,
      },
      (v) => {
        activeAgents = v;
      },
    );
  });
  $effect(() => {
    if (!ready || !fullRef) return;
    return desk.observe(
      { topic: "projectRef", project: fullRef.id, page: refPage, limit: 1 },
      (v) => {
        refContent = v;
        if (v.state === "forbidden" || v.state === "signedOut") fullRef = null;
      },
    );
  });
  function showRef(r: Row) {
    refContent = initial();
    refPage = 0;
    fullRef = { id: r.id, label: r.label };
  }
  function changeRefPage(p: number) {
    refContent = initial();
    refPage = p;
  }
  function changeBodyPage(next: number) {
    body = initial();
    bodyPage = next;
  }
  const current = $derived(nav === "tasks" ? tasks : catalog);
  const hasObservationError = $derived(
    [
      tasks,
      projects,
      agents,
      catalog,
      detail,
      body,
      activeAgents,
      refContent,
    ].some((v) => v.state === "error"),
  );
  const isAuth = $derived(logged && tasks.state !== "signedOut");
  const count = (s: string): number => tasks.meta.counts?.[s] ?? 0;
</script>

<svelte:head
  ><title>Co-Partner · 任务工作台</title><meta
    name="description"
    content="研发需求、执行进度与交付证据的只读工作台"
  /></svelte:head
>
<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape") {
      if (picked) clearDetail();
      else if (fullRef) fullRef = null;
      else mobileMenu = false;
    }
  }}
/>
{#if authMode === "web" && !isAuth}
  <main class="web-login-shell">
    <EnrollmentGate
      csrf={loginCsrf}
      onSession={(s) => newWebSession(s, true)}
      onRefresh={verifySession}
    />
    {#if oauthStatus}<p role="status">{oauthStatus}</p>{/if}
  </main>
{:else if authMode === "loading" || authMode === "error"}
  <main class="web-login-shell">
    <section class="admin-card">
      <h1>Co-Partner</h1>
      <p role="status">
        {authMode === "loading" ? "正在确认登录状态…" : oauthStatus}
      </p>
      {#if authMode === "error"}<button onclick={verifySession}>重新检查</button
        >{/if}
    </section>
  </main>
{:else}
  <div class={["app", { condensed: collapsed }]}>
    <aside class={["rail", { open: mobileMenu }]} aria-label="侧边导航">
      <div class="brand">
        <div class="mark">C</div>
        <div class="railtext">
          <strong>Co-Partner</strong><small>SDLC Loop</small>
        </div>
      </div>
      <div class="railtext railcaption">工作台</div>
      {#each ["tasks", "projects", "agents"] as const as item, i}
        <button
          class={["navbtn", { chosen: nav === item }]}
          onclick={() => selectNav(item)}
          aria-label={names[item]}
          aria-current={nav === item ? "page" : undefined}
          ><i>{["▦", "▱", "◉"][i]}</i><span class="railtext">{names[item]}</span
          ></button
        >
      {/each}
      <div class="railtext railcaption">项目</div>
      {#each projects.rows.slice(0, 7) as p (p.id)}<button
          class="railproject railtext"
          onclick={() => filter("project", p.id)}
          title={p.label}
          ><span class="projectdot"></span><span class="railproject-label"
            >{p.label}</span
          ></button
        >{/each}
      {#each historicRail.rows as p (p.id)}<button
          class="railproject railtext"
          onclick={() => showHistory(p)}
          title={p.label + " · 历史记录"}
        >
          <span class="projectdot"></span><span class="railproject-label"
            >{p.label}</span
          ><small>{p.bound ? "历史" : "历史·未绑定"}</small></button
        >{/each}
      <div class="railfoot railtext">
        <b>手动执行模式</b><small>不会自动领取或执行任务</small>
      </div>
    </aside>
    <main>
      <header class="top">
        <button
          aria-label="收展导航"
          class="icon"
          onclick={() => {
            if (matchMedia("(max-width:720px)").matches)
              mobileMenu = !mobileMenu;
            else collapsed = !collapsed;
          }}>☰</button
        ><span class="crumb">工作台 / <b>{names[nav]}</b></span><span
          class="spacer"
        ></span><span class="conn" data-state={current.state}
          >{titleOf(current)}</span
        >{#if isAuth && hasObservationError}<button
            class="textbtn"
            onclick={() => desk.retryErrors()}>重试读取</button
          >{/if}<select class="appearance" aria-label="外观" bind:value={theme}
          >{#each appearance as m}<option value={m}>{modes[m]}</option
            >{/each}</select
        >{#if isAuth}{#if authMode === "web"}<span class="login-name"
              >{webSession?.display_name}</span
            ><button
              class="textbtn"
              onclick={() => {
                manageOpen = !manageOpen;
                clearDetail();
                fullRef = null;
              }}>{manageOpen ? "任务工作台" : "管理"}</button
            ><button
              class="textbtn"
              onclick={() => {
                passwordPanel = !passwordPanel;
                if (!passwordPanel) clearPassword();
              }}>修改密码</button
            >{/if}<button class="textbtn" onclick={signout}>退出</button>{/if}
      </header>
      <div class="body">
        <p class="eyebrow">研发控制台 <span> / </span> OBSERVER</p>
        <h1>{nav === "tasks" ? "任务工作台" : names[nav] + "目录"}</h1>
        <p class="subtitle">
          {nav === "tasks"
            ? "查看需求、执行阶段与交付证据。"
            : "查看你有权访问的" + names[nav] + "，选择一项筛选任务。"}
        </p>

        {#if isAuth && passwordPanel}
          <form
            class="login"
            onsubmit={(e) => {
              e.preventDefault();
              void changePassword();
            }}
          >
            <div>
              <b>本人修改密码</b>
              <p>
                验证当前口令后撤销所有旧会话；恢复凭据在本机管理，不在网页展示。
              </p>
            </div>
            <label
              >当前口令<input
                type="password"
                autocomplete="current-password"
                maxlength="256"
                bind:value={oldPassword}
                required
              /></label
            >
            <label
              >新口令<input
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={nextPassword}
                required
              /></label
            >
            <label
              >重复新口令<input
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={repeatPassword}
                required
              /></label
            >
            <button type="submit" disabled={passwordBusy}>确认修改并退出</button
            ><button type="button" onclick={clearPassword}>取消</button>
            {#if passwordNotice}<span role="alert">{passwordNotice}</span>{/if}
          </form>
        {/if}
        {#if !isAuth && authMode === "external" && oauthProfile}
          <button
            onclick={() => {
              if (oauthProfile)
                void oauthLogin.start(oauthProfile).catch((err: unknown) => {
                  const code =
                    typeof err === "object" &&
                    err !== null &&
                    "code" in err &&
                    typeof err.code === "string" &&
                    /^[A-Z_]{2,60}$/.test(err.code)
                      ? err.code
                      : "DISCOVERY_OR_NETWORK";
                  oauthStatus =
                    "授权服务器不可用或配置不符合要求（" + code + "）";
                });
            }}>使用 OAuth 登录工作台</button
          >
        {:else if !isAuth && authMode === "legacy"}<form
            class="login"
            onsubmit={(e) => {
              e.preventDefault();
              connect();
            }}
          >
            <div>
              <b>连接工作台</b>
              <p>
                使用当前服务签发的访问令牌。令牌只在本页内存中使用，关闭页面即清除。
              </p>
            </div>
            <label
              >访问令牌<input
                type="password"
                bind:value={token}
                autocomplete="off"
                placeholder="粘贴访问令牌"
                required
              /></label
            ><Button type="submit" size="sm">连接</Button>
          </form>{/if}
        {#if oauthStatus}<p role="status" class="notice">{oauthStatus}</p>{/if}
        {#if current.state === "stale"}<p role="status" class="notice">
            连接中断。保留的是上次快照，不代表此刻的状态。
          </p>{/if}
        {#if manageOpen && isAuth}
          <AdminDesk
            {desk}
            projects={projects.rows}
            sessionChanged={async () => {
              channel?.postMessage("changed");
              await verifySession();
            }}
          />
        {:else if nav === "projects" && historyProject && isAuth && authMode === "web"}
          <HistoryDesk
            {desk}
            project={historyProject}
            onSelect={showHistory}
            executableProjects={projects.rows}
          />
        {:else if nav === "tasks"}
          <div class="metrics">
            {#each [["", "全部需求"], ["READY", "待执行"], ["ACTIVE", "进行中"], ["ATTENTION", "需要处理"], ["DONE", "已完成"]] as metric, i}<button
                class={{ active: status === metric[0] }}
                data-metric={i}
                onclick={() => filter("status", metric[0])}
                ><small>{metric[1]}</small><strong
                  >{tasks.state === "live" || tasks.state === "stale"
                    ? metric[0]
                      ? metric[0] === "ATTENTION"
                        ? (tasks.meta.attention ?? 0)
                        : count(metric[0])
                      : Object.values(tasks.meta.counts ?? {}).reduce(
                          (a, b) => a + b,
                          0,
                        )
                    : "—"}</strong
                ></button
              >{/each}
          </div>
          <section class="panel">
            <div class="panelhead">
              <h2>任务列表</h2>
              <div class="seg">
                <button
                  aria-pressed={layout === "list"}
                  onclick={() => (layout = "list")}>列表</button
                ><button
                  aria-pressed={layout === "board"}
                  onclick={() => (layout = "board")}>看板</button
                >
              </div>
            </div>
            <div class="filters">
              <label class="search"
                >搜索需求<input
                  aria-label="搜索需求"
                  placeholder="标题或外部引用"
                  bind:value={keyword}
                /></label
              >
              <label
                >项目<select
                  aria-label="项目"
                  bind:value={project}
                  onchange={(e) => filter("project", e.currentTarget.value)}
                  ><option value="">全部项目</option
                  >{#if project && !projects.rows.some((p) => p.id === project)}<option
                      value={project}>已选项目（目录）</option
                    >{/if}
                  {#each projects.rows as p (p.id)}<option value={p.id}
                      >{p.label}</option
                    >{/each}</select
                ></label
              >
              <label
                >状态<select
                  aria-label="状态"
                  bind:value={status}
                  onchange={(e) => filter("status", e.currentTarget.value)}
                  ><option value="">全部状态</option><option value="ATTENTION"
                    >需要处理</option
                  >{#each Object.entries(statuses) as [key, v]}<option
                      value={key}>{v}</option
                    >{/each}</select
                ></label
              >
              <label
                >代理<select
                  aria-label="代理"
                  bind:value={agent}
                  onchange={(e) => filter("agent", e.currentTarget.value)}
                  ><option value="">全部代理</option
                  >{#if agent && !agents.rows.some((a) => a.id === agent)}<option
                      value={agent}>已选代理（目录）</option
                    >{/if}
                  {#each agents.rows as a (a.id)}<option value={a.id}
                      >{a.label}</option
                    >{/each}</select
                ></label
              >
              <label
                >优先级<input
                  type="number"
                  min="0"
                  max="100"
                  placeholder="0–100"
                  value={priority}
                  oninput={(e) => {
                    priority = e.currentTarget.value;
                    page = 0;
                    clearDetail();
                  }}
                /></label
              >
              <label
                >排序<select bind:value={sort} onchange={() => (page = 0)}
                  ><option value="recent">最近更新</option><option
                    value="priority">优先级</option
                  ><option value="title">标题</option></select
                ></label
              ><button class="textbtn" onclick={clearFilters}>重置</button>
              {#if (projects.meta.total ?? 0) > projects.rows.length}<button
                  class="textbtn"
                  onclick={() => selectNav("projects")}>全部项目目录</button
                >{/if}
              {#if (agents.meta.total ?? 0) > agents.rows.length}<button
                  class="textbtn"
                  onclick={() => selectNav("agents")}>全部代理目录</button
                >{/if}
            </div>
            {#if tasks.rows.length}{#if layout === "list"}<div
                  class="tablewrap"
                >
                  <table>
                    <thead
                      ><tr
                        ><th>需求</th><th>项目</th><th>需求状态</th><th
                          >优先级</th
                        ><th>更新</th></tr
                      ></thead
                    ><tbody
                      >{#each tasks.rows as t (t.id)}<tr
                          class={{ selected: picked?.id === t.id }}
                          ><td
                            ><button
                              class="tasktitle"
                              onclick={(e) => choose(t, e)}>{t.title}</button
                            ><small
                              >v{t.version} · {t.id.slice(0, 8)}
                              {t.attention ? "· 需要处理" : ""}
                              {t.phases ? "· " + t.phases : ""}
                              {t.agents ? "· " + t.agents : ""}{t.agentCount > 1
                                ? " 等 " + t.agentCount + " 个活跃代理"
                                : ""}</small
                            ></td
                          ><td>{t.project}</td><td
                            ><span class="pill" data-s={t.status}
                              >{statuses[t.status] ?? t.status}</span
                            ></td
                          ><td>{t.priority}</td><td>{when(t.updated)}</td></tr
                        >{/each}</tbody
                    >
                  </table>
                </div>
              {:else}<div class="board">
                  {#each Object.entries(statuses).filter( ([s]) => tasks.rows.some((r) => r.status === s) ) as [key, label]}<section
                    >
                      <h3>{label}</h3>
                      {#each tasks.rows.filter((r) => r.status === key) as t (t.id)}<button
                          class={{ selected: picked?.id === t.id }}
                          onclick={(e) => choose(t, e)}
                          >{t.title}<small>{t.project} · P{t.priority}</small
                          ></button
                        >{/each}
                    </section>{/each}
                </div>{/if}
            {:else}<div class="empty">
                <strong
                  >{tasks.state === "live"
                    ? "没有匹配的需求"
                    : titleOf(tasks)}</strong
                >
                <p>
                  {tasks.state === "live"
                    ? "调整条件即可查看其他需求。"
                    : "此处只展示服务已确认的数据。"}
                </p>
              </div>{/if}
            <footer>
              <span>共 {tasks.meta.total ?? "—"} 条 · 每页 {limit} 条</span>
              <div>
                <button disabled={!page} onclick={() => page--}>上一页</button>
                {page + 1}
                <button
                  disabled={(page + 1) * limit >= (tasks.meta.total ?? 0)}
                  onclick={() => page++}>下一页</button
                >
              </div>
            </footer>
          </section>
        {:else}<section class="panel">
            <div class="panelhead">
              <h2>{names[nav]}目录</h2>
              <Badge color="gray">{catalog.meta.total ?? "—"}</Badge>
            </div>
            <div class="directory">
              {#each catalog.rows as r (r.id)}<article class="directory-card">
                  <button
                    onclick={() =>
                      selectDirectory(
                        nav === "agents" ? "agent" : "project",
                        r,
                      )}
                    ><strong>{r.label}</strong><span
                      >{r.refPaged
                        ? "长Git引用，按需查看"
                        : (r.ref ?? "未提供")}</span
                    ><small
                      >{r.enabled ? "启用" : "停用"} · 活跃执行 {r.inflight}{typeof r.requirements ===
                      "number"
                        ? " · 需求 " + r.requirements
                        : ""}{r.model ? " · " + r.model : ""}</small
                    ></button
                  >{#if nav === "projects" && r.refPaged}<button
                      class="ref-button"
                      onclick={() => showRef(r)}>查看完整Git引用</button
                    >{/if}
                </article>{:else}<p>
                  {catalog.state === "live" ? "没有可见记录" : titleOf(catalog)}
                </p>{/each}
            </div>
            <footer>
              <span>第 {catalogPage + 1} 页</span>
              <div>
                <button disabled={!catalogPage} onclick={() => catalogPage--}
                  >上一页</button
                ><button
                  disabled={(catalogPage + 1) * 24 >= (catalog.meta.total ?? 0)}
                  onclick={() => catalogPage++}>下一页</button
                >
              </div>
            </footer>
          </section>
          {#if nav === "projects" && isAuth && authMode === "web"}<HistoryDesk
              {desk}
              project={null}
              onSelect={showHistory}
              executableProjects={projects.rows}
            />{/if}
        {/if}
      </div>
    </main>
    {#if picked}<aside
        tabindex="-1"
        class="detail"
        aria-label="需求详情"
        bind:this={detailNode}
      >
        <div class="panelhead">
          <h2>需求详情</h2>
          <button aria-label="关闭详情" onclick={clearDetail}>×</button>
        </div>
        <p class="detailid">{picked.id}</p>
        {#if detail.meta.bodyVersion}
          <article aria-label="需求正文">
            <small>正文 · 版本 {detail.meta.bodyVersion}</small>
            {#if body.state === "live" && body.meta.bodyVersion === detail.meta.bodyVersion && body.rows.length}
              <pre class="requirement-body">{body.rows[0].text}</pre>
              <footer>
                <button
                  disabled={bodyPage === 0}
                  onclick={() => changeBodyPage(bodyPage - 1)}
                  >正文上一页</button
                >
                <span>{bodyPage + 1} / {body.meta.bodyPageCount}</span>
                <button
                  disabled={bodyPage + 1 >= (body.meta.bodyPageCount ?? 0)}
                  onclick={() => changeBodyPage(bodyPage + 1)}
                  >正文下一页</button
                >
              </footer>
            {:else}<p>{titleOf(body)}</p>{/if}
          </article>
        {/if}
        {#if activeAgents.state === "live" && activeAgents.meta.bodyVersion === detail.meta.bodyVersion && activeAgents.rows.length}
          <article aria-label="当前活跃代理">
            <small>当前活跃代理 · {activeAgents.meta.total}</small>
            {#each activeAgents.rows as a (a.id)}<p>
                {a.label} · {a.inflight} 执行
              </p>{/each}
            <footer>
              <button
                disabled={!activeAgentPage}
                onclick={() => activeAgentPage--}>代理上一页</button
              >
              <button
                disabled={(activeAgentPage + 1) * 24 >=
                  (activeAgents.meta.total ?? 0)}
                onclick={() => activeAgentPage++}>代理下一页</button
              >
            </footer>
          </article>
        {/if}
        {#if detail.meta.claimability}<p class="muted">
            当前身份：{detail.meta.claimability === "ELIGIBLE"
              ? "存在可领取工作项"
              : detail.meta.claimability === "UNKNOWN"
                ? "待确认"
                : "无可领取工作项"}。
          </p>{/if}{#each detail.rows as fact (fact.id)}<article
            data-fact-kind={fact.kind}
          >
            <small
              >{fields[fact.kind] ?? fact.kind}
              {fact.at ? when(fact.at) : ""}</small
            >{#each Object.entries(fact.data ?? {}) as [k, v]}{#if v !== null}<p
                >
                  <b>{fieldNames[k] ?? k}</b>
                  {String(v)}
                </p>{/if}{/each}
            {#if authMode !== "legacy" && fact.kind === "item" && fact.data?.["阶段"] === "REVIEW" && fact.data?.["候选提交"] && picked}
              {#key fact.id + fact.data["候选提交"]}<HumanReview
                  {desk}
                  project={picked.project}
                  item={fact.id.slice("item:".length)}
                  sha={fact.data["候选提交"]}
                />{/key}
            {/if}
          </article>{:else}<p>
            {detail.state === "live" ? "无记录" : titleOf(detail)}
          </p>{/each}
        <p class="muted">未列出的事项没有当前可展示的记录；不代表验收通过。</p>
        <footer>
          <button disabled={!detailPage} onclick={() => detailPage--}
            >上一页</button
          ><button disabled={!detail.meta.more} onclick={() => detailPage++}
            >更多记录</button
          >
        </footer>
      </aside>{/if}
    {#if fullRef}<aside class="detail" aria-label="完整Git引用">
        <div class="panelhead">
          <h2>完整Git引用</h2>
          <button aria-label="关闭Git引用" onclick={() => (fullRef = null)}
            >×</button
          >
        </div>
        <p>{fullRef.label}</p>
        {#if refContent.state === "live" && refContent.rows.length}<pre
            class="requirement-body">{refContent.rows[0].text}</pre>
          <footer>
            <button
              disabled={!refPage}
              onclick={() => changeRefPage(refPage - 1)}>引用上一页</button
            ><span>{refPage + 1}/{refContent.meta.bodyPageCount}</span>
            <button
              disabled={refPage + 1 >= (refContent.meta.bodyPageCount ?? 0)}
              onclick={() => changeRefPage(refPage + 1)}>引用下一页</button
            >
          </footer>
        {:else}<p>{titleOf(refContent)}</p>{/if}
      </aside>{/if}
    <nav class="bottom" aria-label="移动端导航">
      {#each ["tasks", "projects", "agents"] as const as n}<button
          class={{ chosen: nav === n }}
          onclick={() => selectNav(n)}>{names[n]}</button
        >{/each}
    </nav>
  </div>
{/if}
