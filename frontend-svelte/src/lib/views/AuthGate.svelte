<script lang="ts">
  import { onMount } from "svelte";
  import { signInWeb, type WebSession } from "$lib/webSession";
  import Icon from "$lib/ui/Icon.svelte";

  let {
    csrf,
    onSession,
    onRefresh,
  }: {
    csrf: string;
    onSession: (s: WebSession) => void;
    onRefresh: () => Promise<void>;
  } = $props();

  let status = $state<{
    initialized: boolean;
    available: boolean;
    csrf: string;
  } | null>(null);

  let login = $state("");
  let display = $state("");
  let code = $state("");
  let password = $state("");
  let repeat = $state("");
  let busy = $state(false);
  let notice = $state("");
  let copied = $state(false);
  let receipt = $state<{
    principal_id: string;
    login: string;
    display_name: string;
    recovery_code: string;
    credential_checkpoint: string;
  } | null>(null);

  async function refreshSetup() {
    try {
      const r = await fetch("/ui/setup", {
        cache: "no-store",
        credentials: "same-origin",
        redirect: "error",
      });
      if (!r.ok) throw Error();
      const next = await r.json();
      if (typeof next.initialized !== "boolean") throw Error();
      status = next;
      return next.initialized === true;
    } catch {
      status = null;
      notice = "初始化状态不可用，请确认可信 HTTPS 入口。";
      return false;
    }
  }

  onMount(() => {
    void refreshSetup();
    return () => {
      password = "";
      repeat = "";
      code = "";
      receipt = null;
    };
  });

  async function finishSetup() {
    if (busy || !receipt) return;
    notice = "";
    busy = true;
    try {
      // Keep the receipt and never remount the old setup form on a slow/failed read.
      if (!(await refreshSetup())) {
        if (!notice) notice = "尚未确认管理员已初始化，请重试。";
        return;
      }
      await onRefresh();
      receipt = null;
    } finally {
      busy = false;
    }
  }

  async function submitLogin(e: Event) {
    e.preventDefault();
    if (busy || !csrf) return;
    notice = "";
    busy = true;
    try {
      const s = await signInWeb(login.trim(), password);
      onSession(s);
    } catch (err) {
      notice = err instanceof Error ? err.message : "登录失败";
      await onRefresh();
    } finally {
      password = "";
      busy = false;
    }
  }

  async function submitSetup(e: Event) {
    e.preventDefault();
    if (busy || !status) return;
    if (password.length < 14 || password !== repeat) {
      notice = "新口令至少 14 个字符，且两次输入必须一致。";
      return;
    }
    busy = true;
    notice = "";
    const input = {
      code,
      login: login.trim(),
      display: display.trim(),
      password,
      csrf: status.csrf,
    };
    code = "";
    password = "";
    repeat = "";
    try {
      const r = await fetch("/ui/setup", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        redirect: "error",
        headers: {
          "Content-Type": "application/json",
          "X-CP-CSRF": status.csrf,
        },
        body: JSON.stringify(input),
      });
      if (!r.ok) {
        throw Error(
          r.status === 429
            ? "尝试频繁，请稍后重试。"
            : "初始化授权已失效、已使用或输入无效。",
        );
      }
      receipt = await r.json();
    } catch (err) {
      notice = err instanceof Error ? err.message : "初始化未完成";
      await refreshSetup();
    } finally {
      busy = false;
    }
  }

  async function copyRecovery(val: string) {
    try {
      await navigator.clipboard.writeText(val);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch {
      notice = "无法访问剪贴板，请手动复制保存。";
    }
  }
</script>

<div class="auth-screen">
  <section class="auth-box" aria-label="登录与初始化">
    <div class="cp-logo" style="padding: 0 0 8px;">
      <div class="cp-logo-mark">CP</div>
      <span>Co-Partner</span>
    </div>

    {#if receipt}
      <h1>管理员账户已建立</h1>
      <p class="small muted" style="margin: 0 0 14px;">
        登录名 <code class="mono">{receipt.login}</code> · {receipt.display_name}
      </p>
      <div class="callout warn">
        <Icon name="alert" size={16} />
        <div class="grow small">
          恢复凭据仅显示这一次，不会写入浏览器存储或日志。请立即保存至离线加密密码库。
        </div>
      </div>

      <div class="field">
        <label>恢复凭据（一次性显示）</label>
        <div class="secret">
          <output data-testid="recovery-code">{receipt.recovery_code}</output>
          <button
            type="button"
            class="btn sm"
            onclick={() => copyRecovery(receipt!.recovery_code)}
          >
            <Icon name="copy" size={12} />
            {copied ? "已复制" : "复制"}
          </button>
        </div>
      </div>

      <div class="field">
        <label>凭据检查点（非秘密，建议另存）</label>
        <div class="secret">
          <output>{receipt.credential_checkpoint}</output>
        </div>
      </div>

      <button
        type="button"
        class="btn pri"
        style="width:100%; justify-content:center;"
        disabled={busy}
        onclick={finishSetup}
      >
        我已妥善保存，前往登录
      </button>
    {:else if status}
      {#if !status.initialized}
        <h1>首次初始化管理员</h1>
        {#if !status.available}
          <p class="small muted" style="margin: 6px 0 16px;">
            请先在受保护服务器终端运行初始化签发命令以获取一次性授权码。未获授权的访问者无法建立管理员账户。
          </p>
          <button
            type="button"
            class="btn"
            style="width:100%; justify-content:center;"
            onclick={refreshSetup}
          >
            重新检查初始化状态
          </button>
        {:else}
          <p class="small muted" style="margin: 0 0 16px;">
            输入终端签发的一次性初始化授权码，建立你的唯一工作台管理员账户。
          </p>
          <form onsubmit={submitSetup}>
            <div class="field">
              <label for="cp-setup-code">一次性初始化授权码</label>
              <input
                id="cp-setup-code"
                class="inp mono"
                type="password"
                autocomplete="off"
                bind:value={code}
                placeholder="cpset_..."
                required
                maxlength="64"
              />
            </div>
            <div class="field">
              <label for="cp-setup-login">登录名</label>
              <input
                id="cp-setup-login"
                class="inp"
                autocomplete="username"
                bind:value={login}
                pattern="[a-z0-9._-]+"
                placeholder="例如：admin"
                maxlength="64"
                required
              />
            </div>
            <div class="field">
              <label for="cp-setup-display">显示名称</label>
              <input
                id="cp-setup-display"
                class="inp"
                bind:value={display}
                placeholder="例如：林舟"
                maxlength="200"
                required
              />
            </div>
            <div class="field">
              <label for="cp-setup-pw">登录密码（至少 14 位）</label>
              <input
                id="cp-setup-pw"
                class="inp"
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={password}
                required
              />
            </div>
            <div class="field">
              <label for="cp-setup-pw2">重复密码</label>
              <input
                id="cp-setup-pw2"
                class="inp"
                type="password"
                autocomplete="new-password"
                minlength="14"
                maxlength="256"
                bind:value={repeat}
                required
              />
            </div>
            <button
              type="submit"
              class="btn pri"
              style="width:100%; justify-content:center;"
              disabled={busy}
            >
              {busy ? "正在初始化…" : "确认初始化并建立管理员"}
            </button>
          </form>
        {/if}
      {:else}
        <h1>登录工作台</h1>
        <p class="small muted" style="margin: 0 0 18px;">
          使用你的管理员账号登录，实时查看需求进度、管理代理连接与执行门禁。
        </p>
        <form aria-label="登录工作台" onsubmit={submitLogin}>
          <div class="field">
            <label for="cp-login-name">登录名</label>
            <input
              id="cp-login-name"
              class="inp"
              bind:value={login}
              required
              maxlength="128"
              autocomplete="username"
              autocapitalize="none"
              spellcheck="false"
            />
          </div>
          <div class="field">
            <label for="cp-login-pw">密码</label>
            <input
              id="cp-login-pw"
              class="inp"
              type="password"
              bind:value={password}
              required
              maxlength="256"
              autocomplete="current-password"
            />
          </div>
          <button
            type="submit"
            class="btn pri"
            style="width:100%; justify-content:center; padding: 8px 14px;"
            disabled={busy || !csrf}
          >
            {busy ? "正在登录…" : "登录"}
          </button>
        </form>
        <div class="small faint mt12" style="text-align:center;">
          会话采用 HttpOnly Cookie，有效期最长 7 天
        </div>
      {/if}
    {:else if notice}
      <button type="button" class="btn" onclick={refreshSetup}
        >重新检查初始化状态</button
      >
    {:else}
      <p class="small muted">正在检查登录与初始化状态…</p>
    {/if}

    {#if notice}
      <div class="callout bad mt12" role="alert" style="margin-bottom:0;">
        <Icon name="alert" size={15} />
        <div class="grow small">{notice}</div>
      </div>
    {/if}
  </section>
</div>
