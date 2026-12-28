<script lang="ts">
  import type { LiveDesk } from "$lib/live";
  import {
    CAPABILITY_PRESETS,
    DELIVERY_MODE_LABEL,
    ENGINE_PRESETS,
    EVIDENCE_KIND_LABEL,
    SEVERITY_LABEL,
    defaultPolicyPreset,
    freshKey,
  } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    desk,
    projectId,
    revision,
    policyVersion,
    initialPolicy,
  }: {
    desk: LiveDesk;
    projectId: string;
    revision: string;
    policyVersion: number | string;
    initialPolicy: any;
  } = $props();

  let draft = $state<any>(defaultPolicyPreset());
  let jsonText = $state("");
  let jsonError = $state("");
  let reason = $state("");
  let busy = $state(false);
  let hydratedVersion = $state<string>("");

  let newEngine = $state("");
  let newCap = $state("");
  let newPath = $state("");
  let newExKey = $state("");

  $effect(() => {
    const ver = `${projectId}:${policyVersion}:${revision}`;
    if (initialPolicy && hydratedVersion !== ver) {
      const cloned = structuredClone(initialPolicy);
      cloned.workflow ??= { independent_test: false };
      draft = cloned;
      jsonText = JSON.stringify(cloned, null, 2);
      jsonError = "";
      hydratedVersion = ver;
    }
  });

  function syncJsonFromDraft() {
    jsonText = JSON.stringify(draft, null, 2);
    jsonError = "";
  }

  function applyJsonText(val: string) {
    jsonText = val;
    try {
      const parsed = JSON.parse(val);
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw new Error("策略必须是 JSON 对象");
      }
      draft = parsed;
      jsonError = "";
    } catch (e) {
      jsonError = e instanceof Error ? e.message : "JSON 语法错误";
    }
  }

  function addTag(list: string[], val: string): string[] {
    const clean = val.trim();
    if (!clean || list.includes(clean)) return list;
    return [...list, clean];
  }

  function removeTag(list: string[], val: string): string[] {
    return list.filter((x) => x !== val);
  }

  function toggleInList(list: string[], val: string): string[] {
    return list.includes(val) ? list.filter((x) => x !== val) : [...list, val];
  }

  function addRequiredCheck() {
    draft.validation.required = [
      ...(draft.validation.required ?? []),
      {
        check_key: "ci-check",
        kind: "CI",
        allowed_sources: ["github-actions"],
      },
    ];
    syncJsonFromDraft();
  }

  function removeRequiredCheck(idx: number) {
    draft.validation.required = draft.validation.required.filter(
      (_: unknown, i: number) => i !== idx,
    );
    syncJsonFromDraft();
  }

  async function savePolicy(e: Event) {
    e.preventDefault();
    if (busy || jsonError || !reason.trim()) return;
    busy = true;
    try {
      await desk.manage("business", {
        action: "projectPolicy",
        input: {
          project_id: projectId,
          idempotency_key: freshKey("proj-pol"),
          expected_revision: String(revision),
          policy: {
            ...draft,
            workflow: draft.workflow ?? { independent_test: false },
          },
          reason: reason.trim(),
        },
      });
      reason = "";
      feedback.toast("已保存新策略版本（既有运行的冻结流程不自动改变）");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "保存策略失败", {
        tone: "error",
      });
    } finally {
      busy = false;
    }
  }
</script>

<form onsubmit={savePolicy} style="display:grid; gap:16px; max-width:920px;">
  <div class="callout info mb0">
    <Icon name="shield" size={16} />
    <div class="grow small">
      当前生效版本 <code class="mono">v{policyVersion}</code
      >。策略版本不可变；保存后会追加新版本，正在进行中的运行仍沿用启动时冻结的流程；当前授权与门禁仍受新策略约束。
    </div>
  </div>

  {#if initialPolicy && !initialPolicy.workflow}
    <div class="callout warn">
      旧策略使用先 Test 后 Review
      的流程。保存将为新运行启用新流程；已有运行不会自动迁移，原独立 Review
      与批准人数将保留，除非你明确修改。
    </div>
  {/if}

  <!-- 1. Allowed engines, capabilities, paths -->
  <div class="panel">
    <div class="ph"><h3>执行器准入与路径范围</h3></div>
    <div class="pb">
      <div class="field">
        <label
          >允许的执行引擎 <code class="code-tag">allowed_engines</code></label
        >
        <div>
          {#each draft.allowed_engines ?? [] as eng (eng)}
            <span class="tag mono">
              {eng}
              <button
                type="button"
                aria-label={`移除引擎 ${eng}`}
                onclick={() => {
                  draft.allowed_engines = removeTag(draft.allowed_engines, eng);
                  syncJsonFromDraft();
                }}
              >
                ×
              </button>
            </span>
          {/each}
        </div>
        <div class="row mt12" style="gap:6px; margin-top:6px;">
          <input
            class="inp mono"
            style="width:200px;"
            bind:value={newEngine}
            placeholder="输入引擎名后回车或添加"
            list="cp-engine-presets"
          />
          <datalist id="cp-engine-presets">
            {#each ENGINE_PRESETS as e (e)}
              <option value={e}></option>
            {/each}
          </datalist>
          <button
            type="button"
            class="btn sm"
            onclick={() => {
              draft.allowed_engines = addTag(draft.allowed_engines, newEngine);
              newEngine = "";
              syncJsonFromDraft();
            }}
          >
            添加引擎
          </button>
        </div>
      </div>

      <div class="field">
        <label
          >允许的能力标签 <code class="code-tag">allowed_capabilities</code
          ></label
        >
        <div>
          {#each draft.allowed_capabilities ?? [] as cap (cap)}
            <span class="tag mono">
              {cap}
              <button
                type="button"
                aria-label={`移除能力 ${cap}`}
                onclick={() => {
                  draft.allowed_capabilities = removeTag(
                    draft.allowed_capabilities,
                    cap,
                  );
                  syncJsonFromDraft();
                }}
              >
                ×
              </button>
            </span>
          {/each}
        </div>
        <div class="row" style="gap:6px; margin-top:6px;">
          <input
            class="inp mono"
            style="width:200px;"
            bind:value={newCap}
            placeholder="例如：rust / review"
            list="cp-cap-presets"
          />
          <datalist id="cp-cap-presets">
            {#each CAPABILITY_PRESETS as c (c)}
              <option value={c}></option>
            {/each}
          </datalist>
          <button
            type="button"
            class="btn sm"
            onclick={() => {
              draft.allowed_capabilities = addTag(
                draft.allowed_capabilities,
                newCap,
              );
              newCap = "";
              syncJsonFromDraft();
            }}
          >
            添加能力
          </button>
        </div>
      </div>

      <div class="field mb0">
        <label
          >允许修改的路径匹配 <code class="code-tag">allowed_paths</code></label
        >
        <div>
          {#each draft.allowed_paths ?? [] as path (path)}
            <span class="tag mono">
              {path}
              <button
                type="button"
                aria-label={`移除路径 ${path}`}
                onclick={() => {
                  draft.allowed_paths = removeTag(draft.allowed_paths, path);
                  syncJsonFromDraft();
                }}
              >
                ×
              </button>
            </span>
          {/each}
        </div>
        <div class="row" style="gap:6px; margin-top:6px;">
          <input
            class="inp mono"
            style="width:240px;"
            bind:value={newPath}
            placeholder="例如：** 或 crates/**"
          />
          <button
            type="button"
            class="btn sm"
            onclick={() => {
              draft.allowed_paths = addTag(draft.allowed_paths, newPath);
              newPath = "";
              syncJsonFromDraft();
            }}
          >
            添加路径
          </button>
        </div>
      </div>
    </div>
  </div>

  <!-- 2. Concurrency, Lease & Retry -->
  <div class="panel">
    <div class="ph"><h3>并发限额、租约与重试窗口</h3></div>
    <div class="pb">
      <div class="grid3">
        <div class="field">
          <label for="pol-max-par">最大并行执行数</label>
          <input
            id="pol-max-par"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.max_parallel_executions}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-max-att">单阶段最大尝试次数</label>
          <input
            id="pol-max-att"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.max_attempts_per_phase}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-max-fail">工作项最大失败次数</label>
          <input
            id="pol-max-fail"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.max_failed_attempts_per_item}
            onchange={syncJsonFromDraft}
          />
        </div>
      </div>

      <div class="grid2">
        <div class="field">
          <label for="pol-l-def">默认租约（秒，60–900）</label>
          <input
            id="pol-l-def"
            type="number"
            min="60"
            max="900"
            class="inp"
            bind:value={draft.lease.default_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-l-min">最短租约（秒，≥60）</label>
          <input
            id="pol-l-min"
            type="number"
            min="60"
            max="900"
            class="inp"
            bind:value={draft.lease.min_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-l-max">最长租约（秒，≤900）</label>
          <input
            id="pol-l-max"
            type="number"
            min="60"
            max="900"
            class="inp"
            bind:value={draft.lease.max_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-l-hard">硬超时上限（秒）</label>
          <input
            id="pol-l-hard"
            type="number"
            min="60"
            class="inp"
            bind:value={draft.lease.hard_deadline_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
      </div>

      <div class="grid3">
        <div class="field mb0">
          <label for="pol-r-base">重试初始退避（秒）</label>
          <input
            id="pol-r-base"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.retry.base_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field mb0">
          <label for="pol-r-max">重试最大退避（秒）</label>
          <input
            id="pol-r-max"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.retry.max_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field mb0">
          <label for="pol-r-rec">最大对账等待（秒）</label>
          <input
            id="pol-r-rec"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.retry.max_reconciliation_seconds}
            onchange={syncJsonFromDraft}
          />
        </div>
      </div>
    </div>
  </div>

  <!-- 3. Validation, Review, Delivery & Resource Isolation -->
  <div class="panel">
    <div class="ph">
      <h3>Review、Test 与交付门禁</h3>
      <div class="r">
        <button type="button" class="btn sm" onclick={addRequiredCheck}>
          <Icon name="plus" size={12} /> 添加必选验证项
        </button>
      </div>
    </div>
    <div class="pb">
      <div class="field">
        <label
          >必选验证检查项 <code class="code-tag">validation.required</code
          ></label
        >
        {#if (draft.validation?.required ?? []).length === 0}
          <div class="small faint">未配置强制检查项。</div>
        {:else}
          <table
            class="tb"
            style="border: 1px solid var(--line); border-radius: 8px;"
          >
            <thead>
              <tr>
                <th>检查标识</th>
                <th>证据类型</th>
                <th>受信来源（逗号分隔）</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {#each draft.validation.required as chk, idx (idx)}
                <tr>
                  <td>
                    <input
                      class="inp mono"
                      style="width:100%;"
                      bind:value={chk.check_key}
                      onchange={syncJsonFromDraft}
                    />
                  </td>
                  <td>
                    <select
                      class="inp"
                      bind:value={chk.kind}
                      onchange={syncJsonFromDraft}
                    >
                      {#each Object.entries(EVIDENCE_KIND_LABEL) as [k, v] (k)}
                        <option value={k}>{v} ({k})</option>
                      {/each}
                    </select>
                  </td>
                  <td>
                    <input
                      class="inp mono"
                      style="width:100%;"
                      value={(chk.allowed_sources ?? []).join(", ")}
                      onchange={(e) => {
                        chk.allowed_sources = e.currentTarget.value
                          .split(",")
                          .map((s) => s.trim())
                          .filter(Boolean);
                        syncJsonFromDraft();
                      }}
                    />
                  </td>
                  <td>
                    <button
                      type="button"
                      class="btn ghost sm"
                      aria-label="删除验证检查项"
                      onclick={() => removeRequiredCheck(idx)}
                    >
                      <Icon name="x" size={13} />
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>

      <div class="grid2">
        <div class="field">
          <label for="pol-rev-min">最少不同 Review 批准者</label>
          <input
            id="pol-rev-min"
            type="number"
            min="1"
            class="inp"
            bind:value={draft.review.min_distinct_approvals}
            onchange={syncJsonFromDraft}
          />
        </div>
        <div class="field">
          <label for="pol-rev-ind">要求独立 Review（开发者不能自审）</label>
          <div class="row" style="height:32px;">
            <button
              id="pol-rev-ind"
              type="button"
              role="switch"
              aria-label="要求独立审查"
              aria-checked={Boolean(draft.review.independent)}
              class="switch"
              class:on={Boolean(draft.review.independent)}
              onclick={() => {
                draft.review.independent = !draft.review.independent;
                syncJsonFromDraft();
              }}
            ></button>
            <span class="small muted">
              {draft.review.independent
                ? "开发者不能自审"
                : "允许同一 Agent 审查"}
            </span>
          </div>
        </div>
      </div>

      <div class="field">
        <label for="pol-test-ind">要求独立 Test</label>
        <div class="row" style="height:32px;">
          <button
            id="pol-test-ind"
            type="button"
            role="switch"
            aria-label="要求独立 Test"
            aria-checked={Boolean(draft.workflow?.independent_test)}
            class={[
              "switch",
              { on: Boolean(draft.workflow?.independent_test) },
            ]}
            onclick={() => {
              draft.workflow = {
                independent_test: !draft.workflow?.independent_test,
              };
              syncJsonFromDraft();
            }}
          ></button>
          <span class="small muted"
            >{draft.workflow?.independent_test
              ? "要求不同于开发者与批准者"
              : "允许同一 Agent 测试"}</span
          >
        </div>
        <div class="hint">
          独立性可选；关闭不免除真实 Review、最终测试证据与交付授权。
        </div>
      </div>
      <div class="field">
        <label>阻断交付的审查发现级别</label>
        <div class="row" style="gap:10px;">
          {#each Object.entries(SEVERITY_LABEL) as [sev, label] (sev)}
            <label class="chk">
              <input
                type="checkbox"
                checked={(draft.review.blocking_severities ?? []).includes(sev)}
                onchange={() => {
                  draft.review.blocking_severities = toggleInList(
                    draft.review.blocking_severities ?? [],
                    sev,
                  );
                  syncJsonFromDraft();
                }}
              />
              <span>{label} <code class="code-tag">{sev}</code></span>
            </label>
          {/each}
        </div>
      </div>

      <div class="grid2">
        <div class="field">
          <label>允许的交付模式</label>
          <div style="display:grid; gap:6px; margin-top:4px;">
            {#each Object.entries(DELIVERY_MODE_LABEL) as [m, label] (m)}
              <label class="chk">
                <input
                  type="checkbox"
                  checked={(draft.delivery.allowed_modes ?? []).includes(m)}
                  onchange={() => {
                    draft.delivery.allowed_modes = toggleInList(
                      draft.delivery.allowed_modes ?? [],
                      m,
                    );
                    syncJsonFromDraft();
                  }}
                />
                <span>{label} <code class="code-tag">{m}</code></span>
              </label>
            {/each}
          </div>
        </div>
        <div class="field">
          <label>交付与隔离开关</label>
          <div style="display:grid; gap:10px; margin-top:4px;">
            <div class="row">
              <button
                type="button"
                role="switch"
                aria-label="交付前须 OWNER 显式授权"
                aria-checked={Boolean(
                  draft.delivery.require_owner_authorization,
                )}
                class="switch"
                class:on={Boolean(draft.delivery.require_owner_authorization)}
                onclick={() => {
                  draft.delivery.require_owner_authorization =
                    !draft.delivery.require_owner_authorization;
                  syncJsonFromDraft();
                }}
              ></button>
              <span class="small">交付前须 OWNER 显式授权</span>
            </div>
            <div class="row">
              <button
                type="button"
                role="switch"
                aria-label="强制使用隔离 Git worktree"
                aria-checked={Boolean(
                  draft.resource_policy.require_isolated_worktree,
                )}
                class="switch"
                class:on={Boolean(
                  draft.resource_policy.require_isolated_worktree,
                )}
                onclick={() => {
                  draft.resource_policy.require_isolated_worktree =
                    !draft.resource_policy.require_isolated_worktree;
                  syncJsonFromDraft();
                }}
              ></button>
              <span class="small">强制使用隔离 Git worktree</span>
            </div>
          </div>
        </div>
      </div>

      <div class="field mb0">
        <label
          >全局互斥资源键 <code class="code-tag"
            >resource_policy.exclusive_keys</code
          ></label
        >
        <div>
          {#each draft.resource_policy?.exclusive_keys ?? [] as k (k)}
            <span class="tag mono">
              {k}
              <button
                type="button"
                aria-label={`移除资源键 ${k}`}
                onclick={() => {
                  draft.resource_policy.exclusive_keys = removeTag(
                    draft.resource_policy.exclusive_keys,
                    k,
                  );
                  syncJsonFromDraft();
                }}
              >
                ×
              </button>
            </span>
          {/each}
        </div>
        <div class="row" style="gap:6px; margin-top:6px;">
          <input
            class="inp mono"
            style="width:220px;"
            bind:value={newExKey}
            placeholder="例如：db-migration"
          />
          <button
            type="button"
            class="btn sm"
            onclick={() => {
              draft.resource_policy.exclusive_keys = addTag(
                draft.resource_policy.exclusive_keys ?? [],
                newExKey,
              );
              newExKey = "";
              syncJsonFromDraft();
            }}
          >
            添加资源键
          </button>
        </div>
      </div>

      <details class="adv">
        <summary>高级：以 JSON 查看 / 编辑完整策略</summary>
        <textarea
          class="inp mt12"
          style="min-height: 220px;"
          value={jsonText}
          oninput={(e) => applyJsonText(e.currentTarget.value)}
        ></textarea>
        {#if jsonError}
          <div class="small" style="color:var(--bad); margin-top:6px;">
            JSON 校验失败：{jsonError}
          </div>
        {/if}
      </details>
    </div>
  </div>

  <!-- Save bar -->
  <div class="panel">
    <div class="pb row" style="align-items:flex-end;">
      <div class="field mb0" style="flex:1; min-width:260px;">
        <label for="pol-reason">本次策略变更说明（必填，记入审计）</label>
        <input
          id="pol-reason"
          class="inp"
          bind:value={reason}
          placeholder="例如：将独立审查最少批准人数调整为 1"
          required
        />
      </div>
      <button
        type="submit"
        class="btn pri"
        disabled={busy || !!jsonError || !reason.trim()}
      >
        {busy ? "保存中…" : "发布新策略版本"}
      </button>
    </div>
  </div>
</form>
