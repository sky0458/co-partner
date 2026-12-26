<script lang="ts">
  import { Button } from "flowbite-svelte";
  import { initial, type LiveDesk, type Row, type View } from "$lib/live";
  import PrincipalPicker from "$lib/PrincipalPicker.svelte";
  import {
    parseHistoricalBatch,
    readyForPreview,
    historicalStatuses,
    historyStatusLabel,
    type HistoricalBatch,
    type HistoricalProject,
    type HistoricalPreview,
    type HistoricalPreviewResult,
    type HistoricalReceipt,
  } from "$lib/history";
  let {
    desk,
    project,
    onSelect,
    executableProjects,
    mode = "browse",
  }: {
    desk: LiveDesk;
    project: Row | null;
    onSelect: (row: Row | null) => void;
    executableProjects: Row[];
    mode?: "browse" | "import";
  } = $props();
  let projects = $state<View>(initial()),
    me = $state<View>(initial()),
    tasks = $state<View>(initial()),
    detail = $state<View>(initial()),
    projectPage = $state(0),
    page = $state(0),
    filter = $state("ALL"),
    keyword = $state(""),
    search = $state(""),
    selected = $state<string | null>(null),
    archiveReason = $state(""),
    archivePending = $state<{ signature: string; operation_id: string } | null>(
      null,
    ),
    busy = $state(false),
    notice = $state(""),
    batch = $state<HistoricalBatch | null>(null),
    preview = $state<HistoricalPreview | null>(null),
    previewBody = $state(""),
    receipt = $state<HistoricalReceipt | null>(null),
    clock = $state(Date.now());
  const limit = 24;
  const detailRow = $derived(detail.rows[0]);
  const payload = $derived(detailRow?.payload ?? {});
  const trusted = $derived(
    me.state === "live"
      ? ((me.rows[0]?.trustedRepositories ?? []) as string[])
      : [],
  );
  const canArchive = $derived(
    me.state === "live" &&
      !!me.rows[0]?.admin &&
      detail.state === "live" &&
      !!detailRow?.canArchive,
  );
  const liveBatch = $derived(batch ? JSON.stringify(batch) : "");
  const previewCurrent = $derived(
    !!preview && previewBody === liveBatch && preview.expires_at_ms > clock,
  );
  $effect(() => desk.observe({ topic: "manageMe", limit: 1 }, (v) => (me = v)));
  $effect(() => {
    if (mode !== "browse" || project) return;
    projects = initial();
    return desk.observe(
      { topic: "historyProjects", page: projectPage, limit },
      (v) => (projects = v),
    );
  });
  const projectId = $derived(project?.id);
  $effect(() => {
    const key = projectId;
    page = 0;
    selected = null;
    detail = initial();
    archiveReason = "";
    archivePending = null;
    if (!key) tasks = initial();
  });
  $effect(() => {
    const value = keyword;
    const timer = setTimeout(() => {
      const next = value.trim();
      if (search === next) return;
      search = next;
      page = 0;
      selected = null;
      detail = initial();
    }, 220);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    const id = projectId;
    if (mode !== "browse" || !id) return;
    tasks = initial();
    return desk.observe(
      {
        topic: "historyTasks",
        project: id,
        status: filter === "ALL" ? undefined : filter,
        keyword: search || undefined,
        page,
        limit,
      },
      (v) => (tasks = v),
    );
  });
  $effect(() => {
    const id = projectId,
      task = selected;
    detail = initial();
    if (mode !== "browse" || !id || !task) return;
    return desk.observe(
      { topic: "historyDetail", project: id, requirement: task, limit: 1 },
      (v) => (detail = v),
    );
  });
  $effect(() => {
    if (!preview) return;
    clock = Date.now();
    const timer = setInterval(() => (clock = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  const date = (v: unknown) => {
    if (v == null || v === "") return "—";
    const d = new Date(v as string | number);
    return Number.isFinite(d.getTime()) ? d.toLocaleString("zh-CN") : "—";
  };
  const stateText = (v: View) =>
    ({
      loading: "读取中",
      live: "实时回读",
      stale: "缓存 · 正在重连",
      forbidden: "无查看权限",
      error: "读取失败",
      signedOut: "未登录",
    })[v.state];
  function invalidate() {
    preview = null;
    previewBody = "";
    receipt = null;
    notice = "";
  }
  function setMode(p: HistoricalProject, value: string) {
    invalidate();
    if (value === "existing") p.link = { mode: "existing", project_id: "" };
    else if (
      value === "create_trusted" &&
      p.repository_url &&
      trusted.includes(p.repository_url)
    )
      p.link = {
        mode: "create_trusted",
        target_ref: "refs/heads/main",
        policy: {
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
          resource_policy: {
            require_isolated_worktree: true,
            exclusive_keys: [],
          },
        },
      };
    else p.link = { mode: "metadata" };
  }
  let loadEpoch = 0;
  async function load(file: File | undefined) {
    if (!file || busy) return;
    const epoch = ++loadEpoch;
    invalidate();
    batch = null;
    if (file.size > 480 * 1024) {
      notice =
        "文件超过480KiB，请按项目拆分为较小的批次（每批最多20项目、200条任务）。";
      return;
    }
    try {
      const parsed = parseHistoricalBatch(await file.text());
      if (epoch !== loadEpoch) return;
      batch = parsed;
      notice =
        "已载入文件，尚未写入任何历史数据。请逐项确认实际所有者及关联方式。";
    } catch (e) {
      if (epoch === loadEpoch)
        notice =
          e instanceof Error && !(e instanceof SyntaxError)
            ? e.message
            : "无法解析 JSON 文件。";
    }
  }
  async function requestPreview() {
    if (!batch || !readyForPreview(batch) || busy || receipt) return;
    if (
      batch.projects.some(
        (p) =>
          p.link.mode === "create_trusted" &&
          (!p.repository_url || !trusted.includes(p.repository_url)),
      )
    ) {
      notice = "可信仓库授权不再有效，请重新选择关联方式。";
      return;
    }
    const body = JSON.stringify(batch);
    if (new TextEncoder().encode(body).byteLength > 480 * 1024) {
      notice = "实际选定后的规范批次超过480KiB，请拆分后重新预览。";
      return;
    }
    invalidate();
    busy = true;
    try {
      const result: HistoricalPreviewResult = await desk.manage(
        "history-preview",
        JSON.parse(body),
      );
      if (liveBatch !== body) throw Error("输入发生变化，请重新预览");
      if ("alreadyImported" in result) {
        const prior = result.receipt;
        if (
          result.alreadyImported !== true ||
          !prior ||
          prior.batch_id !== batch.batch_id ||
          prior.kind !== "HISTORICAL_IMPORTED" ||
          (prior.receipt_limited
            ? !prior.success || !/^[0-9a-f]{64}$/.test(prior.request_digest)
            : !Array.isArray(prior.projects))
        )
          throw Error("已提交回执缺失或批次不匹配");
        receipt = prior;
        preview = null;
        previewBody = "";
        notice = "此批次已提交，未重复写入。";
        return;
      }
      if (
        !result.preview_id ||
        !result.digest ||
        !Array.isArray(result.projects) ||
        result.expires_at_ms <= Date.now()
      )
        throw Error("预览回执缺失或已经失效");
      preview = result;
      previewBody = body;
      notice = "服务已完成预检；尚未提交数据。";
    } catch (e) {
      notice = e instanceof Error ? e.message : "预览失败";
    } finally {
      busy = false;
    }
  }
  async function commit() {
    if (
      !preview ||
      !previewCurrent ||
      !batch ||
      busy ||
      receipt ||
      preview.expires_at_ms <= Date.now()
    )
      return;
    if (
      !confirm(
        "确认提交该预览对应的历史事实与所选项目关联？历史记录不会变成内部执行、Review 或 DONE。",
      )
    )
      return;
    const body = previewBody;
    const preview_id = preview.preview_id;
    busy = true;
    try {
      receipt = (await desk.manage("history-commit", {
        preview_id,
        batch: JSON.parse(body),
      })) as HistoricalReceipt;
      preview = null;
      previewBody = "";
      notice = "历史补录服务已确认提交。项目列表与详情通过实时连接回读。";
    } catch (e) {
      notice =
        e instanceof Error
          ? e.message
          : "提交结果未确认，请核对后重试同一预览。";
    } finally {
      busy = false;
    }
  }
  async function archive(row: Row) {
    if (
      busy ||
      !canArchive ||
      detail.state !== "live" ||
      !archiveReason.trim() ||
      row.id !== selected
    )
      return;
    const archived = !row.archived;
    if (
      !confirm(
        archived
          ? "确认归档这条历史任务？原事实和证据保留。"
          : "确认恢复该历史任务？",
      )
    )
      return;
    const reason = archiveReason.trim();
    const input = {
      task_id: row.id,
      expected_revision: row.revision,
      archived,
      reason,
    };
    const signature = JSON.stringify(input);
    if (!archivePending || archivePending.signature !== signature)
      archivePending = { signature, operation_id: crypto.randomUUID() };
    busy = true;
    try {
      await desk.manage("history-archive", {
        ...input,
        operation_id: archivePending.operation_id,
      });
      archivePending = null;
      archiveReason = "";
      notice = archived ? "已归档该事实，历史证据仍保留。" : "已恢复历史事实。";
      selected = null;
      detail = initial();
    } catch (e) {
      notice = e instanceof Error ? e.message : "变更未确认";
    } finally {
      busy = false;
    }
  }
  function pickTask(row: Row) {
    selected = row.id;
    archiveReason = "";
    archivePending = null;
    notice = "";
  }
  function matchesExecutable(p: HistoricalProject, row: Row) {
    return (
      (row.slug === p.key || row.key === p.key) &&
      (row.repository === p.repository_url ||
        row.repository_url === p.repository_url)
    );
  }
</script>

<section
  class="admin-card history-desk"
  aria-label={mode === "import" ? "历史补录" : "历史项目"}
>
  {#if mode === "import"}
    <h2>历史项目与任务补录</h2>
    <p>
      导入已有外部事实，不创建运行轮次、内部审阅或交付，也不会自动领取任务。请只上传已审阅且不含秘密的
      JSON。
    </p>
    {#if me.state === "live" && me.rows[0]?.admin}
      <label
        >历史批次 JSON<input
          type="file"
          accept=".json,application/json"
          disabled={busy}
          onchange={(e) => {
            void load(e.currentTarget.files?.[0]);
            e.currentTarget.value = "";
          }}
        /></label
      >
      {#if batch}
        <p>
          批次：<code>{batch.batch_id}</code> · {batch.projects.length} 个项目 · {batch.projects.reduce(
            (sum, p) => sum + p.tasks.length,
            0,
          )} 条任务
        </p>
        <div class="history-import-projects">
          {#each batch.projects as p (p.key)}
            <article class="history-project-config">
              <b>{p.name} <small>({p.key})</small></b>
              <p>
                {p.repository_url ?? "无仓库 metadata"} · {p.tasks.length} 条历史事实
              </p>
              <fieldset disabled={busy || !!receipt}>
                <PrincipalPicker
                  {desk}
                  kind="HUMAN"
                  label={"历史事实的实际所有者：" + p.name}
                  bind:value={
                    () => p.owner_principal_id ?? "",
                    (v) => (p.owner_principal_id = v || null)
                  }
                />
                <label
                  >关联方式
                  <select
                    value={p.link.mode}
                    onchange={(e) => setMode(p, e.currentTarget.value)}
                  >
                    <option value="metadata"
                      >仅历史元数据（默认；不绑定、不执行）</option
                    >
                    <option value="existing">显式关联现有项目</option>
                    <option
                      value="create_trusted"
                      disabled={!p.repository_url ||
                        !trusted.includes(p.repository_url)}
                      >使用已信任仓库建立项目</option
                    >
                  </select>
                </label>
                {#if p.link.mode === "existing"}
                  <label
                    >关联项目
                    <select bind:value={p.link.project_id}>
                      <option value="">选择实际项目</option>
                      {#each executableProjects as r (r.id)}
                        <option value={r.id}
                          >{r.label}{matchesExecutable(p, r)
                            ? " · 标识与仓库匹配"
                            : ""}</option
                        >
                      {/each}
                    </select>
                  </label>
                  <p class="muted">
                    服务会复核标识、仓库和实际 OWNER，拒绝不一致的关联。
                  </p>
                {:else if p.link.mode === "create_trusted"}
                  <label
                    >实际目标分支<input
                      bind:value={p.link.target_ref}
                      required
                    /></label
                  >
                  <p class="muted">
                    采用独立工作树、独立
                    Review、仅手动验收交付的默认安全策略；不会自动执行。
                  </p>
                {/if}
              </fieldset>
              <details>
                <summary>查看文件中的任务（{p.tasks.length}）</summary>
                <ul>
                  {#each p.tasks as t (t.key)}
                    <li>
                      <b>{t.title}</b>
                      <span class="history-badge"
                        >{historyStatusLabel(t.external_status)}</span
                      ><small>{t.source} · {date(t.evidence_at)}</small>
                      <p>{t.notes}</p>
                    </li>
                  {/each}
                </ul>
              </details>
            </article>
          {/each}
        </div>
        {#if !receipt}
          <Button
            disabled={busy || !readyForPreview(batch)}
            onclick={requestPreview}>生成服务端预览</Button
          >
        {/if}
        {#if preview}
          <section class="history-preview" aria-label="服务端历史预览">
            <h3>预览回执</h3>
            <p>校验摘要：<code>{preview.digest}</code></p>
            <p>有效期至：{date(preview.expires_at_ms)}</p>
            {#each preview.projects as p (p.key)}
              <article>
                <b>{p.name}</b>
                <p>
                  {p.create_project
                    ? "将建立已信任项目"
                    : p.linked_project_id
                      ? "将关联现有项目"
                      : "仅历史记录"} · 新任务 {p.new_tasks} · 不变 {p.unchanged_tasks}
                </p>
                <ul>
                  {#each p.tasks as t (t.key)}
                    <li>
                      {t.key} · {t.disposition === "NEW"
                        ? "新增"
                        : "已有相同事实"}
                    </li>
                  {/each}
                </ul>
              </article>
            {/each}
            {#if !previewCurrent}<p role="status">
                预览已过期或输入已变化，请重新生成；不能提交该预览。
              </p>{/if}
            <Button disabled={busy || !previewCurrent} onclick={commit}
              >确认并提交历史补录</Button
            >
          </section>
        {/if}
        {#if receipt}<section class="history-preview" aria-label="历史补录回执">
            <h3>提交完成</h3>
            <p>事务回执：<code>{receipt.batch_id}</code></p>
            {#if receipt.receipt_limited}
              <p>
                已确认该批次成功。委托其他真人 OWNER
                的项目内容不能由此回执读取。
              </p>
              <p>原请求摘要：<code>{receipt.request_digest}</code></p>
            {:else}
              <p>
                新任务：{receipt.new_tasks} · {date(receipt.imported_at_ms)}
              </p>
              <ul>
                {#each receipt.projects as p (p.key)}<li>
                    {p.key} · {p.task_ids.length} 条事实 · {p.linked_project_id
                      ? "已关联"
                      : "未绑定"}
                  </li>{/each}
              </ul>
            {/if}
          </section>{/if}
      {/if}
    {:else}<p>
        {me.state === "live" ? "历史补录仅全局管理员可操作。" : stateText(me)}
      </p>{/if}
  {:else if !project}
    <div class="panelhead">
      <h2>历史项目目录</h2>
      <span class="history-badge">独立历史事实</span>
    </div>
    <p>
      历史项目可以关联正式项目，也可以仅保留元数据。历史任务不是当前可领取需求。
    </p>
    <div class="directory">
      {#each projects.rows as p (p.id)}
        <article class="directory-card">
          <button onclick={() => onSelect(p)}
            ><strong>{p.label}</strong><span>{p.repository ?? "无仓库"}</span
            ><small
              >历史 · {p.bound ? "已关联" : "未绑定"} · {p.count ?? 0} 条 · 归档 {p.archivedCount ??
                0}</small
            ></button
          >
        </article>
      {:else}<p>
          {projects.state === "live" ? "没有历史项目" : stateText(projects)}
        </p>{/each}
    </div>
    <footer>
      <span>{stateText(projects)} · {projects.meta.total ?? 0} 项</span><button
        disabled={projectPage === 0}
        onclick={() => projectPage--}>上一页</button
      ><button
        disabled={(projectPage + 1) * limit >= (projects.meta.total ?? 0)}
        onclick={() => projectPage++}>下一页</button
      >
    </footer>
  {:else}
    <div class="panelhead">
      <h2>{project.label}</h2>
      <button onclick={() => onSelect(null)}>返回历史项目</button>
    </div>
    <p>
      <span class="history-badge"
        >历史 · {project.bound ? "已关联" : "未绑定"}</span
      >
      {project.repository ?? "无仓库"}
    </p>
    <div class="history-filters">
      <label
        >查找历史任务<input
          bind:value={keyword}
          placeholder="任务标题或外部标识"
        /></label
      >
      <label
        >状态<select
          bind:value={filter}
          onchange={() => {
            page = 0;
            selected = null;
          }}
          ><option value="ALL">全部（未归档）</option
          >{#each Object.entries(historicalStatuses) as [k, v]}<option value={k}
              >{v}</option
            >{/each}<option value="ARCHIVED">已归档</option></select
        ></label
      >
    </div>
    {#if tasks.rows.length}
      <div class="tablewrap">
        <table>
          <thead
            ><tr><th>历史任务</th><th>外部状态</th><th>证据时间</th></tr></thead
          ><tbody>
            {#each tasks.rows as row (row.id)}
              <tr class={{ selected: selected === row.id }}
                ><td
                  ><button class="tasktitle" onclick={() => pickTask(row)}
                    >{row.label}</button
                  ><small>{row.key}</small></td
                ><td
                  ><span class="history-badge"
                    >{historyStatusLabel(row.status)}</span
                  >{row.archived ? " · 已归档" : ""}</td
                ><td>{date(row.evidenceAt)}</td></tr
              >
            {/each}
          </tbody>
        </table>
      </div>
    {:else}<p>
        {tasks.state === "live" ? "没有匹配的历史任务" : stateText(tasks)}
      </p>{/if}
    <footer>
      <span>{stateText(tasks)} · {tasks.meta.total ?? 0} 条</span><button
        disabled={!page}
        onclick={() => {
          page--;
          selected = null;
        }}>上一页</button
      ><button
        disabled={(page + 1) * limit >= (tasks.meta.total ?? 0)}
        onclick={() => {
          page++;
          selected = null;
        }}>下一页</button
      >
    </footer>
    {#if selected}
      <section class="history-detail" aria-label="历史任务详情">
        <div class="panelhead">
          <h3>历史事实与证据</h3>
          <button onclick={() => (selected = null)}>关闭详情</button>
        </div>
        {#if detailRow}
          <h4>{detailRow.label ?? payload.title}</h4>
          <p>
            <span class="history-badge"
              >{historyStatusLabel(
                detailRow.status ?? payload.external_status,
              )}</span
            >
            {detailRow.archived ? "已归档" : ""}
          </p>
          <dl>
            <dt>外部标识</dt>
            <dd>{detailRow.key ?? payload.key ?? "—"}</dd>
            <dt>完成时间（有证据时）</dt>
            <dd>{date(payload.completed_at ?? detailRow.completedAt)}</dd>
            <dt>证据时间</dt>
            <dd>{date(payload.evidence_at ?? detailRow.evidenceAt)}</dd>
            <dt>证据来源</dt>
            <dd>{payload.source ?? "—"}</dd>
            <dt>来源 URL</dt>
            <dd>{payload.source_url ?? "—"}</dd>
            <dt>Git SHA</dt>
            <dd>{payload.commit_sha ?? "—"}</dd>
            <dt>CI URL</dt>
            <dd>{payload.ci_url ?? "—"}</dd>
            <dt>边界与未验证项</dt>
            <dd>{payload.notes ?? "—"}</dd>
            <dt>补录时间</dt>
            <dd>{date(detailRow.importedAt)}</dd>
            <dt>补录主体</dt>
            <dd>{detailRow.importedBy ?? "—"}</dd>
          </dl>
          <details>
            <summary>批次与归档审计</summary>
            <pre>{JSON.stringify(
                {
                  batch: detailRow.batch,
                  archiveEvents: detailRow.archiveEvents ?? [],
                },
                null,
                2,
              )}</pre>
          </details>
          {#if canArchive}
            <label
              >归档/恢复理由<input
                bind:value={archiveReason}
                maxlength="1000"
              /></label
            ><Button
              disabled={busy ||
                !archiveReason.trim() ||
                detail.state !== "live"}
              onclick={() => archive(detailRow)}
              >{detailRow.archived ? "恢复历史任务" : "归档历史任务"}</Button
            >
          {/if}
        {:else}<p>{stateText(detail)}</p>{/if}
      </section>
    {/if}
  {/if}
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}
</section>

<style>
  .history-desk {
    display: grid;
    gap: 14px;
  }
  .history-import-projects {
    display: grid;
    gap: 10px;
  }
  .history-project-config,
  .history-preview,
  .history-detail {
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 14px;
    display: grid;
    gap: 8px;
    min-width: 0;
  }
  .history-project-config fieldset,
  .history-filters {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 10px;
  }
  .history-project-config fieldset > *,
  .history-filters > * {
    flex: 1 1 190px;
    min-width: 0;
  }
  small {
    color: var(--sub);
  }
  .history-badge {
    display: inline-block;
    border-radius: 9px;
    background: var(--wash);
    color: var(--accent);
    padding: 2px 9px;
    font-size: 12px;
  }
  .history-desk ul {
    margin: 6px 0;
    padding-left: 24px;
    list-style: disc;
  }
  .history-desk li {
    margin-bottom: 5px;
    overflow-wrap: anywhere;
  }
  .history-desk li > small {
    display: block;
  }
  .history-detail dl {
    display: grid;
    grid-template-columns: minmax(85px, 1fr) minmax(0, 3fr);
    gap: 7px;
  }
  .history-detail dt {
    color: var(--sub);
  }
  .history-detail dd,
  code,
  pre {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .history-detail pre {
    max-height: 280px;
    overflow: auto;
  }
</style>
