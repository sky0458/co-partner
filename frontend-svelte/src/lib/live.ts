export class ReviewFailure extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
  }
}
export type Row = { id: string; [key: string]: any };
export type TrustedHead = {
  sha: string;
  subject: string;
};
export type ConnectionStatus = "connected" | "reconnecting" | "offline";
export type Meta = {
  admin?: boolean;
  total?: number;
  attention?: number;
  claimability?: string;
  counts?: Record<string, number>;
  stageCounts?: Record<string, number>;
  board?: boolean;
  more?: boolean;
  bodyVersion?: string;
  bodyPageCount?: number;
  boundRepositories?: string[];
  trustedRepositories?: string[];
  defaultRepository?: string;
  defaultBaseRef?: string;
  trustedHead?: TrustedHead | null;
  actorRoles?: string[];
  currentHeadStatus?: string;
  externalClosureEligible?: boolean;
  currentRunRevision?: string | null;
  allowedDeliveryModes?: string[];
};
export type View = {
  rows: Row[];
  meta: Meta;
  seq: number;
  version: number;
  state: "loading" | "live" | "stale" | "forbidden" | "error" | "signedOut";
  errorCode?: string;
};
export type Topic =
  | "projects"
  | "executors"
  | "tasks"
  | "detail"
  | "body"
  | "inbox"
  | "manageClients"
  | "manageClientInvitations"
  | "manageKeys"
  | "manageProject"
  | "manageMembers"
  | "manageRequirement"
  | "webSessions"
  | "historyProjects"
  | "historyTasks"
  | "historyDetail";
export type Query = {
  topic: Topic;
  version?: string;
  project?: string;
  requirement?: string;
  status?: string;
  agent?: string;
  priority?: number;
  priorityBand?: "HIGH" | "MEDIUM" | "LOW";
  stage?: "TODO" | "DEVELOP" | "VALIDATE" | "REVIEW" | "DELIVER" | "DONE";
  includeArchived?: boolean;
  board?: boolean;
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
  index?: number;
  count?: number;
  bytes?: number;
  data?: string;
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
const MAX_PACKET_BYTES = 4 * 1024 * 1024;
const MAX_PART_BYTES = 256 * 1024;
const encoder = new TextEncoder();
/** Exactly one ordered logical packet per socket. No partial rows are exposed to a view. */
export class PacketParts {
  private active?: {
    id: string;
    request: string;
    seq: number;
    count: number;
    bytes: number;
    received: number;
    pieces: string[];
  };
  pending() {
    return this.active;
  }
  reset() {
    this.active = undefined;
  }
  push(f: Frame): Frame | undefined | null {
    if (
      f.type !== "part" ||
      typeof f.id !== "string" ||
      typeof f.request !== "string" ||
      !Number.isSafeInteger(f.seq) ||
      f.seq! < 1 ||
      !Number.isSafeInteger(f.count) ||
      f.count! < 2 ||
      f.count! > Math.ceil(MAX_PACKET_BYTES / MAX_PART_BYTES) + 1 ||
      !Number.isSafeInteger(f.bytes) ||
      f.bytes! < 1 ||
      f.bytes! > MAX_PACKET_BYTES ||
      !Number.isSafeInteger(f.index) ||
      f.index! < 0 ||
      f.index! >= f.count! ||
      typeof f.data !== "string"
    )
      return null;
    const partBytes = encoder.encode(f.data).length;
    if (!partBytes || partBytes > MAX_PART_BYTES) return null;
    if (!this.active) {
      if (f.index !== 0) return null;
      this.active = {
        id: f.id,
        request: f.request,
        seq: f.seq!,
        count: f.count!,
        bytes: f.bytes!,
        received: 0,
        pieces: [],
      };
    }
    const a = this.active;
    if (
      a.id !== f.id ||
      a.request !== f.request ||
      a.seq !== f.seq ||
      a.count !== f.count ||
      a.bytes !== f.bytes ||
      a.pieces.length !== f.index ||
      a.received + partBytes > a.bytes
    )
      return null;
    a.pieces.push(f.data);
    a.received += partBytes;
    if (a.pieces.length !== a.count) return undefined;
    this.reset();
    if (a.received !== a.bytes) return null;
    try {
      const result: Frame = JSON.parse(a.pieces.join(""));
      if (
        (result.type !== "snapshot" && result.type !== "delta") ||
        result.id !== a.id ||
        result.request !== a.request ||
        result.seq !== a.seq
      )
        return null;
      return result;
    } catch {
      return null;
    }
  }
}
type Slot = {
  query: Query;
  id: string;
  request: string;
  watch: Set<(s: View) => void>;
  view: View;
};
export class LiveDesk {
  /** No automatic trust fallback: the UI must verify the server's cookie state. */
  onWebSessionLost?: () => void;
  onConnectionChange?: (status: ConnectionStatus) => void;
  private connStatus: ConnectionStatus = "offline";
  private emitConnection(status: ConnectionStatus) {
    if (this.connStatus === status) return;
    this.connStatus = status;
    this.onConnectionChange?.(status);
  }
  private loseIdentity() {
    const wasWeb = !!this.webCsrf;
    this.logout();
    if (wasWeb) this.onWebSessionLost?.();
  }
  private webCsrf = "";
  private get authenticated() {
    return !!this.webCsrf;
  }
  private authHeaders(): Record<string, string> {
    if (this.webCsrf) return { "X-CP-CSRF": this.webCsrf };
    throw new Error("请先登录");
  }
  async web(action: "logout" | "revoke" | "rotate", body: object) {
    if (!this.webCsrf) throw Error("请先登录");
    const epoch = this.epoch;
    const r = await fetch("/ui/web/" + action, {
      method: "POST",
      mode: "same-origin",
      credentials: "same-origin",
      redirect: "error",
      cache: "no-store",
      headers: { ...this.authHeaders(), "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    if (epoch !== this.epoch) throw Error("登录身份已更换");
    if (!r.ok)
      throw Error(
        r.status === 401
          ? "会话已失效，请重新登录。"
          : "请求未确认，请重新检查。",
      );
    if (r.status === 204) return {};
    const out = await r.json();
    if (epoch !== this.epoch) throw Error("登录身份已更换");
    return out;
  }
  /** Explicit human action only; keep the credential private and never follow redirects with it. */
  async review(
    operation: "claim" | "submit" | "evidence" | "renew",
    body: object,
  ) {
    if (!this.authenticated) throw new Error("请先登录");
    const epoch = this.epoch;
    const r = await fetch("/ui/review/" + operation, {
      method: "POST",
      redirect: "error",
      cache: "no-store",
      credentials: this.webCsrf ? "same-origin" : "omit",
      headers: {
        "Content-Type": "application/json",
        ...this.authHeaders(),
      },
      body: JSON.stringify(body),
    });
    if (epoch !== this.epoch) throw new Error("登录身份已更换");
    const out = await r.json().catch(() => ({}));
    if (epoch !== this.epoch) throw new Error("登录身份已更换");
    if (!r.ok)
      throw new ReviewFailure(
        out.code ||
          (
            {
              401: "AUTHENTICATION_REQUIRED",
              403: "FORBIDDEN",
              404: "NOT_FOUND",
            } as Record<number, string>
          )[r.status] ||
          "HTTP_ERROR",
        out.code
          ? out.code + "：" + (out.message || "")
          : "审核请求失败：" + r.status,
      );
    return out;
  }

  async manage(
    type:
      | "identity"
      | "business"
      | "history-preview"
      | "history-commit"
      | "history-archive",
    body: object,
  ) {
    if (!this.authenticated) throw new Error("请先登录");
    const epoch = this.epoch;
    const r = await fetch("/ui/manage/" + type, {
      method: "POST",
      redirect: "error",
      cache: "no-store",
      credentials: this.webCsrf ? "same-origin" : "omit",
      headers: {
        "Content-Type": "application/json",
        ...this.authHeaders(),
      },
      body: JSON.stringify(body),
    });
    const out = await r.json().catch(() => ({}));
    if (epoch !== this.epoch) throw new Error("登录身份已更换");
    if (!r.ok)
      throw new Error(out.message || out.error || "请求失败：" + r.status);
    return out;
  }
  async changePassword(current: string, next: string) {
    if (!this.authenticated) throw new Error("请先登录");
    const r = await fetch("/ui/account/password", {
      method: "POST",
      redirect: "error",
      cache: "no-store",
      credentials: this.webCsrf ? "same-origin" : "omit",
      headers: {
        "Content-Type": "application/json",
        ...this.authHeaders(),
      },
      body: JSON.stringify({ current_password: current, new_password: next }),
    });
    if (r.status !== 204)
      throw new Error(
        r.status === 429
          ? "尝试过于频繁，请稍后重试"
          : "修改失败，请检查当前口令和新口令",
      );
  }
  private sock?: WebSocket;
  private connecting?: { attempt: string; controller: AbortController };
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
        view: {
          ...initial(),
          state: this.authenticated ? "loading" : "signedOut",
        },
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
  /** A committed HTTP mutation needs a causally newer WS snapshot for its
   * affected view. Retire its old request and discard any in-flight frames;
   * keep other subscriptions and the physical connection unchanged. */
  refreshObservation(q: Query) {
    const s = this.slots.get(keyOf(q));
    if (!s || !this.authenticated) return;
    if (this.sock?.readyState === WebSocket.OPEN)
      this.sock.send(JSON.stringify({ op: "unsubscribe", id: s.id }));
    s.id = "s" + ++this.n;
    s.request = "";
    this.out(s, initial());
    this.tell(s);
  }
  /** Explicit, scoped retry of failed observations; no polling or connection restart. */
  retryErrors() {
    if (this.sock?.readyState !== WebSocket.OPEN) return;
    for (const s of this.slots.values()) {
      if (s.view.state !== "error") continue;
      this.out(s, initial());
      this.tell(s);
    }
  }
  loginWeb(csrf: string) {
    this.logout();
    if (!csrf) return;
    this.webCsrf = csrf;
    this.emitConnection("reconnecting");
    for (const s of this.slots.values()) this.out(s, initial());
    void this.connect(this.epoch);
  }
  /** Immediately triggers a reconnect attempt when authenticated and currently disconnected. */
  reconnectNow() {
    if (!this.authenticated || this.connecting || this.sock) return;
    clearTimeout(this.timer);
    this.backoff = 0;
    this.emitConnection("reconnecting");
    void this.connect(this.epoch);
  }
  logout() {
    // Stop/retire the current exchange before clearing identity. Delivery may already be
    // in progress; the attempt nonce and epoch keep even an uncancellable reply isolated.
    const pending = this.connecting;
    if (pending) {
      pending.controller.abort();
      this.connecting = undefined;
      if (this.authenticated) {
        void fetch("/ui/session", {
          method: "DELETE",
          redirect: "error",
          credentials: "same-origin",
          headers: {
            ...this.authHeaders(),
            "X-Co-Partner-Attempt": pending.attempt,
          },
          cache: "no-store",
          keepalive: true,
        }).catch(() => {});
      }
    }
    this.webCsrf = "";
    this.epoch++;
    this.backoff = 0;
    clearTimeout(this.timer);
    clearInterval(this.ping);
    const socket = this.sock;
    this.sock = undefined;
    socket?.close();
    this.emitConnection("offline");
    for (const s of this.slots.values())
      this.out(s, { ...initial(), state: "signedOut" });
  }
  private retry(e: number) {
    if (e !== this.epoch || !this.authenticated) return;
    clearInterval(this.ping);
    this.emitConnection("reconnecting");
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
    if (e !== this.epoch || !this.authenticated || this.connecting || this.sock)
      return;
    const pending = {
      attempt: crypto.randomUUID(),
      controller: new AbortController(),
    };
    this.connecting = pending;
    const current = () => e === this.epoch && this.connecting === pending;
    try {
      const r = await fetch("/ui/session", {
        method: "POST",
        redirect: "error",
        credentials: "same-origin",
        headers: {
          ...this.authHeaders(),
          "X-Co-Partner-Attempt": pending.attempt,
        },
        signal: pending.controller.signal,
        cache: "no-store",
      });
      if (!current()) return;
      if (r.status === 401 || r.status === 403) {
        this.loseIdentity();
        return;
      }
      if (r.status !== 201) throw Error();
      const ticket = await r.json();
      if (!current()) return;
      if (
        ticket?.attempt !== pending.attempt ||
        typeof ticket.proof !== "string" ||
        !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(
          ticket.proof,
        )
      )
        throw Error();
      const url = new URL("/observe", location.href);
      url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
      const ws = new WebSocket(url, [
        "co-partner.observe.v1",
        "cp-attempt." + pending.attempt,
        "cp-proof." + ticket.proof,
      ]);
      this.sock = ws;
      ws.onopen = () => {
        if (
          !current() ||
          this.sock !== ws ||
          ws.protocol !== "co-partner.observe.v1"
        ) {
          ws.close();
          return;
        }
        this.connecting = undefined;
        this.backoff = 0;
        this.heartbeat = Date.now();
        this.emitConnection("connected");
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
      const parts = new PacketParts();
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
          this.loseIdentity();
          return;
        }
        if (f.type === "pong") return;
        const matching = (id?: string, request?: string) =>
          [...this.slots.values()].find(
            (s) => s.id === id && s.request === request,
          );
        const pendingPart = parts.pending();
        if (pendingPart && !matching(pendingPart.id, pendingPart.request))
          parts.reset();
        const s = matching(f.id, f.request);
        if (!s) return;
        if (f.type === "part") {
          const result = parts.push(f);
          if (result === null) {
            ws.close();
            return;
          }
          if (result === undefined) return;
          f = result;
        } else if (parts.pending()) {
          // The server always emits one contiguous batch. A missing/duplicated segment is not a delta.
          ws.close();
          return;
        }
        if (f.type === "error") {
          this.out(s, {
            ...initial(),
            errorCode: f.code,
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
          if (this.connecting === pending) this.connecting = undefined;
          this.retry(e);
        }
      };
      ws.onerror = () => ws.close();
    } catch {
      if (!current()) return;
      this.connecting = undefined;
      this.retry(e);
    }
  }
}
