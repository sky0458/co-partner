<script lang="ts">
  import { tick } from "svelte";
  import { initial, type LiveDesk, type Row, type View } from "./live";
  let {
    desk,
    kind,
    label,
    value = $bindable(""),
  }: {
    desk: LiveDesk;
    kind: "HUMAN" | "EXECUTOR";
    label: string;
    value?: string;
  } = $props();
  const uid = $props.id();
  const size = 10;
  let text = $state(""),
    term = $state(""),
    page = $state(0),
    active = $state(-1),
    open = $state(false),
    result = $state<View>(initial()),
    selected = $state<Row | null>(null),
    root = $state<HTMLElement>(),
    input = $state<HTMLInputElement>();
  let opts = $derived(
    result.state === "live"
      ? result.rows.filter((x) => x.enabled && x.kind === kind)
      : [],
  );
  $effect(() => {
    if (!open) return;
    const k = kind,
      keyword = term,
      p = page;
    result = initial();
    active = -1;
    let stop: (() => void) | undefined;
    const subscribe = () => {
      stop = desk.observe(
        {
          topic: "manageUsers",
          status: "ENABLED_" + k,
          keyword: keyword.trim() || undefined,
          page: p,
          limit: size,
        },
        (v) => (result = v),
      );
    };
    const timer = keyword ? setTimeout(subscribe, 110) : undefined;
    if (!timer) subscribe();
    return () => {
      clearTimeout(timer);
      stop?.();
    };
  });
  $effect(() => {
    if (!value && selected) {
      selected = null;
      text = "";
    }
  });
  function editing(v: string) {
    value = "";
    selected = null;
    text = v;
    page = 0;
    term = v;
    open = true;
  }
  function show() {
    if (open) return;
    page = 0;
    term = "";
    open = true;
    active = -1;
  }
  function pick(r: Row) {
    selected = r;
    value = r.id;
    text = r.label;
    open = false;
    active = -1;
    input?.focus();
  }
  function dismiss() {
    open = false;
    active = -1;
    text = selected?.label ?? "";
  }
  function keypress(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (open) {
        e.preventDefault();
        e.stopPropagation();
        dismiss();
      }
      return;
    }
    if (e.key === "Tab") {
      dismiss();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      show();
      if (opts.length)
        active =
          active === -1
            ? e.key === "ArrowDown"
              ? 0
              : opts.length - 1
            : (active + (e.key === "ArrowDown" ? 1 : -1) + opts.length) %
              opts.length;
      void tick().then(() =>
        root
          ?.querySelector("[aria-selected=true]")
          ?.scrollIntoView({ block: "nearest" }),
      );
    } else if (e.key === "Enter" && open) {
      e.preventDefault();
      if (opts[active]) pick(opts[active]);
    } else if (open && ["PageDown", "PageUp"].includes(e.key)) {
      e.preventDefault();
      if (e.key === "PageUp" && page) page--;
      if (e.key === "PageDown" && (page + 1) * size < (result.meta.total ?? 0))
        page++;
    }
  }
</script>

<div
  class="principal-picker"
  bind:this={root}
  onfocusout={(e) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) dismiss();
  }}
>
  <label for={uid + "-input"}>{label}</label>
  <input
    id={uid + "-input"}
    bind:this={input}
    role="combobox"
    aria-autocomplete="list"
    aria-expanded={open}
    aria-controls={uid + "-list"}
    aria-activedescendant={open && opts[active]
      ? uid + "-option-" + active
      : undefined}
    autocomplete="off"
    maxlength="100"
    placeholder={kind === "HUMAN" ? "搜索真人姓名或登录名" : "搜索代理名称"}
    value={text}
    onfocus={show}
    onclick={show}
    oninput={(e) => editing(e.currentTarget.value)}
    onkeydown={keypress}
  />
  {#if open}
    <div class="picker-popup">
      <div role="listbox" id={uid + "-list"} aria-label={label}>
        {#each opts as r, i (r.id)}
          <div
            role="option"
            tabindex="-1"
            id={uid + "-option-" + i}
            aria-selected={i === active}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => pick(r)}
            onkeydown={(e) => {
              if (e.key === "Enter") pick(r);
            }}
          >
            <strong>{r.label}</strong><small
              >{r.login || r.kind} · {r.id.slice(0, 8)}</small
            >
          </div>
        {/each}
      </div>
      {#if !opts.length}<p role="status">
          {result.state === "live"
            ? "没有匹配的已启用主体"
            : result.state === "loading"
              ? "正在查询…"
              : "未取得数据，请检查连接或权限"}
        </p>{/if}
      {#if page > 0 || (result.meta.total ?? 0) > size}<div
          class="picker-pages"
        >
          <button
            type="button"
            disabled={!page}
            onclick={() => {
              page--;
              input?.focus();
            }}>上一页</button
          ><span>{page + 1}</span><button
            type="button"
            disabled={(page + 1) * size >= (result.meta.total ?? 0)}
            onclick={() => {
              page++;
              input?.focus();
            }}>下一页</button
          >
        </div>{/if}
    </div>
  {/if}
  {#if value && selected}<small class="picker-selected"
      >已选：{selected.label} · {selected.id.slice(0, 8)}
      <button
        type="button"
        onclick={() => {
          editing("");
          input?.focus();
        }}>清除</button
      ></small
    >{/if}
</div>
