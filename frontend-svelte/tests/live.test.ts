import assert from "node:assert/strict";
import test from "node:test";
import { keyOf, applyFrame, initial, type View } from "../src/lib/live.ts";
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
