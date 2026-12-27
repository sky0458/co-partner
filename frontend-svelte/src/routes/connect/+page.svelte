<script lang="ts">
  import { onMount } from "svelte";
  let invitation = $state(""),
    name = $state(""),
    version = $state(""),
    busy = $state(false),
    active = $state(false),
    error = $state(""),
    notice = $state(""),
    endpoint = $state(""),
    key = $state(""),
    complete = $state(false);
  onMount(() => {
    const value =
      new URLSearchParams(location.hash.slice(1)).get("invite") || "";
    if (location.hash) history.replaceState(null, "", location.pathname);
    if (/^cpi_[A-Za-z0-9_-]{43}$/.test(value)) invitation = value;
    else error = "链接缺少有效邀请。请让管理员发送新的完整邀请链接。";
    active = true;
  });
  async function register() {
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
      )
        throw Error();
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
      notice = "已复制";
    } catch {
      notice = "无法访问剪贴板，请手动复制。";
    }
  }
</script>

<svelte:head
  ><title>接入 Co-Partner</title><meta
    name="referrer"
    content="no-referrer"
  /></svelte:head
>
<main>
  <header>Co-Partner / 客户端接入</header>
  {#if !complete}<h1>登记你的客户端</h1>
    <p>填写名称即可取得该客户端的访问密钥。此操作不会修改项目权限。</p>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void register();
      }}
    >
      <label
        >客户端名称<input
          maxlength="96"
          bind:value={name}
          placeholder="例如：Muse"
          required
        /></label
      >
      <label>版本（选填）<input maxlength="64" bind:value={version} /></label>
      <button
        type="submit"
        disabled={!active || busy || !invitation || !name.trim()}
        >{busy ? "正在登记…" : "登记并生成访问密钥"}</button
      >
    </form>
  {:else}<h1>客户端已登记</h1>
    {#if key}<p>
        选择 Streamable HTTP 和 Bearer
        认证，分别填入下列两项。不需要其他字段。密钥只显示这一次，不要发送到聊天。
      </p>
      <label>MCP 地址<output>{endpoint}</output></label><button
        onclick={() => copy(endpoint)}>复制地址</button
      >
      <label>Access Key<output>{key}</output></label><button
        onclick={() => copy(key)}>复制密钥</button
      >
      <button
        onclick={() => {
          key = "";
          notice = "已从当前页面清除密钥";
        }}>我已保存</button
      >{:else}<p>现在可返回客户端测试连接。</p>{/if}{/if}
  {#if error}<p role="alert">{error}</p>{/if}{#if notice}<p role="status">
      {notice}
    </p>{/if}
</main>

<style>
  :global(body) {
    margin: 0;
    font-family: system-ui, sans-serif;
    background: #f3f5f8;
    color: #18263a;
  }
  main {
    max-width: 32rem;
    margin: 8vh auto;
    padding: 2rem;
    background: white;
    border: 1px solid #dce1e7;
    border-radius: 1rem;
  }
  header {
    font-size: 0.85rem;
    color: #485a70;
  }
  label,
  output,
  input {
    display: block;
  }
  label {
    margin: 1.25rem 0 0.4rem;
  }
  input,
  output {
    width: 100%;
    box-sizing: border-box;
    padding: 0.65rem;
    border: 1px solid #a8b4c0;
    border-radius: 0.4rem;
    overflow-wrap: anywhere;
  }
  button {
    margin: 0.4rem 0.4rem 0.4rem 0;
    padding: 0.65rem 1rem;
    border-radius: 0.4rem;
    border: 1px solid #465974;
    background: #243854;
    color: white;
  }
  button:disabled {
    opacity: 0.55;
  }
  p {
    line-height: 1.5;
  }
</style>
