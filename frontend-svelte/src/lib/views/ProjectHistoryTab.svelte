<script lang="ts">
  import { initial, type LiveDesk, type Row, type View } from "$lib/live";
  import {
    historicalStatuses,
    historyStatusLabel,
    parseHistoricalBatch,
    readyForPreview,
    type HistoricalBatch,
    type HistoricalPreview,
    type HistoricalPreviewResult,
    type HistoricalProject,
    type HistoricalReceipt,
  } from "$lib/history";
  import { defaultPolicyPreset } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Modal from "$lib/ui/Modal.svelte";

  let {
    desk,
    projectId = null,
    projectSlug = "",
    executableProjects,
    trustedRepositories = [],
    ownerPrincipalId,
    isAdmin,
    importOpen = false,
    onCloseImport,
    onOpenImport,
  }: {
    desk: LiveDesk;
    projectId?: string | null;
    projectSlug?: string;
    executableProjects: Row[];
    trustedRepositories?: string[];
    ownerPrincipalId: string;
    isAdmin: boolean;
    importOpen?: boolean;
    onCloseImport?: () => void;
    onOpenImport?: () => void;
  } = $props();

  let historyProjects = $state<View>(initial());
  let selectedHistoryProject = $state<string>("");
  let tasks = $state<View>(initial());
  let detail = $state<View>(initial());
  let filter = $state("ALL");
  let keyword = $state("");
  let search = $state("");
  let page = $state(0);
  let selectedTaskId = $state<string | null>(null);
  let archiveReason = $state("");
  let busy = $state(false);
  const LIMIT = 24;

  // Import wizard state
  let importStep = $state<1 | 2 | 3>(1);
  let batch = $state<HistoricalBatch | null>(null);
  let preview = $state<HistoricalPreview | null>(null);
  let previewBody = $state("");
  let receipt = $state<HistoricalReceipt | null>(null);
  let importNotice = $state("");
  let importBusy = $state(false);
  let clock = $state(Date.now());

  $effect(() => {
    return desk.observe({ topic: "historyProjects", limit: 100 }, (v) => {
      historyProjects = v;
      if (v.state === "live" && !selectedHistoryProject && v.rows.length > 0) {
        const linked = projectId
          ? v.rows.find(
              (hp) =>
                hp.linkedProjectId === projectId ||
                hp.projectId === projectId ||
                (projectSlug && hp.key === projectSlug),
            )
          : null;
        selectedHistoryProject = linked?.id ?? (projectId ? "" : v.rows[0].id);
      }
    });
  });

  $effect(() => {
    const val = keyword;
    const t = setTimeout(() => {
      const next = val.trim();
      if (search !== next) {
        search = next;
        page = 0;
        selectedTaskId = null;
      }
    }, 220);
    return () => clearTimeout(t);
  });

  $effect(() => {
    const hpid = selectedHistoryProject;
    if (!hpid) {
      tasks = initial();
      return;
    }
    return desk.observe(
      {
        topic: "historyTasks",
        project: hpid,
        status: filter === "ALL" ? undefined : filter,
        keyword: search || undefined,
        page,
        limit: LIMIT,
      },
      (v) => {
        tasks = v;
      },
    );
  });

  $effect(() => {
    const hpid = selectedHistoryProject;
    const tid = selectedTaskId;
    if (!hpid || !tid) {
      detail = initial();
      return;
    }
    return desk.observe(
      { topic: "historyDetail", project: hpid, requirement: tid, limit: 1 },
      (v) => {
        detail = v;
      },
    );
  });

  $effect(() => {
    if (!preview) return;
    clock = Date.now();
    const timer = setInterval(() => (clock = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (importOpen) {
      importStep = 1;
      batch = null;
      preview = null;
      previewBody = "";
      receipt = null;
      importNotice = "";
      importBusy = false;
    }
  });

  const detailRow = $derived(detail.rows[0] ?? null);
  const payload = $derived(detailRow?.payload ?? {});
  const liveBatch = $derived(batch ? JSON.stringify(batch) : "");
  const previewCurrent = $derived(
    !!preview && previewBody === liveBatch && preview.expires_at_ms > clock,
  );

  function fmtDate(v: unknown) {
    if (v == null || v === "") return "—";
    const d = new Date(v as string | number);
    return Number.isFinite(d.getTime()) ? d.toLocaleString("zh-CN") : "—";
  }

  async function toggleHistoryArchive(row: Row) {
    if (busy || !archiveReason.trim()) return;
    const nextArchived = !Boolean(row.archived);
    const reason = archiveReason.trim();
    busy = true;
    try {
      const res = await desk.manage("history-archive", {
        task_id: row.id,
        expected_revision: String(row.revision),
        archived: nextArchived,
        reason,
        operation_id: crypto.randomUUID(),
      });
      archiveReason = "";
      const nextRev = String(res?.revision ?? Number(row.revision) + 1);
      feedback.toast(
        nextArchived ? "已归档该历史记录（原证据保留）" : "已恢复该历史记录",
        {
          undo: async () => {
            await desk.manage("history-archive", {
              task_id: row.id,
              expected_revision: nextRev,
              archived: !nextArchived,
              reason: "撤销历史归档操作",
              operation_id: crypto.randomUUID(),
            });
            feedback.toast(nextArchived ? "已撤销归档" : "已恢复归档状态");
          },
        },
      );
      selectedTaskId = null;
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "操作失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function loadFile(file: File | undefined) {
    if (!file || importBusy) return;
    preview = null;
    previewBody = "";
    receipt = null;
    importNotice = "";
    if (file.size > 480 * 1024) {
      importNotice =
        "文件超过 480KiB，请按项目拆分为较小批次（每批最多 20 项目、200 条任务）。";
      return;
    }
    try {
      const parsed = parseHistoricalBatch(await file.text());
      // Default each imported project's owner to current single-admin principal
      for (const p of parsed.projects) {
        p.owner_principal_id = ownerPrincipalId;
      }
      batch = parsed;
      importStep = 2;
    } catch (err) {
      importNotice =
        err instanceof Error && !(err instanceof SyntaxError)
          ? err.message
          : "无法解析 JSON 文件。";
    }
  }

  function setLinkMode(p: HistoricalProject, mode: string) {
    preview = null;
    previewBody = "";
    if (mode === "existing") {
      const match = executableProjects.find(
        (ep) => ep.slug === p.key && ep.repository === p.repository_url,
      );
      p.link = { mode: "existing", project_id: match?.id ?? "" };
    } else if (
      mode === "create_trusted" &&
      p.repository_url &&
      trustedRepositories.includes(p.repository_url)
    ) {
      p.link = {
        mode: "create_trusted",
        target_ref: "refs/heads/main",
        policy: defaultPolicyPreset(false),
      };
    } else {
      p.link = { mode: "metadata" };
    }
  }

  async function runPreview() {
    if (!batch || !readyForPreview(batch) || importBusy) return;
    const body = JSON.stringify(batch);
    if (new TextEncoder().encode(body).byteLength > 480 * 1024) {
      importNotice = "批次体积超过 480KiB，请拆分后再预览。";
      return;
    }
    importBusy = true;
    importNotice = "";
    try {
      const result: HistoricalPreviewResult = await desk.manage(
        "history-preview",
        JSON.parse(body),
      );
      if ("alreadyImported" in result) {
        receipt = result.receipt;
        preview = null;
        previewBody = "";
        importStep = 3;
        importNotice = "该批次此前已导入，未重复写入。";
        return;
      }
      preview = result;
      previewBody = body;
      importStep = 3;
    } catch (err) {
      importNotice = err instanceof Error ? err.message : "预检失败";
    } finally {
      importBusy = false;
    }
  }

  function confirmCommit() {
    if (!preview || !previewCurrent || importBusy) return;
    feedback.ask({
      title: "确认提交历史补录",
      body: "历史事实将独立入库，不会变成当前可执行需求、审阅或 DONE 状态。确认写入？",
      confirmLabel: "确认提交",
      onConfirm: async () => {
        importBusy = true;
        try {
          receipt = (await desk.manage("history-commit", {
            preview_id: preview!.preview_id,
            batch: JSON.parse(previewBody),
          })) as HistoricalReceipt;
          preview = null;
          previewBody = "";
          feedback.toast("历史补录已提交");
        } finally {
          importBusy = false;
        }
      },
    });
  }
</script>

<div class="panel">
  <div class="ph">
    <h3>历史事实记录</h3>
    <span class="bd">只读归档，不触发执行</span>
    <div class="r">
      {#if historyProjects.rows.length > 0}
        <select
          class="inp"
          style="height:30px; padding:2px 8px;"
          aria-label="选择历史项目"
          bind:value={selectedHistoryProject}
          onchange={() => {
            page = 0;
            selectedTaskId = null;
          }}
        >
          {#if !selectedHistoryProject}
            <option value="">选择历史项目目录…</option>
          {/if}
          {#each historyProjects.rows as hp (hp.id)}
            <option value={hp.id}>
              {hp.label}（{hp.count ?? 0} 条{hp.bound ? " · 已关联" : ""}）
            </option>
          {/each}
        </select>
      {/if}
      {#if isAdmin && onOpenImport}
        <button type="button" class="btn pri sm" onclick={onOpenImport}>
          <Icon name="plus" size={12} /> 补录导入
        </button>
      {/if}
    </div>
  </div>

  {#if !selectedHistoryProject}
    <div class="empty">
      {historyProjects.rows.length === 0
        ? "尚未导入任何历史记录。"
        : "当前项目未关联历史记录，可在右上角下拉框切换查看其他历史项目，或点击「补录导入」。"}
    </div>
  {:else}
    <div class="pb" style="padding-bottom: 0;">
      <div class="filters">
        <input
          class="inp"
          style="width:220px;"
          placeholder="搜索历史任务标题或标识…"
          aria-label="搜索历史任务"
          bind:value={keyword}
        />
        <select
          class="inp"
          aria-label="按历史状态筛选"
          bind:value={filter}
          onchange={() => {
            page = 0;
            selectedTaskId = null;
          }}
        >
          <option value="ALL">全部（未归档）</option>
          {#each Object.entries(historicalStatuses) as [k, v] (k)}
            <option value={k}>{v}</option>
          {/each}
          <option value="ARCHIVED">已归档</option>
        </select>
      </div>
    </div>

    {#if tasks.state === "loading" && tasks.rows.length === 0}
      <div class="empty">正在读取历史任务…</div>
    {:else if tasks.rows.length === 0}
      <div class="empty">没有匹配的历史记录。</div>
    {:else}
      <table class="tb">
        <thead>
          <tr>
            <th>历史任务</th>
            <th>外部状态</th>
            <th>证据时间</th>
          </tr>
        </thead>
        <tbody>
          {#each tasks.rows as row (row.id)}
            <tr class="click" onclick={() => (selectedTaskId = row.id)}>
              <td>
                <div style="font-weight:550;">{row.label}</div>
                <div class="small faint mono">{row.key}</div>
              </td>
              <td>
                <span class="bd">{historyStatusLabel(row.status)}</span>
                {#if Boolean(row.archived)}
                  <span class="bd warn" style="margin-left:4px;">已归档</span>
                {/if}
              </td>
              <td class="small muted">{fmtDate(row.evidenceAt)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      <div
        class="ph"
        style="border-top:1px solid var(--line); border-bottom:0;"
      >
        <span class="small muted"
          >共 {tasks.meta.total ?? tasks.rows.length} 条</span
        >
        <div class="r">
          <button
            type="button"
            class="btn sm"
            disabled={page === 0}
            onclick={() => {
              page--;
              selectedTaskId = null;
            }}
          >
            上一页
          </button>
          <button
            type="button"
            class="btn sm"
            disabled={(page + 1) * LIMIT >= (tasks.meta.total ?? 0)}
            onclick={() => {
              page++;
              selectedTaskId = null;
            }}
          >
            下一页
          </button>
        </div>
      </div>
    {/if}
  {/if}
</div>

{#if selectedTaskId}
  <Modal
    title="历史事实与证据详情"
    wide
    onClose={() => (selectedTaskId = null)}
  >
    {#if detailRow}
      <div class="row" style="margin-bottom:12px;">
        <strong style="font-size:15px;"
          >{detailRow.label ?? payload.title}</strong
        >
        <span class="bd"
          >{historyStatusLabel(
            detailRow.status ?? payload.external_status,
          )}</span
        >
        {#if Boolean(detailRow.archived)}
          <span class="bd warn">已归档</span>
        {/if}
      </div>
      <dl class="kv">
        <dt>外部标识</dt>
        <dd class="mono">{detailRow.key ?? payload.key ?? "—"}</dd>
        <dt>完成时间</dt>
        <dd>{fmtDate(payload.completed_at ?? detailRow.completedAt)}</dd>
        <dt>证据时间</dt>
        <dd>{fmtDate(payload.evidence_at ?? detailRow.evidenceAt)}</dd>
        <dt>证据来源</dt>
        <dd>{payload.source ?? "—"}</dd>
        <dt>来源 URL</dt>
        <dd class="mono">{payload.source_url ?? "—"}</dd>
        <dt>Git SHA</dt>
        <dd class="mono">{payload.commit_sha ?? "—"}</dd>
        <dt>CI URL</dt>
        <dd class="mono">{payload.ci_url ?? "—"}</dd>
        <dt>边界说明</dt>
        <dd>{payload.notes || "—"}</dd>
        <dt>补录信息</dt>
        <dd>{fmtDate(detailRow.importedAt)} · {detailRow.importedBy ?? "—"}</dd>
      </dl>

      <details class="adv">
        <summary>批次与归档审计 JSON</summary>
        <pre
          class="mono"
          style="max-height:220px; overflow:auto; margin:8px 0 0; white-space:pre-wrap;">{JSON.stringify(
            {
              batch: detailRow.batch,
              archiveEvents: detailRow.archiveEvents ?? [],
            },
            null,
            2,
          )}</pre>
      </details>

      {#if isAdmin && Boolean(detailRow.canArchive)}
        <div class="row mt16" style="align-items:flex-end;">
          <div class="field mb0" style="flex:1;">
            <label for="cp-hist-arch-reason">归档 / 恢复理由</label>
            <input
              id="cp-hist-arch-reason"
              class="inp"
              maxlength="1000"
              bind:value={archiveReason}
              placeholder="输入变更原因"
            />
          </div>
          <button
            type="button"
            class="btn"
            disabled={busy || !archiveReason.trim()}
            onclick={() => toggleHistoryArchive(detailRow)}
          >
            {Boolean(detailRow.archived) ? "恢复历史任务" : "归档历史任务"}
          </button>
        </div>
      {/if}
    {:else}
      <div class="empty">正在读取详情…</div>
    {/if}
  </Modal>
{/if}

{#if importOpen && onCloseImport}
  <Modal
    title="补录历史项目与任务"
    wide
    onClose={() => !importBusy && onCloseImport()}
  >
    <div class="wiz">
      <div class:on={importStep === 1} class:done={importStep > 1}>
        1. 选择批次 JSON
      </div>
      <div class:on={importStep === 2} class:done={importStep > 2}>
        2. 确认项目关联方式
      </div>
      <div class:on={importStep === 3}>3. 预检与提交</div>
    </div>

    {#if importStep === 1}
      <p class="desc">
        导入已有外部项目与任务事实（最多 20 项目、200
        条任务、480KiB）。历史数据独立展示，不会创建运行轮次或触发执行器领取。
      </p>
      <div class="field mb0">
        <label for="cp-hist-file">选择已审阅的历史批次 JSON 文件</label>
        <input
          id="cp-hist-file"
          type="file"
          accept=".json,application/json"
          class="inp"
          disabled={importBusy}
          onchange={(e) => {
            void loadFile(e.currentTarget.files?.[0]);
            e.currentTarget.value = "";
          }}
        />
      </div>
    {:else if importStep === 2 && batch}
      <p class="desc">
        批次 <code class="mono">{batch.batch_id}</code> · {batch.projects
          .length} 个项目 ·
        {batch.projects.reduce((s, p) => s + p.tasks.length, 0)} 条历史事实（所有者已默认绑定为你当前管理员账号）。
      </p>
      <div style="display:grid; gap:10px;">
        {#each batch.projects as p (p.key)}
          <div class="panel">
            <div class="pb">
              <div class="row" style="justify-content:space-between;">
                <strong>{p.name} <code class="code-tag">{p.key}</code></strong>
                <span class="bd">{p.tasks.length} 条任务</span>
              </div>
              <div class="small muted mono" style="margin:4px 0 10px;">
                {p.repository_url ?? "无仓库元数据"}
              </div>
              <div class="grid2">
                <div class="field mb0">
                  <label>关联方式</label>
                  <select
                    class="inp"
                    value={p.link.mode}
                    onchange={(e) => setLinkMode(p, e.currentTarget.value)}
                  >
                    <option value="metadata">仅保留历史元数据（默认）</option>
                    <option value="existing">关联到现有项目</option>
                    <option
                      value="create_trusted"
                      disabled={!p.repository_url ||
                        !trustedRepositories.includes(p.repository_url)}
                    >
                      用受信仓库同步建立正式项目
                    </option>
                  </select>
                </div>
                {#if p.link.mode === "existing"}
                  <div class="field mb0">
                    <label>选择目标项目</label>
                    <select class="inp" bind:value={p.link.project_id}>
                      <option value="">请选择…</option>
                      {#each executableProjects as ep (ep.id)}
                        <option value={ep.id}>{ep.label} ({ep.slug})</option>
                      {/each}
                    </select>
                  </div>
                {:else if p.link.mode === "create_trusted"}
                  <div class="field mb0">
                    <label>目标基准分支</label>
                    <input
                      class="inp mono"
                      bind:value={p.link.target_ref}
                      placeholder="refs/heads/main"
                    />
                  </div>
                {/if}
              </div>
              <details class="adv">
                <summary>高级：指定其他所有者 UUID（默认当前管理员）</summary>
                <div class="field mt12 mb0">
                  <label for={`cp-hist-owner-${p.key}`}>所有者主体 UUID</label>
                  <input
                    id={`cp-hist-owner-${p.key}`}
                    class="inp mono"
                    value={p.owner_principal_id ?? ""}
                    oninput={(e) => {
                      p.owner_principal_id =
                        e.currentTarget.value.trim() || null;
                      preview = null;
                      previewBody = "";
                    }}
                  />
                </div>
              </details>
            </div>
          </div>
        {/each}
      </div>
    {:else if importStep === 3}
      {#if receipt}
        <div class="callout ok">
          <Icon name="checkCircle" size={16} />
          <div class="grow">
            <strong>历史批次已入库</strong>
            <div class="small muted">批次 ID：{receipt.batch_id}</div>
          </div>
        </div>
        {#if receipt.receipt_limited}
          <p class="small muted">
            已确认该批次成功。委托其他真人 OWNER 的项目内容不能由此回执读取。
          </p>
        {:else}
          <table class="tb">
            <thead>
              <tr>
                <th>项目标识</th>
                <th>写入任务数</th>
                <th>关联状态</th>
              </tr>
            </thead>
            <tbody>
              {#each receipt.projects as rp (rp.key)}
                <tr>
                  <td class="mono">{rp.key}</td>
                  <td>{rp.task_ids.length}</td>
                  <td
                    >{rp.linked_project_id
                      ? "已关联正式项目"
                      : "仅历史元数据"}</td
                  >
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      {:else if preview}
        <div class="callout info">
          <Icon name="shield" size={16} />
          <div class="grow small">
            服务端预检通过（摘要 <code class="mono"
              >{preview.digest.slice(0, 12)}…</code
            >），尚未写入数据库。
          </div>
        </div>
        <table class="tb">
          <thead>
            <tr>
              <th>项目</th>
              <th>新增任务</th>
              <th>未变化</th>
              <th>关联模式</th>
            </tr>
          </thead>
          <tbody>
            {#each preview.projects as pp (pp.key)}
              <tr>
                <td>{pp.name} <code class="code-tag">{pp.key}</code></td>
                <td>{pp.new_tasks}</td>
                <td>{pp.unchanged_tasks}</td>
                <td class="small muted">
                  {pp.create_project
                    ? "建立受信项目"
                    : pp.linked_project_id
                      ? "关联现有项目"
                      : "仅元数据"}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    {/if}

    {#if importNotice}
      <div class="callout warn mt12 mb0">
        <Icon name="alert" size={15} />
        <div class="grow small">{importNotice}</div>
      </div>
    {/if}

    {#snippet footer()}
      <button
        type="button"
        class="btn"
        disabled={importBusy}
        onclick={onCloseImport}
      >
        {receipt ? "完成" : "取消"}
      </button>
      {#if importStep === 2 && batch}
        <button
          type="button"
          class="btn"
          disabled={importBusy}
          onclick={() => (importStep = 1)}
        >
          重选文件
        </button>
        <button
          type="button"
          class="btn pri"
          disabled={importBusy || !readyForPreview(batch)}
          onclick={runPreview}
        >
          {importBusy ? "预检中…" : "执行服务端预检"}
        </button>
      {:else if importStep === 3 && preview && !receipt}
        <button
          type="button"
          class="btn"
          disabled={importBusy}
          onclick={() => (importStep = 2)}
        >
          返回修改
        </button>
        <button
          type="button"
          class="btn pri"
          disabled={importBusy || !previewCurrent}
          onclick={confirmCommit}
        >
          {importBusy ? "提交中…" : "确认写入历史事实"}
        </button>
      {/if}
    {/snippet}
  </Modal>
{/if}
