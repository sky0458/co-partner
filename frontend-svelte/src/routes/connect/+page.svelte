<script lang="ts">
  import { onMount } from "svelte";
  import "../theme.css";
  import Icon from "$lib/ui/Icon.svelte";

  let invitation = $state("");
  let name = $state("");
  let version = $state("");
  let busy = $state(false);
  let active = $state(false);
  let error = $state("");
  let notice = $state("");
  let endpoint = $state("");
  let key = $state("");
  let complete = $state(false);

  onMount(() => {
    // Respect stored workbench theme if present
    try {
      const saved = localStorage.getItem("cp-theme");
      if (saved === "dark" || saved === "light") {
        document.documentElement.dataset.theme = saved;
      } else if (window.matchMedia?.("(prefers-color-scheme: dark)").matches) {
        document.documentElement.dataset.theme = "dark";
      }
    } catch {
      // Ignore storage restrictions
    }

    const value =
      new URLSearchParams(location.hash.slice(1)).get("invite") || "";
    if (location.hash) history.replaceState(null, "", location.pathname);
    if (/^cpi_[A-Za-z0-9_-]{43}$/.test(value)) invitation = value;
    else error = "链接缺少有效邀请。请让管理员发送新的完整邀请链接。";
    active = true;
  });

  async function register(e: Event) {
    e.preventDefault();
    if (!invitation || busy || complete || !name.trim()) return;
    busy = true;
    error = "";
    try {
      const r = await fetch("/api/clients/register", {
        method: "POST",
        mode: "same-origin",
        credentials: "omit",
        cache: "no-store",
        redirect: "error",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          invitation,
          name: name.trim(),
          version: version.trim(),
        }),
      });
      if (!r.ok) {
        error =
          r.status === 401
            ? "邀请已使用、过期或被撤销，请联系管理员。"
            : r.status === 429
              ? "操作频繁，请稍后再试。"
              : "未能登记，请检查名称和网络后重试。";
        return;
      }
      const result = await r.json();
      if (
        typeof result.key?.access_key !== "string" ||
        typeof result.mcp_url !== "string"
      ) {
        throw Error();
      }
      key = result.key.access_key;
      endpoint = result.mcp_url;
      invitation = "";
      complete = true;
    } catch {
      error =
        "未能确认结果。如已登记但没有取到密钥，请管理员在客户端下新建密钥。";
    } finally {
      busy = false;
    }
  }

  async function copy(s: string) {
    try {
      await navigator.clipboard.writeText(s);
      notice = "已复制到剪贴板";
    } catch {
      notice = "无法访问剪贴板，请手动复制。";
    }
  }
</script>

<svelte:head>
  <title>接入 Co-Partner</title>
  <meta name="referrer" content="no-referrer" />
</svelte:head>

<div class="auth-screen">
  <main class="auth-box" style="width: min(490px, 94vw);">
    <div class="cp-logo" style="padding: 0 0 10px;">
      <div class="cp-logo-mark">CP</div>
      <span>Co-Partner</span>
      <span class="bd" style="margin-left:auto;">客户端接入</span>
    </div>

    {#if !complete}
      <h1>登记你的 MCP 客户端</h1>
      <p class="small muted" style="margin: 0 0 18px;">
        填写客户端名称即可取得专属访问密钥。此操作不会修改任何项目成员权限。
      </p>
      <form onsubmit={register}>
        <div class="field">
          <label for="cp-conn-name">客户端名称</label>
          <input
            id="cp-conn-name"
            class="inp"
            maxlength="96"
            bind:value={name}
            placeholder="例如：Claude Code (MacBook)"
            required
          />
        </div>
        <div class="field">
          <label for="cp-conn-ver">版本（选填）</label>
          <input
            id="cp-conn-ver"
            class="inp"
            maxlength="64"
            bind:value={version}
            placeholder="例如：1.0.0"
          />
        </div>
        <button
          type="submit"
          class="btn pri"
          style="width:100%; justify-content:center; padding: 8px 14px;"
          disabled={!active || busy || !invitation || !name.trim()}
        >
          {busy ? "正在登记…" : "登记并生成访问密钥"}
        </button>
      </form>
    {:else}
      <h1>客户端已登记</h1>
      {#if key}
        <div class="callout warn" style="margin-top:12px;">
          <Icon name="alert" size={16} />
          <div class="grow small">
            请在客户端选择 <b>Streamable HTTP</b> 与 <b>Bearer</b> 认证，填入下列两项。密钥仅显示这一次，请勿发送到聊天。
          </div>
        </div>
        <div class="field">
          <label>MCP 地址</label>
          <div class="secret">
            <output>{endpoint}</output>
            <button type="button" class="btn sm" onclick={() => copy(endpoint)}>
              <Icon name="copy" size={12} /> 复制地址
            </button>
          </div>
        </div>
        <div class="field">
          <label>Access Key</label>
          <div class="secret">
            <output>{key}</output>
            <button type="button" class="btn sm" onclick={() => copy(key)}>
              <Icon name="copy" size={12} /> 复制密钥
            </button>
          </div>
        </div>
        <button
          type="button"
          class="btn pri"
          style="width:100%; justify-content:center;"
          onclick={() => {
            key = "";
            notice = "已从当前页面清除密钥";
          }}
        >
          我已保存
        </button>
      {:else}
        <div class="callout ok" style="margin-top:12px;">
          <Icon name="checkCircle" size={16} />
          <div class="grow small">密钥已清除，现在可返回客户端测试连接。</div>
        </div>
      {/if}
    {/if}

    {#if error}
      <div class="callout bad mt12 mb0" role="alert">
        <Icon name="alert" size={15} />
        <div class="grow small">{error}</div>
      </div>
    {/if}
    {#if notice}
      <p class="small muted mt12 mb0" role="status">{notice}</p>
    {/if}
  </main>
</div>
