<script lang="ts">
  import { initial, type LiveDesk, type Row, type View } from "$lib/live";
  import type { WebSession } from "$lib/webSession";
  import { exactTime } from "$lib/labels";
  import { feedback } from "$lib/toasts.svelte";
  import { router, type SettingsTab } from "$lib/router.svelte";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    desk,
    session,
    theme,
    onThemeChange,
    onSessionUpdated,
    onSignedOut,
  }: {
    desk: LiveDesk;
    session: WebSession;
    theme: "system" | "light" | "dark";
    onThemeChange: (next: "system" | "light" | "dark") => void;
    onSessionUpdated: () => Promise<void>;
    onSignedOut: () => void;
  } = $props();

  let tab = $state<SettingsTab>(router.state.settingsTab);
  $effect(() => {
    router.state.settingsTab = tab;
  });

  let displayName = $state("");
  let renameBusy = $state(false);

  let curPw = $state("");
  let newPw = $state("");
  let newPw2 = $state("");
  let pwBusy = $state(false);

  let rotatePw = $state("");
  let rotateBusy = $state(false);

  let sessions = $state<View>(initial());
  let sessionKeyword = $state("");
  let sessionBusy = $state("");

  $effect(() => {
    displayName = session.display_name;
  });

  $effect(() => {
    if (tab !== "sessions") return;
    sessions = initial();
    return desk.observe(
      {
        topic: "webSessions",
        keyword: sessionKeyword.trim() || undefined,
        limit: 50,
      },
      (v) => {
        sessions = v;
      },
    );
  });

  async function saveDisplayName(e: Event) {
    e.preventDefault();
    const next = displayName.trim();
    if (!next || renameBusy) return;
    renameBusy = true;
    try {
      await desk.manage("identity", {
        operation_id: crypto.randomUUID(),
        command: { action: "rename", id: session.principal_id, display: next },
      });
      await onSessionUpdated();
      feedback.toast("显示名称已更新");
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "修改名称失败", {
        tone: "error",
      });
    } finally {
      renameBusy = false;
    }
  }

  async function submitPassword(e: Event) {
    e.preventDefault();
    if (pwBusy) return;
    if (newPw.length < 14) {
      feedback.toast("新密码长度至少需要 14 位", { tone: "error" });
      return;
    }
    if (newPw !== newPw2) {
      feedback.toast("两次输入的新密码不一致", { tone: "error" });
      return;
    }
    pwBusy = true;
    try {
      await desk.changePassword(curPw, newPw);
      curPw = "";
      newPw = "";
      newPw2 = "";
      feedback.toast("密码已修改，所有旧会话已失效，请重新登录");
      onSignedOut();
    } catch (err) {
      feedback.toast(err instanceof Error ? err.message : "修改密码失败", {
        tone: "error",
      });
    } finally {
      pwBusy = false;
    }
  }

  function requestRotateWebKey() {
    if (!rotatePw || rotateBusy) return;
    feedback.ask({
      title: "轮换 Web 签名密钥",
      body: "轮换签名密钥后，包括当前浏览器在内的全部 Web 登录会话将立即失效，需要重新输入密码登录。MCP 代理 Access Key 不受影响。",
      confirmLabel: "确认轮换并退出",
      danger: true,
      requireTyped: "ROTATE",
      onConfirm: async () => {
        rotateBusy = true;
        try {
          await desk.web("rotate", { current_password: rotatePw });
          rotatePw = "";
          feedback.toast("Web 签名密钥已轮换，请重新登录");
          onSignedOut();
        } finally {
          rotateBusy = false;
        }
      },
    });
  }

  async function revokeSession(row: Row) {
    const isCurrent = Boolean(row.current);
    const run = async () => {
      sessionBusy = row.id;
      try {
        const res = await desk.web("revoke", { session_id: row.id });
        if (res.self_revoked || isCurrent) {
          feedback.toast("已注销当前会话");
          onSignedOut();
        } else {
          feedback.toast("已注销指定会话");
        }
      } catch (err) {
        feedback.toast(err instanceof Error ? err.message : "注销会话失败", {
          tone: "error",
        });
      } finally {
        sessionBusy = "";
      }
    };
    if (isCurrent) {
      feedback.ask({
        title: "注销当前登录会话",
        body: "此操作将退出当前浏览器会话并返回登录页。",
        confirmLabel: "确认退出",
        danger: true,
        onConfirm: run,
      });
    } else {
      await run();
    }
  }

  async function revokeAllOtherSessions() {
    const others = sessions.rows.filter(
      (r) => Boolean(r.enabled) && !Boolean(r.current),
    );
    if (others.length === 0) return;
    feedback.ask({
      title: "注销其他所有会话",
      body: `将立即撤销其余 ${others.length} 个活跃 Web 会话，当前浏览器保持登录。`,
      confirmLabel: "全部注销",
      danger: true,
      onConfirm: async () => {
        for (const row of others) {
          await desk.web("revoke", { session_id: row.id });
        }
        feedback.toast(`已注销 ${others.length} 个其他会话`);
      },
    });
  }
</script>

<div class="page-h">
  <div>
    <h1>设置</h1>
    <p>管理个人管理员账号安全、活跃浏览器会话与工作台外观。</p>
  </div>
</div>

<div
  class="tabs"
  style="margin-bottom: 16px; border-bottom: 1px solid var(--line);"
>
  <button
    type="button"
    class:on={tab === "account"}
    onclick={() => (tab = "account")}
  >
    账号与安全
  </button>
  <button
    type="button"
    class:on={tab === "sessions"}
    onclick={() => (tab = "sessions")}
  >
    登录会话
  </button>
  <button
    type="button"
    class:on={tab === "appearance"}
    onclick={() => (tab = "appearance")}
  >
    外观
  </button>
</div>

{#if tab === "account"}
  <div style="display:grid; gap:16px; max-width:720px;">
    <div class="panel">
      <div class="ph"><h3>基本信息</h3></div>
      <div class="pb">
        <dl class="kv" style="margin-bottom: 14px;">
          <dt>登录账号</dt>
          <dd class="mono">{session.login}</dd>
          <dt>主体标识</dt>
          <dd class="mono">{session.principal_id}</dd>
          <dt>身份权限</dt>
          <dd>
            <span class="bd brand">{session.admin ? "系统管理员" : "成员"}</span
            >
          </dd>
        </dl>
        {#if session.admin}
          <form
            onsubmit={saveDisplayName}
            class="row"
            style="align-items:flex-end;"
          >
            <div class="field mb0" style="flex:1; min-width:220px;">
              <label for="cp-self-display">显示名称</label>
              <input
                id="cp-self-display"
                class="inp"
                maxlength="200"
                bind:value={displayName}
                disabled={renameBusy}
                required
              />
            </div>
            <button
              type="submit"
              class="btn pri"
              disabled={renameBusy ||
                !displayName.trim() ||
                displayName.trim() === session.display_name}
            >
              {renameBusy ? "保存中…" : "保存名称"}
            </button>
          </form>
        {/if}
      </div>
    </div>

    <div class="panel">
      <div class="ph"><h3>修改登录密码</h3></div>
      <div class="pb">
        <form onsubmit={submitPassword}>
          <div class="field">
            <label for="cp-pw-cur">当前密码</label>
            <input
              id="cp-pw-cur"
              class="inp"
              type="password"
              autocomplete="current-password"
              bind:value={curPw}
              required
            />
          </div>
          <div class="grid2">
            <div class="field">
              <label for="cp-pw-new">新密码（至少 14 位）</label>
              <input
                id="cp-pw-new"
                class="inp"
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={newPw}
                required
              />
            </div>
            <div class="field">
              <label for="cp-pw-confirm">确认新密码</label>
              <input
                id="cp-pw-confirm"
                class="inp"
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={newPw2}
                required
              />
            </div>
          </div>
          <p class="small muted" style="margin: 0 0 12px;">
            修改成功后，当前及所有其他浏览器会话都会立即失效，需使用新密码重新登录。
          </p>
          <button
            type="submit"
            class="btn pri"
            disabled={pwBusy || !curPw || newPw.length < 14 || newPw !== newPw2}
          >
            {pwBusy ? "更新中…" : "更新密码"}
          </button>
        </form>
      </div>
    </div>

    {#if session.admin}
      <div class="danger-zone">
        <div class="dz">
          <div style="flex:1;">
            <div style="font-weight:600; color:var(--bad);">
              轮换 Web 签名密钥
            </div>
            <div class="small muted" style="margin-top:2px;">
              立即吊销服务端所有已签发的浏览器 JWT
              会话；仅在怀疑会话泄漏时使用。
            </div>
            <div class="row mt12" style="gap:8px;">
              <input
                class="inp"
                type="password"
                aria-label="当前登录密码"
                autocomplete="current-password"
                placeholder="输入当前登录密码以解锁"
                bind:value={rotatePw}
                style="width:240px;"
              />
              <button
                type="button"
                class="btn danger"
                disabled={!rotatePw || rotateBusy}
                onclick={requestRotateWebKey}
              >
                <Icon name="key" size={14} />
                轮换 Web 签名密钥
              </button>
            </div>
          </div>
        </div>
      </div>
    {/if}
  </div>
{:else if tab === "sessions"}
  <div class="panel" style="max-width:920px;">
    <div class="ph">
      <h3>活跃与近期 Web 会话</h3>
      <span class="bd">{sessions.meta.total ?? sessions.rows.length} 条</span>
      <div class="r">
        <input
          class="inp"
          style="height:30px; width:210px;"
          aria-label="查找会话 ID 或姓名"
          placeholder="查找会话 ID 或姓名…"
          bind:value={sessionKeyword}
        />
        {#if sessions.rows.some((r) => Boolean(r.enabled) && !Boolean(r.current))}
          <button
            type="button"
            class="btn danger sm"
            onclick={revokeAllOtherSessions}
          >
            注销其他全部会话
          </button>
        {/if}
      </div>
    </div>
    {#if sessions.state === "loading" && sessions.rows.length === 0}
      <div class="empty">正在读取会话列表…</div>
    {:else if sessions.rows.length === 0}
      <div class="empty">暂无未过期会话记录。</div>
    {:else}
      <table class="tb">
        <thead>
          <tr>
            <th>会话 ID</th>
            <th>账号</th>
            <th>状态</th>
            <th>创建时间</th>
            <th>到期时间</th>
            <th style="text-align:right;">操作</th>
          </tr>
        </thead>
        <tbody>
          {#each sessions.rows as row (row.id)}
            {@const active = Boolean(row.enabled)}
            {@const current = Boolean(row.current)}
            <tr data-session-id={row.id}>
              <td class="mono" title={row.id}>
                {String(row.id).slice(0, 8)}…
                {#if current}
                  <span class="bd brand" style="margin-left:6px;">当前设备</span
                  >
                {/if}
              </td>
              <td>{row.label}</td>
              <td>
                {#if active}
                  <span class="bd ok">活跃</span>
                {:else}
                  <span class="bd">已注销</span>
                  {#if row.reason}
                    <code class="code-tag">{row.reason}</code>
                  {/if}
                {/if}
              </td>
              <td class="small muted">{exactTime(row.created, true)}</td>
              <td class="small muted">{exactTime(row.expires, true)}</td>
              <td style="text-align:right;">
                {#if active}
                  <button
                    type="button"
                    class="btn danger sm"
                    disabled={sessionBusy === row.id}
                    onclick={() => revokeSession(row)}
                  >
                    {current ? "退出当前" : "注销会话"}
                  </button>
                {:else}
                  <span class="small faint">—</span>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
{:else}
  <div class="panel" style="max-width:600px;">
    <div class="ph"><h3>界面主题</h3></div>
    <div class="pb">
      <div class="field mb0">
        <label>色彩模式</label>
        <div class="seg" role="radiogroup" aria-label="色彩模式">
          <button
            type="button"
            class:on={theme === "light"}
            onclick={() => onThemeChange("light")}
          >
            <Icon name="sun" size={14} /> 亮色
          </button>
          <button
            type="button"
            class:on={theme === "dark"}
            onclick={() => onThemeChange("dark")}
          >
            <Icon name="moon" size={14} /> 暗色
          </button>
          <button
            type="button"
            class:on={theme === "system"}
            onclick={() => onThemeChange("system")}
          >
            跟随系统
          </button>
        </div>
        <div class="hint">主题偏好仅保存在当前浏览器的本地存储中。</div>
      </div>
    </div>
  </div>
{/if}
