<script lang="ts">
  import {
    initial,
    type LiveDesk,
    type Row,
    type TrustedHead,
    type View,
  } from "$lib/live";
  import { freshKey, shortSha } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Modal from "$lib/ui/Modal.svelte";
  import Icon from "$lib/ui/Icon.svelte";

  export type RequirementModalKind =
    | { kind: "create"; defaultProjectId?: string }
    | { kind: "edit"; projectId: string; requirementId: string }
    | {
        kind: "activate";
        projectId: string;
        requirementId: string;
        title: string;
        revision: string;
        version: string;
        trustedHead: TrustedHead | null | undefined;
        fallbackSha?: string;
        rerunFromRunId?: string | null;
      }
    | { kind: "decision"; projectId: string; decision: Row }
    | { kind: "reconcile"; projectId: string; runId: string; execution: Row }
    | { kind: "verifyEvidence"; projectId: string; evidence: Row };

  let {
    desk,
    modal,
    projects,
    onClose,
    onCreated,
  }: {
    desk: LiveDesk;
    modal: RequirementModalKind | null;
    projects: Row[];
    onClose: () => void;
    onCreated?: (projectId: string, requirementId: string) => void;
  } = $props();

  let busy = $state(false);

  // Create / Edit state
  let projectId = $state("");
  let title = $state("");
  let priority = $state(50);
  let externalRef = $state("");
  let bodyMarkdown = $state("");
  let criteria = $state<Array<{ id: string; text: string }>>([]);
  let references = $state<
    Array<{ label: string; uri: string; sha256: string | null }>
  >([]);
  let baseRepo = $state("");
  let baseRef = $state("");
  let editReason = $state("");
  let editView = $state<View>(initial());
  let editHydrated = $state(false);

  // Activate / Rerun state
  let activateSha = $state("");
  let customShaOpen = $state(false);

  // Decision state
  let decOption = $state("");
  let decFreeText = $state("");
  let decReason = $state("");

  // Reconcile state
  let recOutcome = $state<"STOPPED" | "NO_EFFECT">("STOPPED");
  let recReason = $state("");

  // Evidence verify state
  let evVerif = $state<"VERIFIED" | "REJECTED">("VERIFIED");
  let evSourceRef = $state("");
  let evReason = $state("");

  // Reset form state whenever modal changes
  $effect(() => {
    const m = modal;
    busy = false;
    editView = initial();
    editHydrated = false;
    if (!m) return;
    if (m.kind === "create") {
      projectId = m.defaultProjectId || projects[0]?.id || "";
      title = "";
      priority = 50;
      externalRef = "";
      bodyMarkdown = "";
      criteria = [{ id: "ac-1", text: "" }];
      references = [];
      baseRepo = "";
      baseRef = "";
      editReason = "";
    } else if (m.kind === "edit") {
      projectId = m.projectId;
      editReason = "";
      return desk.observe(
        {
          topic: "manageRequirement",
          project: m.projectId,
          requirement: m.requirementId,
          limit: 1,
        },
        (v) => {
          editView = v;
          if (v.state === "live" && v.rows[0] && !editHydrated) {
            const r = v.rows[0];
            title = r.label ?? "";
            priority = typeof r.priority === "number" ? r.priority : 50;
            bodyMarkdown = r.body ?? "";
            criteria = Array.isArray(r.criteria)
              ? r.criteria.map((c: any) => ({
                  id: String(c.id),
                  text: String(c.text ?? ""),
                }))
              : [];
            references = Array.isArray(r.references) ? r.references : [];
            baseRepo = r.base?.repository_url ?? "";
            baseRef = r.base?.base_ref ?? "";
            editHydrated = true;
          }
        },
      );
    } else if (m.kind === "activate") {
      activateSha = m.trustedHead?.sha || m.fallbackSha || "";
      customShaOpen = !m.trustedHead?.sha;
    } else if (m.kind === "decision") {
      const opts = Array.isArray(m.decision.options) ? m.decision.options : [];
      decOption = opts[0]?.id ?? "";
      decFreeText = "";
      decReason = "";
    } else if (m.kind === "reconcile") {
      recOutcome = "STOPPED";
      recReason = "";
    } else if (m.kind === "verifyEvidence") {
      evVerif = "VERIFIED";
      evSourceRef = "";
      evReason = "";
    }
  });

  function addCriterion() {
    let idx = criteria.length + 1;
    const used = new Set(criteria.map((c) => c.id));
    while (used.has(`ac-${idx}`)) idx++;
    criteria = [...criteria, { id: `ac-${idx}`, text: "" }];
  }

  function removeCriterion(id: string) {
    criteria = criteria.filter((c) => c.id !== id);
  }

  async function submitCreateOrEdit(e: Event) {
    e.preventDefault();
    if (!modal || (modal.kind !== "create" && modal.kind !== "edit") || busy)
      return;
    const cleanCriteria = criteria
      .map((c) => ({ id: c.id.trim(), text: c.text.trim() }))
      .filter((c) => c.id && c.text);
    const effectiveBaseRef =
      baseRef.trim() || editView.meta.defaultBaseRef || "refs/heads/main";
    const repoBase = baseRepo.trim()
      ? { repository_url: baseRepo.trim(), base_ref: effectiveBaseRef }
      : undefined;
    busy = true;
    try {
      if (modal.kind === "create") {
        if (!projectId) throw new Error("请先选择所属项目");
        const res = await desk.manage("business", {
          action: "requirementCreate",
          input: {
            project_id: projectId,
            idempotency_key: freshKey("req-create"),
            external_ref: externalRef.trim() || null,
            title: title.trim(),
            body_markdown: bodyMarkdown,
            acceptance_criteria: cleanCriteria,
            references: [],
            priority: Math.max(0, Math.min(100, Math.round(Number(priority)))),
            ...(repoBase ? { repository_base: repoBase } : {}),
          },
        });
        feedback.toast("已创建需求草稿");
        const createdId = res?.requirement?.id;
        onClose();
        if (createdId) onCreated?.(projectId, createdId);
      } else {
        const row = editView.rows[0];
        if (!row) throw new Error("尚未载入最新需求版本，请稍候重试");
        await desk.manage("business", {
          action: "requirementUpdate",
          input: {
            project_id: modal.projectId,
            requirement_id: modal.requirementId,
            expected_revision: String(row.revision),
            idempotency_key: freshKey("req-update"),
            title: title.trim(),
            body_markdown: bodyMarkdown,
            acceptance_criteria: cleanCriteria,
            references,
            priority: Math.max(0, Math.min(100, Math.round(Number(priority)))),
            reason: editReason.trim() || "通过工作台更新需求",
            ...(repoBase ? { repository_base: repoBase } : {}),
          },
        });
        feedback.toast("需求已保存并生成新版本");
        onClose();
      }
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "保存需求失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function submitActivate(e: Event) {
    e.preventDefault();
    if (!modal || modal.kind !== "activate" || busy) return;
    const sha = activateSha.trim().toLowerCase();
    if (!/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(sha)) {
      feedback.toast("请输入 40 位或 64 位完整小写 Git 提交 SHA", {
        tone: "error",
      });
      return;
    }
    busy = true;
    try {
      await desk.manage("business", {
        action: "requirementActivate",
        input: {
          project_id: modal.projectId,
          requirement_id: modal.requirementId,
          expected_revision: modal.revision,
          version: modal.version,
          base_sha: sha,
          plan: null,
          rerun_from: modal.rerunFromRunId || null,
          idempotency_key: freshKey("req-act"),
        },
      });
      feedback.toast(
        modal.rerunFromRunId ? "已发起新一轮运行" : "需求已激活为可执行",
      );
      onClose();
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "激活失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function submitDecision(e: Event) {
    e.preventDefault();
    if (!modal || modal.kind !== "decision" || busy) return;
    const d = modal.decision;
    const allowFree = Boolean(d.allowFreeText);
    if (!decOption && (!allowFree || !decFreeText.trim())) {
      feedback.toast("请选择一个决策选项或填写自由文本说明", {
        tone: "error",
      });
      return;
    }
    if (!decReason.trim()) {
      feedback.toast("请填写决策理由", { tone: "error" });
      return;
    }
    busy = true;
    try {
      await desk.manage("business", {
        action: "decisionResolve",
        input: {
          project_id: modal.projectId,
          decision_id: d.id,
          expected_revision: String(d.revision),
          option_id: decOption || null,
          free_text:
            allowFree && decFreeText.trim() ? decFreeText.trim() : null,
          reason: decReason.trim(),
          idempotency_key: freshKey("dec-res"),
        },
      });
      feedback.toast("决策已提交，执行将按新指示恢复");
      onClose();
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "提交决策失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function submitReconcile(e: Event) {
    e.preventDefault();
    if (!modal || modal.kind !== "reconcile" || busy) return;
    if (!recReason.trim()) {
      feedback.toast("请填写人工核实对账说明", { tone: "error" });
      return;
    }
    const ex = modal.execution;
    busy = true;
    try {
      const ev = await desk.manage("business", {
        action: "evidenceAttest",
        input: {
          project_id: modal.projectId,
          idempotency_key: freshKey("ev-attest"),
          run_id: modal.runId,
          work_item_id: ex.itemId,
          execution_id: ex.id,
          candidate_epoch: String(ex.candidateEpoch ?? "0"),
          candidate_sha: ex.candidateSha ?? null,
          kind: "RECONCILIATION",
          source: "MANUAL_ATTEST",
          check_key: null,
          external_ref: null,
          uri: null,
          sha256: null,
          conclusion: "PASS",
          source_check_ref: recOutcome,
          reason: recReason.trim(),
        },
      });
      await desk.manage("business", {
        action: "reconcile",
        input: {
          project_id: modal.projectId,
          idempotency_key: freshKey("exec-rec"),
          execution_id: ex.id,
          outcome: recOutcome,
          evidence_ids: [ev.id],
          reason: recReason.trim(),
        },
      });
      feedback.toast("独立对账已提交");
      onClose();
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "提交对账失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }

  async function submitVerifyEvidence(e: Event) {
    e.preventDefault();
    if (!modal || modal.kind !== "verifyEvidence" || busy) return;
    if (!evSourceRef.trim() || !evReason.trim()) {
      feedback.toast("请填写独立核验来源凭据与说明", { tone: "error" });
      return;
    }
    busy = true;
    try {
      await desk.manage("business", {
        action: "evidenceVerify",
        input: {
          project_id: modal.projectId,
          idempotency_key: freshKey("ev-verify"),
          evidence_id: modal.evidence.id,
          verification: evVerif,
          source_check_ref: evSourceRef.trim(),
          reason: evReason.trim(),
        },
      });
      feedback.toast(
        evVerif === "VERIFIED" ? "证据已标记为独立核验通过" : "已拒绝该证据",
      );
      onClose();
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "核验证据失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }
</script>

{#if modal?.kind === "create" || modal?.kind === "edit"}
  {@const isEdit = modal.kind === "edit"}
  <Modal
    title={isEdit ? "编辑需求（生成新版本）" : "新建需求"}
    wide
    onClose={() => !busy && onClose()}
  >
    {#if isEdit && !editHydrated}
      <div class="empty">
        {editView.state === "forbidden"
          ? "需要项目 OWNER 或 EDITOR 角色才能编辑此需求。"
          : editView.state === "error"
            ? "读取需求内容失败，请重试。"
            : "正在载入当前需求最新版本…"}
      </div>
    {:else}
      <form id="cp-req-form" onsubmit={submitCreateOrEdit}>
        {#if !isEdit}
          <div class="grid2">
            <div class="field">
              <label for="cp-req-proj">所属项目</label>
              <select
                id="cp-req-proj"
                class="inp"
                bind:value={projectId}
                required
              >
                {#each projects as p (p.id)}
                  <option value={p.id}>{p.label} ({p.slug})</option>
                {/each}
              </select>
            </div>
            <div class="field">
              <label for="cp-req-ext">外部编号（选填）</label>
              <input
                id="cp-req-ext"
                class="inp"
                bind:value={externalRef}
                placeholder="例如：ISSUE-142"
              />
            </div>
          </div>
        {/if}

        <div class="field">
          <label for="cp-req-title">需求标题</label>
          <input
            id="cp-req-title"
            class="inp"
            bind:value={title}
            placeholder="简洁描述要实现的目标或修复的问题"
            required
          />
        </div>

        <div class="field">
          <label for="cp-req-pri">优先级（0–100）</label>
          <div class="row">
            <div class="seg">
              <button
                type="button"
                class:on={priority >= 70}
                onclick={() => (priority = 80)}
              >
                高 (80)
              </button>
              <button
                type="button"
                class:on={priority >= 40 && priority < 70}
                onclick={() => (priority = 50)}
              >
                中 (50)
              </button>
              <button
                type="button"
                class:on={priority < 40}
                onclick={() => (priority = 20)}
              >
                低 (20)
              </button>
            </div>
            <input
              id="cp-req-pri"
              class="inp"
              type="number"
              min="0"
              max="100"
              style="width: 88px;"
              bind:value={priority}
            />
          </div>
        </div>

        <div class="field">
          <label for="cp-req-body">需求正文（Markdown）</label>
          <textarea
            id="cp-req-body"
            class="inp"
            style="min-height: 140px;"
            bind:value={bodyMarkdown}
            placeholder="描述背景、实现约束、边界条件与注意事项…"
          ></textarea>
        </div>

        <div class="field">
          <div class="row" style="justify-content:space-between;">
            <label>验收标准（未修改项会保留原 ID）</label>
            <button type="button" class="btn sm" onclick={addCriterion}>
              <Icon name="plus" size={12} /> 添加一条
            </button>
          </div>
          {#if criteria.length === 0}
            <div class="small faint">尚未添加验收标准。</div>
          {:else}
            <div style="display:grid; gap:6px; margin-top:4px;">
              {#each criteria as c, idx (c.id)}
                <div class="row" style="gap:6px; flex-wrap:nowrap;">
                  <input
                    class="inp mono"
                    style="width:84px; flex:none;"
                    bind:value={criteria[idx].id}
                    aria-label="验收标准 ID"
                  />
                  <input
                    class="inp"
                    style="flex:1;"
                    bind:value={criteria[idx].text}
                    placeholder="填写可验证的验收条件…"
                    aria-label="验收标准内容"
                  />
                  <button
                    type="button"
                    class="btn ghost sm"
                    aria-label="删除此条验收标准"
                    onclick={() => removeCriterion(c.id)}
                  >
                    <Icon name="x" size={13} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        {#if isEdit && (editView.meta.boundRepositories?.length ?? 0) >= 1}
          <details class="adv">
            <summary>覆盖需求级仓库基线（选填）</summary>
            <div class="grid2 mt12">
              <div class="field mb0">
                <label for="cp-req-brepo">受信仓库</label>
                <select id="cp-req-brepo" class="inp" bind:value={baseRepo}>
                  <option value="">继承项目默认仓库</option>
                  {#each editView.meta.boundRepositories ?? [] as repo (repo)}
                    <option value={repo}>{repo}</option>
                  {/each}
                </select>
              </div>
              <div class="field mb0">
                <label for="cp-req-bref">基准分支（refs/heads/...）</label>
                <input
                  id="cp-req-bref"
                  class="inp mono"
                  bind:value={baseRef}
                  placeholder={editView.meta.defaultBaseRef ??
                    "refs/heads/main"}
                />
              </div>
            </div>
          </details>
        {/if}

        {#if isEdit}
          <div class="field mt12 mb0">
            <label for="cp-req-reason">变更说明（必填）</label>
            <input
              id="cp-req-reason"
              class="inp"
              bind:value={editReason}
              placeholder="简述本次修订内容，已冻结运行不会受影响"
              required
            />
          </div>
        {/if}
      </form>
    {/if}

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onClose}>
        取消
      </button>
      <button
        type="submit"
        form="cp-req-form"
        class="btn pri"
        disabled={busy || !title.trim() || (isEdit && !editHydrated)}
      >
        {busy ? "保存中…" : isEdit ? "保存新版本" : "创建需求草稿"}
      </button>
    {/snippet}
  </Modal>
{:else if modal?.kind === "activate"}
  <Modal
    title={modal.rerunFromRunId ? "重新运行需求" : "激活需求为可执行"}
    onClose={() => !busy && onClose()}
  >
    <p class="desc">
      将冻结当前需求版本 <code class="mono">v{modal.version}</code>
      （{modal.title}）并创建新的执行轮次。
      {#if modal.rerunFromRunId}
        新轮次将以 <code class="mono">{modal.rerunFromRunId.slice(0, 8)}</code>
        作为重跑来源并从 <b>开发（DEVELOP）</b> 阶段全新开始。
      {/if}
    </p>
    <form id="cp-act-form" onsubmit={submitActivate}>
      {#if modal.trustedHead}
        <div class="callout info">
          <Icon name="rocket" size={16} />
          <div class="grow small">
            <div>
              已自动获取目标分支最新提交：
              <code class="mono">{shortSha(modal.trustedHead.sha)}</code>
            </div>
            <div class="muted" style="margin-top:2px;">
              {modal.trustedHead.subject}
            </div>
          </div>
        </div>
      {/if}

      {#if modal.trustedHead && !customShaOpen}
        <button
          type="button"
          class="btn ghost sm"
          onclick={() => (customShaOpen = true)}
        >
          手动指定其他基准提交 SHA
        </button>
      {:else}
        <div class="field mb0">
          <label for="cp-act-sha">基准提交 SHA（40/64 位小写十六进制）</label>
          <input
            id="cp-act-sha"
            class="inp mono"
            bind:value={activateSha}
            placeholder="输入完整 Git commit SHA"
            required
          />
          <div class="hint">执行器将在基于此提交的隔离工作树中开始开发。</div>
        </div>
      {/if}
    </form>

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onClose}>
        取消
      </button>
      <button
        type="submit"
        form="cp-act-form"
        class="btn pri"
        disabled={busy || !activateSha.trim()}
      >
        {busy ? "提交中…" : modal.rerunFromRunId ? "发起重跑" : "确认激活"}
      </button>
    {/snippet}
  </Modal>
{:else if modal?.kind === "decision"}
  {@const d = modal.decision}
  {@const opts = Array.isArray(d.options) ? d.options : []}
  <Modal title="处理待决事项" onClose={() => !busy && onClose()}>
    <div class="callout warn">
      <Icon name="help" size={16} />
      <div class="grow">{d.question}</div>
    </div>
    <form id="cp-dec-form" onsubmit={submitDecision}>
      {#if opts.length > 0}
        <div class="field">
          <label>选择方案</label>
          {#each opts as opt (opt.id)}
            <label class="choice" class:on={decOption === opt.id}>
              <input
                type="radio"
                name="cp-dec-opt"
                value={opt.id}
                bind:group={decOption}
              />
              <div>
                <b>{opt.label}</b>
                <span class="mono">{opt.id}</span>
              </div>
            </label>
          {/each}
          {#if Boolean(d.allowFreeText)}
            <label class="choice" class:on={decOption === ""}>
              <input
                type="radio"
                name="cp-dec-opt"
                value=""
                bind:group={decOption}
              />
              <div>
                <b>使用下方自由文本回复</b>
                <span>不选用预设选项，直接给出文字指示</span>
              </div>
            </label>
          {/if}
        </div>
      {/if}

      {#if Boolean(d.allowFreeText)}
        <div class="field">
          <label for="cp-dec-free">补充回复 / 自由文本（可选）</label>
          <textarea
            id="cp-dec-free"
            class="inp"
            style="min-height:70px; font-family:inherit;"
            bind:value={decFreeText}
            placeholder="给出更具体的实现约束或补充说明…"
          ></textarea>
        </div>
      {/if}

      <div class="field mb0">
        <label for="cp-dec-reason">决策理由（必填，记入审计）</label>
        <input
          id="cp-dec-reason"
          class="inp"
          bind:value={decReason}
          placeholder="例如：与现有接口契约保持一致"
          required
        />
      </div>
    </form>

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onClose}>
        取消
      </button>
      <button
        type="submit"
        form="cp-dec-form"
        class="btn pri"
        disabled={busy || !decReason.trim()}
      >
        {busy ? "提交中…" : "确认提交决策"}
      </button>
    {/snippet}
  </Modal>
{:else if modal?.kind === "reconcile"}
  {@const ex = modal.execution}
  <Modal title="独立停止对账" onClose={() => !busy && onClose()}>
    <div class="callout bad">
      <Icon name="alert" size={16} />
      <div class="grow small">
        执行 <code class="mono">{ex.id}</code>（代理：{ex.agent}，状态：
        <code class="mono">{ex.state}</code
        >）处于待对账状态。仅在你已亲自核实对应进程及其全部子进程已完全停止且无未知外部副作用时，才可人工声明对账。
      </div>
    </div>
    {#if Boolean(ex.external)}
      <p class="small" style="color:var(--bad);">
        该执行关联了外部引用（external_ref），不能通过手工声明对账，需由受信外部提供方完成对账。
      </p>
    {:else}
      <form id="cp-rec-form" onsubmit={submitReconcile}>
        <div class="field">
          <label>核实结论</label>
          <div class="seg">
            <button
              type="button"
              class:on={recOutcome === "STOPPED"}
              onclick={() => (recOutcome = "STOPPED")}
            >
              确认已停止 <code class="code-tag">STOPPED</code>
            </button>
            <button
              type="button"
              class:on={recOutcome === "NO_EFFECT"}
              onclick={() => (recOutcome = "NO_EFFECT")}
            >
              确认无副作用 <code class="code-tag">NO_EFFECT</code>
            </button>
          </div>
        </div>
        <div class="field mb0">
          <label for="cp-rec-reason">人工核实依据（必填）</label>
          <textarea
            id="cp-rec-reason"
            class="inp"
            style="min-height:80px; font-family:inherit;"
            bind:value={recReason}
            placeholder="写明核实方式（如已检查宿主机进程与工作树状态，确认执行已彻底终止）…"
            required
          ></textarea>
        </div>
      </form>
    {/if}

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onClose}>
        取消
      </button>
      {#if !Boolean(ex.external)}
        <button
          type="submit"
          form="cp-rec-form"
          class="btn danger solid"
          disabled={busy || !recReason.trim()}
        >
          {busy ? "提交中…" : "提交人工证明并完成对账"}
        </button>
      {/if}
    {/snippet}
  </Modal>
{:else if modal?.kind === "verifyEvidence"}
  {@const ev = modal.evidence}
  <Modal title="独立核验证据" onClose={() => !busy && onClose()}>
    <p class="desc">
      对证据 <code class="mono">{ev.id}</code>（{ev.kind}
      {ev.checkKey ? `/ ${ev.checkKey}` : ""}，结论 {ev.conclusion}）作出独立核验结论。不能核验自己上报的证据。
    </p>
    <form id="cp-ev-form" onsubmit={submitVerifyEvidence}>
      <div class="field">
        <label>核验结果</label>
        <div class="seg">
          <button
            type="button"
            class:on={evVerif === "VERIFIED"}
            onclick={() => (evVerif = "VERIFIED")}
          >
            核验通过 <code class="code-tag">VERIFIED</code>
          </button>
          <button
            type="button"
            class:on={evVerif === "REJECTED"}
            onclick={() => (evVerif = "REJECTED")}
          >
            核验拒绝 <code class="code-tag">REJECTED</code>
          </button>
        </div>
      </div>
      <div class="field">
        <label for="cp-ev-ref">独立核验来源参考（必填）</label>
        <input
          id="cp-ev-ref"
          class="inp"
          bind:value={evSourceRef}
          placeholder="例如：ci-run#4821 或 local-audit-log"
          required
        />
      </div>
      <div class="field mb0">
        <label for="cp-ev-reason">核验说明（必填）</label>
        <input
          id="cp-ev-reason"
          class="inp"
          bind:value={evReason}
          placeholder="简述复核日志或结果确认过程"
          required
        />
      </div>
    </form>

    {#snippet footer()}
      <button type="button" class="btn" disabled={busy} onclick={onClose}>
        取消
      </button>
      <button
        type="submit"
        form="cp-ev-form"
        class="btn pri"
        disabled={busy || !evSourceRef.trim() || !evReason.trim()}
      >
        {busy ? "提交中…" : "确认核验"}
      </button>
    {/snippet}
  </Modal>
{/if}
