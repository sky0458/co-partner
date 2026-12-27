import test from "node:test";
import assert from "node:assert/strict";
import { LiveDesk, type Frame, type View } from "../src/lib/live.ts";
test("refcounts subscriptions, drops unrelated responses and purges on sign out", async () => {
  const originals = Object.fromEntries(
    ["fetch", "location", "WebSocket"].map((k) => [
      k,
      Object.getOwnPropertyDescriptor(globalThis, k),
    ]),
  );
  let instances: Double[] = [];
  class Double {
    static OPEN = 1;
    protocol = "co-partner.observe.v1";
    readyState = 0;
    sent: any[] = [];
    onopen?: () => void;
    onclose?: () => void;
    onmessage?: (e: { data: string }) => void;
    protocols: string[];
    constructor(_url: URL, protocols: string[]) {
      this.protocols = protocols;
      instances.push(this);
    }
    send(s: string) {
      this.sent.push(JSON.parse(s));
    }
    close() {
      this.readyState = 3;
      this.onclose?.();
    }
    frame(x: Frame) {
      this.onmessage?.({ data: JSON.stringify(x) });
    }
  }
  const set = (k: string, value: unknown) =>
    Object.defineProperty(globalThis, k, {
      configurable: true,
      value,
      writable: true,
    });
  set("location", { href: "https://unit.invalid/path", protocol: "https:" });
  set("WebSocket", Double);
  set("fetch", async (_url: string, init: RequestInit) => ({
    ok: true,
    status: 201,
    json: async () => ({
      attempt: (init.headers as Record<string, string>)["X-Co-Partner-Attempt"],
      proof: "5af89ed1-410b-419d-ad37-9c4c7fd658fd",
    }),
  }));
  const desk = new LiveDesk();
  let left: View | undefined;
  let right: View | undefined;
  try {
    const x = desk.observe({ topic: "tasks", page: 0 }, (v) => (left = v));
    const y = desk.observe({ page: 0, topic: "tasks" }, (v) => (right = v));
    desk.loginWeb("ephemeral fixture");
    await new Promise((r) => setTimeout(r, 0));
    const ws = instances[0];
    assert.equal(ws.protocols[0], "co-partner.observe.v1");
    assert.match(ws.protocols[1], /^cp-attempt\.[0-9a-f-]{36}$/);
    assert.match(ws.protocols[2], /^cp-proof\.[0-9a-f-]{36}$/);
    ws.readyState = 1;
    ws.onopen!();
    assert.equal(ws.sent.length, 1);
    const { id, request } = ws.sent[0];
    ws.frame({
      type: "snapshot",
      id,
      request: "superseded",
      seq: 1,
      version: 1,
      rows: [{ id: "leak" }],
    });
    assert.equal(left?.rows.length, 0);
    ws.frame({
      type: "snapshot",
      id,
      request,
      seq: 1,
      version: 1,
      rows: [{ id: "1" }],
    });
    assert.deepEqual(left?.rows, right?.rows);
    // An explicit post-commit refresh must retire the previous request, not
    // leave actionable stale data exposed while a fresh snapshot is in flight.
    const zed = desk.observe({ topic: "projects" }, () => {});
    desk.refreshObservation({ page: 0, topic: "tasks" });
    assert.equal(left?.state, "loading");
    assert.equal(right?.rows.length, 0);
    assert.equal(ws.sent[2].op, "unsubscribe");
    assert.equal(ws.sent[2].id, id);
    const fresh = ws.sent[3];
    assert.equal(fresh.op, "subscribe");
    assert.notEqual(fresh.id, id);
    ws.frame({
      type: "delta",
      id,
      request,
      seq: 2,
      base: 1,
      version: 2,
      upsert: [{ id: "stale" }],
      remove: ["1"],
      order: ["stale"],
    });
    assert.equal(left?.rows.length, 0);
    ws.frame({
      type: "snapshot",
      id: fresh.id,
      request: fresh.request,
      seq: 1,
      version: 1,
      rows: [{ id: "latest" }],
    });
    assert.deepEqual(left?.rows, [{ id: "latest" }]);
    assert.deepEqual(right?.rows, [{ id: "latest" }]);
    x();
    assert.equal(ws.sent.length, 4);
    y();
    assert.equal(ws.sent[4].op, "unsubscribe");
    assert.equal(ws.sent[4].id, fresh.id);
    zed();
    const z = desk.observe({ topic: "tasks", page: 2 }, (v) => (right = v));
    desk.logout();
    assert.equal(right?.state, "signedOut");
    assert.equal(right?.rows.length, 0);
    z();
  } finally {
    desk.logout();
    for (const [k, v] of Object.entries(originals)) {
      if (v) Object.defineProperty(globalThis, k, v);
      else Reflect.deleteProperty(globalThis, k);
    }
  }
});
