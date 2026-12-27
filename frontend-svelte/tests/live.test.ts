import assert from "node:assert/strict";
import test from "node:test";
import {
  PacketParts,
  keyOf,
  applyFrame,
  initial,
  type View,
  type Frame,
} from "../src/lib/live.ts";
test("stable object ordering, never conflate different projects", () => {
  assert.equal(
    keyOf({ project: "P", page: 1 }),
    keyOf({ page: 1, project: "P" }),
  );
  assert.notEqual(
    keyOf({ project: "P", page: 1 }),
    keyOf({ project: "Q", page: 1 }),
  );
});
test("snapshot, delta upserts/removals/order, skip duplicates and reject gaps", () => {
  const a = applyFrame(initial(), {
    type: "snapshot",
    seq: 1,
    version: 1,
    rows: [
      { id: "b", n: 0 },
      { id: "a", n: 1 },
    ],
    meta: { total: 2 },
  }) as View;
  const b = applyFrame(a, {
    type: "delta",
    seq: 2,
    version: 2,
    base: 1,
    upsert: [{ id: "c", n: 2 }],
    remove: ["b"],
    order: ["c", "a"],
    meta: { total: 2 },
  }) as View;
  assert.deepEqual(
    b.rows.map((r) => r.id),
    ["c", "a"],
  );
  assert.equal(applyFrame(b, { type: "delta", seq: 2, version: 2 }), b);
  assert.equal(
    applyFrame(b, { type: "delta", seq: 4, version: 4, base: 2 }),
    null,
  );
});
test("new request requires a snapshot; duplicates never rewind earlier revisions", () => {
  const frame = { type: "snapshot", seq: 1, version: 1, rows: [{ id: "a" }] };
  const first = applyFrame(initial(), frame) as View;
  const second = applyFrame(first, {
    type: "delta",
    seq: 2,
    base: 1,
    version: 2,
    upsert: [{ id: "b" }],
    remove: ["a"],
    order: ["b"],
  }) as View;
  assert.equal(applyFrame(second, frame), second);
  assert.equal(
    applyFrame(initial(), {
      type: "delta",
      seq: 1,
      base: 0,
      version: 1,
      upsert: [{ id: "b" }],
      remove: [],
      order: ["b"],
    }),
    null,
  );
  assert.equal(
    applyFrame(initial(), { ...frame, rows: [{ id: "same" }, { id: "same" }] }),
    null,
  );
});

test("wide packet assembly is atomic and bounded", () => {
  const encoder = new TextEncoder();
  const original: Frame = {
    type: "snapshot",
    id: "s",
    request: "r",
    seq: 1,
    version: 1,
    rows: [{ id: "a", title: ("甲😀" + String.fromCharCode(1)).repeat(95000) }],
  };
  const serialized = JSON.stringify(original);
  let chunk = "",
    size = 0;
  const all: string[] = [];
  for (const scalar of serialized) {
    const bytes = encoder.encode(scalar).length;
    if (size + bytes > 256 * 1024) {
      all.push(chunk);
      chunk = "";
      size = 0;
    }
    chunk += scalar;
    size += bytes;
  }
  if (chunk) all.push(chunk);
  const parts: Frame[] = all.map((data, index) => ({
    type: "part",
    id: "s",
    request: "r",
    seq: 1,
    index,
    count: all.length,
    bytes: encoder.encode(serialized).length,
    data,
  }));
  assert.ok(parts.length > 1);
  const buffer = new PacketParts();
  for (const part of parts.slice(0, -1))
    assert.equal(buffer.push(part), undefined);
  assert.deepEqual(buffer.push(parts.at(-1)!), original);
  const bad = new PacketParts();
  assert.equal(bad.push(parts[1]), null);
  bad.reset();
  assert.equal(bad.push(parts[0]), undefined);
  assert.equal(bad.push({ ...parts[1], request: "other" }), null);
  bad.reset();
  assert.equal(bad.push({ ...parts[0], bytes: 4 * 1024 * 1024 + 1 }), null);
  bad.reset();
  assert.equal(
    bad.push({ ...parts[0], data: "x".repeat(256 * 1024 + 1) }),
    null,
  );
  bad.reset();
  assert.equal(bad.push(parts[0]), undefined);
  bad.reset();
  assert.equal(bad.push(parts[1]), null);
});
