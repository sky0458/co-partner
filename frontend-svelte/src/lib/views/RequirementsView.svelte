<script lang="ts">
  import {
    initial,
    type LiveDesk,
    type Query,
    type Row,
    type View,
  } from "$lib/live";
  import {
    PIPELINE_STAGES,
    REQ_STATUS_LABEL,
    WORK_STATE_LABEL,
    colorFor,
    exactTime,
    priorityInfo,
    relativeTime,
    reqBadgeTone,
    workBadgeTone,
  } from "$lib/labels";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    desk,
    projects,
    executors,
    selectedRequirementId,
    onSelectRequirement,
    onNewRequirement,
    onLoadedRows,
  }: {
    desk: LiveDesk;
    projects: Row[];
    executors: Row[];
    selectedRequirementId: string | null;
    onSelectRequirement: (projectId: string, requirementId: string) => void;
    onNewRequirement: (defaultProjectId?: string) => void;
    onLoadedRows?: (rows: Row[]) => void;
  } = $props();

  let viewMode = $state<"board" | "list">("board");
  let projectFilter = $state("");
  let agentFilter = $state("");
  let statusFilter = $state("");
  let priorityBand = $state<"" | "HIGH" | "MEDIUM" | "LOW">("");
  let includeArchived = $state(false);
  let sort = $state<Query["sort"]>("recent");
  let keyword = $state("");
  let search = $state("");
  let page = $state(0);
  const LIST_LIMIT = 24;
  const BOARD_LIMIT = 40;

  let tasks = $state<View>(initial());
  let expandedStage = $state<Query["stage"] | null>(null);
  let expandedLimit = $state(80);
  let stageExtra = $state<View>(initial());

  // Brief card update highlight tracking (non-reactive prev map -> reactive flashed set)
  let prevStamps = new Map<string, string>();
  let flashed = $state<Set<string>>(new Set());

  // A settled search must not impose its full slow-link delay on the next edit.
  // At most one new search per 40 ms (two WS control frames); when a query is
  // outstanding, coalesce for up to 75 ms. No result is cached across terms/users.
  let lastSearchAt = -Infinity;
  let searchPending = $state(false);
  $effect(() => {
    const val = keyword.trim();
    if (val === search) return;
    const apply = () => {
      if (keyword.trim() !== val) return;
      lastSearchAt = performance.now();
      searchPending = true;
      search = val;
      page = 0;
      expandedStage = null;
    };
    const remaining =
      (searchPending ? 75 : 40) - (performance.now() - lastSearchAt);
    if (remaining <= 0) {
      apply();
      return;
    }
    const timer = setTimeout(apply, remaining);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const q: Query = {
      topic: "tasks",
      project: projectFilter || undefined,
      agent: agentFilter || undefined,
      status: statusFilter || undefined,
      priorityBand: priorityBand || undefined,
      includeArchived: includeArchived || undefined,
      board: viewMode === "board" ? true : undefined,
      keyword: search || undefined,
      page: viewMode === "board" ? 0 : page,
      limit: viewMode === "board" ? BOARD_LIMIT : LIST_LIMIT,
      sort,
    };
    return desk.observe(q, (v) => {
      if (v.state === "live" || v.state === "error") searchPending = false;
      if (v.state === "live" && prevStamps.size > 0) {
        const newlyChanged: string[] = [];
        for (const r of v.rows) {
          const stamp = `${r.updated}:${r.stage}:${r.status}:${r.workState ?? ""}:${r.attention}`;
          const prev = prevStamps.get(r.id);
          if (prev !== undefined && prev !== stamp) {
            newlyChanged.push(r.id);
          }
        }
        if (newlyChanged.length > 0 && newlyChanged.length <= 12) {
          flashed = new Set([...flashed, ...newlyChanged]);
          setTimeout(() => {
            const next = new Set(flashed);
            for (const id of newlyChanged) next.delete(id);
            flashed = next;
          }, 1800);
        }
      }
      if (v.state === "live") {
        prevStamps = new Map(
          v.rows.map((r) => [
            r.id,
            `${r.updated}:${r.stage}:${r.status}:${r.workState ?? ""}:${r.attention}`,
          ]),
        );
      }
      tasks = v;
      onLoadedRows?.(v.rows);
    });
  });

  $effect(() => {
    const stage = expandedStage;
    if (viewMode !== "board" || !stage) {
      stageExtra = initial();
      return;
    }
    return desk.observe(
      {
        topic: "tasks",
        project: projectFilter || undefined,
        agent: agentFilter || undefined,
        status: statusFilter || undefined,
        priorityBand: priorityBand || undefined,
        includeArchived: includeArchived || undefined,
        stage,
        keyword: search || undefined,
        page: 0,
        limit: expandedLimit,
        sort,
      },
      (v) => {
        stageExtra = v;
      },
    );
  });

  const hasFilters = $derived(
    !!(
      projectFilter ||
      agentFilter ||
      statusFilter ||
      priorityBand ||
      includeArchived ||
      keyword.trim()
    ),
  );

  function clearFilters() {
    projectFilter = "";
    agentFilter = "";
    statusFilter = "";
    priorityBand = "";
    includeArchived = false;
    keyword = "";
    search = "";
    page = 0;
    expandedStage = null;
  }

  const counts = $derived(tasks.meta.counts ?? {});
  const stageCounts = $derived(tasks.meta.stageCounts ?? {});
  const allTotal = $derived(
    Object.values(counts).reduce((sum, n) => sum + Number(n || 0), 0),
  );

  const groupedByStage = $derived.by(() => {
    const map: Record<string, Row[]> = {
      TODO: [],
      DEVELOP: [],
      VALIDATE: [],
      REVIEW: [],
      DELIVER: [],
      DONE: [],
    };
    for (const r of tasks.rows) {
      const st = String(r.stage ?? "TODO");
      if (map[st]) map[st].push(r);
      else map.TODO.push(r);
    }
    if (
      expandedStage &&
      stageExtra.state === "live" &&
      stageExtra.rows.length
    ) {
      map[expandedStage] = stageExtra.rows;
    }
    return map;
  });

  function loadMoreStage(stage: Query["stage"]) {
    if (expandedStage === stage) {
      expandedLimit = Math.min(100, expandedLimit + 40);
    } else {
      expandedStage = stage;
      expandedLimit = 80;
    }
  }

  function statusErrorText(v: View): string {
    if (v.errorCode === "OBSERVATION_BUSY") {
      return "服务正在处理其他观察请求，请稍后点击重试。";
    }
    if (v.errorCode === "LIMIT_EXCEEDED") {
      return "本次观察超过读取预算，请缩小筛选范围后重试。";
    }
    return "实时读取失败，请重试。";
  }

  const metricTabs = $derived([
    { key: "", label: "全部", val: allTotal },
    { key: "DRAFT", label: "草稿", val: counts.DRAFT ?? 0 },
    { key: "READY", label: "待执行", val: counts.READY ?? 0 },
    { key: "ACTIVE", label: "进行中", val: counts.ACTIVE ?? 0 },
    { key: "ATTENTION", label: "需要关注", val: tasks.meta.attention ?? 0 },
    { key: "DONE", label: "已完成", val: counts.DONE ?? 0 },
    {
      key: "EXTERNAL_COMPLETED",
      label: "外部完成",
      val: counts.EXTERNAL_COMPLETED ?? 0,
    },
    { key: "SUPERSEDED", label: "已被替代", val: counts.SUPERSEDED ?? 0 },
  ]);
</script>

<div class="page-h">
  <div>
    <h1>需求</h1>
    <p>按执行流水线实时追踪各项目需求、阻塞点与验收交付状态。</p>
  </div>
  <div class="acts">
    <div class="seg" role="group" aria-label="视图切换">
      <button
        type="button"
        class:on={viewMode === "board"}
        onclick={() => {
          viewMode = "board";
          page = 0;
        }}
      >
        <Icon name="board" size={14} /> 看板
      </button>
      <button
        type="button"
        class:on={viewMode === "list"}
        onclick={() => {
          viewMode = "list";
          expandedStage = null;
          page = 0;
        }}
      >
        <Icon name="list" size={14} /> 列表
      </button>
    </div>
    <button
      type="button"
      class="btn pri"
      onclick={() => onNewRequirement(projectFilter || undefined)}
    >
      <Icon name="plus" size={14} /> 新建需求
    </button>
  </div>
</div>

<div class="metrics" aria-label="当前筛选统计">
  {#each metricTabs as m (m.key)}
    <button
      type="button"
      class="metric"
      class:on={statusFilter === m.key}
      onclick={() => {
        statusFilter = statusFilter === m.key ? "" : m.key;
        page = 0;
        expandedStage = null;
      }}
    >
      <b>{m.val}</b>
      <span>{m.label}</span>
    </button>
  {/each}
</div>

<div class="filters">
  <input
    class="inp"
    style="width: 220px;"
    placeholder="搜索标题或外部编号…"
    aria-label="搜索需求"
    bind:value={keyword}
  />
  <select
    class="inp"
    aria-label="按项目筛选"
    bind:value={projectFilter}
    onchange={() => {
      page = 0;
      expandedStage = null;
    }}
  >
    <option value="">全部项目</option>
    {#each projects as p (p.id)}
      <option value={p.id}>{p.label}</option>
    {/each}
  </select>
  <select
    class="inp"
    aria-label="按代理筛选"
    bind:value={agentFilter}
    onchange={() => {
      page = 0;
      expandedStage = null;
    }}
  >
    <option value="">全部代理</option>
    {#each executors as a (a.id)}
      <option value={a.id}>{a.label}</option>
    {/each}
  </select>
  <select
    class="inp"
    aria-label="按优先级筛选"
    bind:value={priorityBand}
    onchange={() => {
      page = 0;
      expandedStage = null;
    }}
  >
    <option value="">全部优先级</option>
    <option value="HIGH">高优先级 (≥70)</option>
    <option value="MEDIUM">中优先级 (40–69)</option>
    <option value="LOW">低优先级 (&lt;40)</option>
  </select>
  <select
    class="inp"
    aria-label="排序方式"
    bind:value={sort}
    onchange={() => {
      page = 0;
      expandedStage = null;
    }}
  >
    <option value="recent">最近更新</option>
    <option value="priority">按优先级</option>
    <option value="title">按标题</option>
  </select>
  <label class="chk">
    <input
      type="checkbox"
      bind:checked={includeArchived}
      onchange={() => {
        page = 0;
        expandedStage = null;
      }}
    />
    显示已归档
  </label>
  {#if hasFilters}
    <button type="button" class="btn ghost sm" onclick={clearFilters}>
      清除筛选
    </button>
  {/if}
</div>

{#if tasks.state === "error"}
  <div class="callout bad">
    <Icon name="alert" size={16} />
    <div class="grow">{statusErrorText(tasks)}</div>
    <button type="button" class="btn sm" onclick={() => desk.retryErrors()}>
      重试读取
    </button>
  </div>
{:else if tasks.state === "forbidden"}
  <div class="callout bad">
    <Icon name="alert" size={16} />
    <div class="grow">当前账号无权观察该范围的需求列表。</div>
  </div>
{:else if viewMode === "board"}
  <div class="small muted mb0">
    看板按当前阶段分组；既有运行仍按冻结流程执行。
  </div>
  <div class="board" data-testid="requirements-board">
    {#each PIPELINE_STAGES as st (st.key)}
      {@const colRows = groupedByStage[st.key] ?? []}
      {@const colTotal = stageCounts[st.key] ?? colRows.length}
      <section class="col" aria-label={st.label}>
        <div class="col-h">
          <span>{st.label}</span>
          {#if st.hint}
            <span class="small faint" style="font-weight:400;">{st.hint}</span>
          {/if}
          <span class="n" style="margin-left:auto;">{colTotal}</span>
        </div>
        <div class="col-b">
          {#if tasks.state === "loading" && colRows.length === 0}
            <div class="empty">加载中…</div>
          {:else if colRows.length === 0}
            <div class="empty">暂无</div>
          {:else}
            {#each colRows as row (row.id)}
              {@const pri = priorityInfo(row.priority)}
              {@const isAttnBad =
                Boolean(row.reconcile) || row.workState === "BLOCKED"}
              {@const isAttn = Boolean(row.attention) && !isAttnBad}
              <button
                type="button"
                class="card"
                data-requirement-id={row.id}
                class:sel={selectedRequirementId === row.id}
                class:attn={isAttn}
                class:attn-bad={isAttnBad}
                class:flash={flashed.has(row.id)}
                onclick={() => onSelectRequirement(row.projectId, row.id)}
              >
                <div class="m">
                  <span class="small muted">{row.project}</span>
                  {#if Boolean(row.archived)}
                    <span class="bd">已归档</span>
                  {/if}
                  <span class={`r ${pri.cls}`} title={`优先级 ${pri.num}`}>
                    <Icon name="flag" size={11} />
                    {pri.label}
                  </span>
                </div>
                <div class="t">{row.title}</div>
                <div class="m">
                  {#if Boolean(row.reconcile)}
                    <span class="bd bad">待对账</span>
                  {:else if Number(row.openDecisions ?? 0) > 0}
                    <span class="bd warn">待决策</span>
                  {:else if row.workState}
                    <span class={`bd ${workBadgeTone(row.workState)}`}>
                      {WORK_STATE_LABEL[row.workState] ?? row.workState}
                    </span>
                  {:else}
                    <span class={`bd ${reqBadgeTone(row.status)}`}>
                      {REQ_STATUS_LABEL[row.status] ?? row.status}
                    </span>
                  {/if}

                  {#if Array.isArray(row.agents) && row.agents.length > 0}
                    <span
                      class="avs"
                      title={row.agents.map((a: any) => a.label).join("、")}
                    >
                      {#each row.agents.slice(0, 3) as a (a.id)}
                        <span class="av" style="background:{colorFor(a.id)};">
                          {String(a.label ?? "?")
                            .slice(0, 1)
                            .toUpperCase()}
                        </span>
                      {/each}
                    </span>
                  {/if}
                  <span class="r small faint" title={exactTime(row.updated)}>
                    {relativeTime(row.updated)}
                  </span>
                </div>
              </button>
            {/each}

            {#if colRows.length < colTotal && colRows.length < 100}
              <button
                type="button"
                class="btn ghost sm"
                style="justify-content:center;"
                onclick={() => loadMoreStage(st.key)}
              >
                加载更多（{colRows.length} / {colTotal}）
              </button>
            {/if}
          {/if}
        </div>
      </section>
    {/each}
  </div>
{:else}
  <div class="panel" data-testid="requirements-list">
    {#if tasks.state === "loading" && tasks.rows.length === 0}
      <div class="empty">正在读取需求列表…</div>
    {:else if tasks.rows.length === 0}
      <div class="empty">当前筛选条件下没有需求。</div>
    {:else}
      <table class="tb">
        <thead>
          <tr>
            <th>需求</th>
            <th>项目</th>
            <th>优先级</th>
            <th>阶段 / 状态</th>
            <th>参与代理</th>
            <th>更新时间</th>
          </tr>
        </thead>
        <tbody>
          {#each tasks.rows as row (row.id)}
            {@const pri = priorityInfo(row.priority)}
            <tr
              class="click"
              onclick={() => onSelectRequirement(row.projectId, row.id)}
            >
              <td>
                <div style="font-weight:550;">
                  <button
                    type="button"
                    class="tasktitle"
                    style="border:0; background:none; padding:0; cursor:pointer; text-align:left; font-weight:550;"
                    onclick={(e) => {
                      e.stopPropagation();
                      onSelectRequirement(row.projectId, row.id);
                    }}
                  >
                    {row.title}
                  </button>
                  {#if Boolean(row.archived)}
                    <span class="bd" style="margin-left:6px;">已归档</span>
                  {/if}
                </div>
                <div class="small faint mono">{String(row.id).slice(0, 8)}</div>
              </td>
              <td class="small">{row.project}</td>
              <td>
                <span class={pri.cls}>
                  <Icon name="flag" size={12} />
                  {pri.label} ({pri.num})
                </span>
              </td>
              <td>
                <span class={`bd ${reqBadgeTone(row.status)}`}>
                  {REQ_STATUS_LABEL[row.status] ?? row.status}
                </span>
                {#if row.workState}
                  <span
                    class={`bd ${workBadgeTone(row.workState)}`}
                    style="margin-left:4px;"
                  >
                    {WORK_STATE_LABEL[row.workState] ?? row.workState}
                  </span>
                {/if}
                {#if Boolean(row.reconcile)}
                  <span class="bd bad" style="margin-left:4px;">待对账</span>
                {:else if Number(row.openDecisions ?? 0) > 0}
                  <span class="bd warn" style="margin-left:4px;">待决策</span>
                {/if}
              </td>
              <td>
                {#if Array.isArray(row.agents) && row.agents.length > 0}
                  <span class="small muted">
                    {row.agents.map((a: any) => a.label).join("、")}
                  </span>
                {:else}
                  <span class="small faint">—</span>
                {/if}
              </td>
              <td class="small muted" title={exactTime(row.updated)}>
                {relativeTime(row.updated)}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
      <div
        class="ph"
        style="border-top:1px solid var(--line); border-bottom:0;"
      >
        <span class="small muted">
          共 {tasks.meta.total ?? tasks.rows.length} 条 · 第 {page + 1} 页
        </span>
        <div class="r">
          <button
            type="button"
            class="btn sm"
            disabled={page === 0}
            onclick={() => page--}
          >
            上一页
          </button>
          <button
            type="button"
            class="btn sm"
            disabled={(page + 1) * LIST_LIMIT >= (tasks.meta.total ?? 0)}
            onclick={() => page++}
          >
            下一页
          </button>
        </div>
      </div>
    {/if}
  </div>
{/if}
