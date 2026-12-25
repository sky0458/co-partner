<script lang="ts">
  import { onMount } from "svelte";
  import { Button } from "flowbite-svelte";
  import { signInWeb, type WebSession } from "$lib/webSession";
  let {
    csrf,
    onSession,
    onRefresh,
  }: {
    csrf: string;
    onSession: (s: WebSession) => void;
    onRefresh: () => Promise<void>;
  } = $props();
  async function enter() {
    if (busy || !csrf) return;
    notice = "";
    busy = true;
    try {
      const s = await signInWeb(login.trim(), password, csrf);
      onSession(s);
    } catch (e) {
      notice = e instanceof Error ? e.message : "登录失败";
      await onRefresh();
    } finally {
      password = "";
      busy = false;
    }
  }
  let status = $state<{
      initialized: boolean;
      available: boolean;
      csrf: string;
    } | null>(null),
    invitation = $state(false),
    login = $state(""),
    display = $state(""),
    code = $state(""),
    password = $state(""),
    repeat = $state(""),
    busy = $state(false),
    notice = $state(""),
    receipt = $state<{
      principal_id: string;
      login: string;
      display_name: string;
      recovery_code: string;
      credential_checkpoint: string;
    } | null>(null);
  async function refresh() {
    try {
      const r = await fetch("/ui/setup", {
        cache: "no-store",
        credentials: "same-origin",
        redirect: "error",
      });
      if (!r.ok) throw Error();
      status = await r.json();
    } catch {
      notice = "初始化状态不可用，请确认可信 HTTPS 入口。";
    }
  }
  onMount(() => {
    void refresh();
    return () => {
      password = "";
      repeat = "";
      code = "";
      receipt = null;
    };
  });
  async function submit() {
    if (busy || !status) return;
    if (password.length < 14 || password !== repeat) {
      notice = "新口令至少14字符，且两次输入必须一致。";
      return;
    }
    busy = true;
    notice = "";
    const input = {
      code,
      login: invitation ? "" : login,
      display: invitation ? "" : display,
      password,
      csrf: status.csrf,
    };
    code = "";
    password = "";
    repeat = "";
    try {
      const r = await fetch(invitation ? "/ui/invitation" : "/ui/setup", {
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
      if (!r.ok)
        throw Error(
          r.status === 429
            ? "尝试频繁，请稍后重试。"
            : "授权已失效、已使用或输入无效。",
        );
      receipt = await r.json();
    } catch (e) {
      notice = e instanceof Error ? e.message : "初始化未完成";
      await refresh();
    } finally {
      busy = false;
    }
  }
</script>

<section class="admin-card enrollment" aria-label="登录与初始化">
  {#if receipt}
    <h2>本人账户已建立</h2>
    <p>登录名：{receipt.login} · {receipt.display_name}</p>
    <p>
      恢复凭据仅显示这一次，请立即保存在你独立加密的密码库。它不会写入浏览器存储或系统日志。
    </p>
    <label
      >恢复凭据<output class="secret-output" data-testid="recovery-code"
        >{receipt.recovery_code}</output
      ></label
    >
    <label
      >凭据检查点（非秘密，需另存）<output
        >{receipt.credential_checkpoint}</output
      ></label
    >
    <Button
      onclick={() => {
        receipt = null;
        invitation = false;
        void refresh();
      }}>我已妥善保存，继续登录</Button
    >
  {:else if status}
    {#if !status.initialized || invitation}
      <h2>{invitation ? "接受本人登记邀请" : "首次初始化"}</h2>
      {#if !invitation && !status.available}<p role="status">
          等待管理员在受保护服务器终端签发一次性初始化授权。未获得授权的访问者不能建立首位管理员。
        </p>
        <Button onclick={refresh}>重新检查</Button>
      {:else}
        <form
          onsubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
          class="admin-form"
        >
          <label
            >{invitation ? "本人收到的邀请授权" : "一次性初始化授权"}<input
              type="password"
              autocomplete="off"
              bind:value={code}
              required
              maxlength="64"
            /></label
          >
          {#if !invitation}<label
              >本人登录名<input
                autocomplete="username"
                bind:value={login}
                pattern="[a-z0-9._-]+"
                maxlength="64"
                required
              /></label
            ><label
              >显示名称<input
                bind:value={display}
                maxlength="200"
                required
              /></label
            >{/if}
          <label
            >新口令<input
              type="password"
              autocomplete="new-password"
              minlength="14"
              maxlength="256"
              bind:value={password}
              required
            /></label
          >
          <label
            >重复新口令<input
              type="password"
              autocomplete="new-password"
              minlength="14"
              maxlength="256"
              bind:value={repeat}
              required
            /></label
          >
          <Button type="submit" disabled={busy}
            >{invitation
              ? "确认建立本人账户"
              : "确认初始化并建立本人管理员"}</Button
          >
          {#if invitation}<button
              type="button"
              onclick={() => {
                invitation = false;
                code = "";
                password = "";
                repeat = "";
              }}>返回登录</button
            >{/if}
        </form>
      {/if}
    {:else}
      <p class="auth-kicker">CO-PARTNER / WORKSPACE</p>
      <h2>登录工作台</h2>
      <p class="auth-copy">使用你的 Co-Partner 账号，继续查看项目和任务。</p>
      <form
        class="web-login"
        onsubmit={(e) => {
          e.preventDefault();
          void enter();
        }}
      >
        <label
          >登录名<input
            bind:value={login}
            required
            maxlength="128"
            autocomplete="username"
            autocapitalize="none"
            spellcheck="false"
          /></label
        >
        <label
          >密码<input
            type="password"
            bind:value={password}
            required
            maxlength="256"
            autocomplete="current-password"
          /></label
        >
        <button class="auth-primary" type="submit" disabled={busy || !csrf}
          >{busy ? "正在登录…" : "登录"}</button
        >
      </form>
      <div class="auth-foot">
        <small>会话有效期最长 7 天</small><button
          class="textbtn"
          onclick={() => {
            invitation = true;
            password = "";
            notice = "";
            void refresh();
          }}>接受账号邀请</button
        >
      </div>
    {/if}
  {:else}<p>检查登录与初始化状态…</p>{/if}
  {#if notice}<p role="alert">{notice}</p>{/if}
</section>
