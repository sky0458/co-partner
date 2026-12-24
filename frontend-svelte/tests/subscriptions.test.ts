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
    readyState = 0;
    sent: any[] = [];
    onopen?: () => void;
    onclose?: () => void;
    onmessage?: (e: { data: string }) => void;
    constructor() {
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
  set("fetch", async () => ({ ok: true, status: 204 }));
  const desk = new LiveDesk();
  let left: View | undefined;
  let right: View | undefined;
  try {
    const x = desk.observe({ topic: "tasks", page: 0 }, (v) => (left = v));
    const y = desk.observe({ page: 0, topic: "tasks" }, (v) => (right = v));
    desk.login("ephemeral fixture");
    await new Promise((r) => setTimeout(r, 0));
    const ws = instances[0];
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
    x();
    assert.equal(ws.sent.length, 1);
    y();
    assert.equal(ws.sent[1].op, "unsubscribe");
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
