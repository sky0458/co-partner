export type Row = { id: string; [key: string]: any };
export type Meta = {
  total?: number;
  attention?: number;
  claimability?: string;
  counts?: Record<string, number>;
  more?: boolean;
};
export type View = {
  rows: Row[];
  meta: Meta;
  seq: number;
  version: number;
  state: "loading" | "live" | "stale" | "forbidden" | "error" | "signedOut";
};
export type Query = {
  topic: "projects" | "agents" | "tasks" | "detail";
  project?: string;
  requirement?: string;
  status?: string;
  agent?: string;
  priority?: number;
  keyword?: string;
  page?: number;
  limit?: number;
  sort?: "recent" | "priority" | "title";
};
export type Frame = {
  type: string;
  id?: string;
  request?: string;
  seq?: number;
  version?: number;
  base?: number;
  rows?: Row[];
  order?: string[];
  upsert?: Row[];
  remove?: string[];
  meta?: Meta;
  code?: string;
};
export function keyOf(x: Record<string, unknown>): string {
  return JSON.stringify(
    Object.entries(x)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => a.localeCompare(b)),
  );
}
export const initial = (): View => ({
  rows: [],
  meta: {},
  seq: 0,
  version: 0,
  state: "loading",
});
export function applyFrame(v: View, f: Frame): View | null {
  if (f.type === "snapshot") {
    if (f.seq !== 1 || f.version !== 1 || !Array.isArray(f.rows)) return null;
    if (v.seq !== 0) return v; // Duplicate current-request snapshot cannot roll back a delta.
    const ids = f.rows.map((row) => row?.id);
    if (
      ids.some((id) => typeof id !== "string") ||
      new Set(ids).size !== ids.length
    )
      return null;
    return {
      rows: f.rows,
      meta: f.meta ?? {},
      seq: 1,
      version: 1,
      state: "live",
    };
  }
  if (
    f.type !== "delta" ||
    v.seq === 0 ||
    !Number.isSafeInteger(f.seq) ||
    !Number.isSafeInteger(f.version)
  )
    return null;
  if (f.seq! <= v.seq) return v;
  if (
    f.seq !== v.seq + 1 ||
    f.base !== v.version ||
    f.version !== v.version + 1 ||
    !f.order ||
    !f.upsert ||
    !f.remove
  )
    return null;
  const rows = new Map(v.rows.map((x) => [x.id, x]));
  for (const id of f.remove) rows.delete(id);
  for (const r of f.upsert) rows.set(r.id, r);
  const order = f.order;
  if (
    order.length !== rows.size ||
    new Set(order).size !== order.length ||
    order.some((id) => !rows.has(id))
  )
    return null;
  return {
    rows: order.map((id) => rows.get(id)!),
    meta: f.meta ?? {},
    seq: f.seq,
    version: f.version,
    state: "live",
  };
}
type Slot = {
  query: Query;
  id: string;
  request: string;
  watch: Set<(s: View) => void>;
  view: View;
};
export class LiveDesk {
  private token = "";
  private sock?: WebSocket;
  private slots = new Map<string, Slot>();
  private epoch = 0;
  private timer?: ReturnType<typeof setTimeout>;
  private ping?: ReturnType<typeof setInterval>;
  private backoff = 0;
  private n = 0;
  private heartbeat = 0;
  private out(s: Slot, v: View) {
    s.view = v;
    for (const fn of s.watch) fn(v);
  }
  private tell(s: Slot) {
    if (this.sock?.readyState !== WebSocket.OPEN) return;
    s.request = "r" + ++this.n;
    this.sock.send(
      JSON.stringify({
        op: "subscribe",
        id: s.id,
        request: s.request,
        query: s.query,
      }),
    );
  }
  observe(q: Query, fn: (v: View) => void) {
    const key = keyOf(q);
    let s = this.slots.get(key);
    if (!s) {
      s = {
        query: q,
        id: "s" + ++this.n,
        request: "",
        watch: new Set(),
        view: { ...initial(), state: this.token ? "loading" : "signedOut" },
      };
      this.slots.set(key, s);
      this.tell(s);
    }
    s.watch.add(fn);
    fn(s.view);
    return () => {
      s!.watch.delete(fn);
      if (!s!.watch.size) {
        if (this.sock?.readyState === WebSocket.OPEN)
          this.sock.send(JSON.stringify({ op: "unsubscribe", id: s!.id }));
        this.slots.delete(key);
      }
    };
  }
  login(token: string) {
    this.logout();
    this.token = token.trim();
    if (this.token) {
      for (const s of this.slots.values()) this.out(s, initial());
      void this.connect(this.epoch);
    }
  }
  logout() {
    this.token = "";
    this.epoch++;
    this.backoff = 0;
    clearTimeout(this.timer);
    clearInterval(this.ping);
    this.sock?.close();
    this.sock = undefined;
    for (const s of this.slots.values())
      this.out(s, { ...initial(), state: "signedOut" });
  }
  private retry(e: number) {
    if (e !== this.epoch || !this.token) return;
    clearInterval(this.ping);
    for (const s of this.slots.values())
      this.out(s, { ...s.view, state: "stale" });
    clearTimeout(this.timer);
    this.timer = setTimeout(
      () => void this.connect(e),
      Math.min(12000, 350 * 2 ** Math.min(this.backoff++, 6)) *
        (0.85 + Math.random() * 0.3),
    );
  }
  private async connect(e: number) {
    try {
      const r = await fetch("/ui/session", {
        method: "POST",
        credentials: "same-origin",
        headers: { Authorization: "Bearer " + this.token },
        cache: "no-store",
      });
      if (e !== this.epoch) return;
      if (r.status === 401 || r.status === 403) {
        this.logout();
        return;
      }
      if (!r.ok) throw Error();
      const url = new URL("/observe", location.href);
      url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
      const ws = new WebSocket(url);
      this.sock = ws;
      ws.onopen = () => {
        if (e !== this.epoch) {
          ws.close();
          return;
        }
        this.backoff = 0;
        this.heartbeat = Date.now();
        for (const s of this.slots.values()) {
          s.view = { ...s.view, version: 0, seq: 0 };
          this.tell(s);
        }
        this.ping = setInterval(() => {
          if (Date.now() - this.heartbeat > 28000) {
            ws.close();
            return;
          }
          if (ws.readyState === WebSocket.OPEN) ws.send('{"op":"ping"}');
        }, 10000);
      };
      ws.onmessage = (event) => {
        if (e !== this.epoch || this.sock !== ws) return;
        let f: Frame;
        try {
          f = JSON.parse(event.data);
        } catch {
          ws.close();
          return;
        }
        this.heartbeat = Date.now();
        if (f.type === "expired" || (f.type === "error" && !f.id)) {
          this.logout();
          return;
        }
        if (f.type === "pong") return;
        const s = [...this.slots.values()].find(
          (s) => s.id === f.id && s.request === f.request,
        );
        if (!s) return;
        if (f.type === "error") {
          this.out(s, {
            ...initial(),
            state:
              f.code === "FORBIDDEN" || f.code === "NOT_FOUND"
                ? "forbidden"
                : "error",
          });
          return;
        }
        const next = applyFrame(s.view, f);
        if (next === null) {
          ws.close();
          return;
        }
        this.out(s, next);
      };
      ws.onclose = () => {
        if (e === this.epoch && this.sock === ws) {
          this.sock = undefined;
          this.retry(e);
        }
      };
      ws.onerror = () => ws.close();
    } catch {
      this.retry(e);
    }
  }
}
