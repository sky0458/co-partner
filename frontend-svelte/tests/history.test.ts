import assert from "node:assert/strict";
import { test } from "node:test";
import {
  parseHistoricalBatch,
  readyForPreview,
  historyStatusLabel,
} from "../src/lib/history.ts";
const source = () => ({
  batch_id: "11111111-1111-4111-8111-111111111111",
  projects: [
    {
      key: "fixture-project",
      name: "Synthetic project",
      repository_url: "https://github.com/example/synthetic",
      owner_principal_id: "22222222-2222-4222-8222-222222222222",
      link: {
        mode: "existing",
        project_id: "33333333-3333-4333-8333-333333333333",
      },
      tasks: [
        {
          key: "item:1",
          title: "Synthetic task",
          external_status: "DEVICE_UNVERIFIED",
          completed_at: null,
          evidence_at: "2026-01-01T00:00:00Z",
          source: "Fixture",
          source_url: null,
          commit_sha: null,
          ci_url: null,
          notes: "Not verified on a device",
        },
      ],
    },
  ],
});
test("historical import requires fresh owner and explicit link selection", () => {
  const batch = parseHistoricalBatch(JSON.stringify(source()));
  assert.equal(batch.projects[0].owner_principal_id, null);
  assert.deepEqual(batch.projects[0].link, { mode: "metadata" });
  assert.equal(readyForPreview(batch), false);
  batch.projects[0].owner_principal_id = "22222222-2222-4222-8222-222222222222";
  assert.equal(readyForPreview(batch), true);
  assert.equal(
    historyStatusLabel(batch.projects[0].tasks[0].external_status),
    "实机未验证",
  );
});
test("a claimed lifecycle DONE must not become an external status", () => {
  const input = source();
  input.projects[0].tasks[0].external_status = "DONE";
  assert.throws(() => parseHistoricalBatch(JSON.stringify(input)), /外部状态/);
});
test("does not accept ambiguous dates, duplicate records, secret-bearing URLs", () => {
  const ambiguous = source();
  ambiguous.projects[0].tasks[0].evidence_at = "2026-01-01";
  assert.throws(
    () => parseHistoricalBatch(JSON.stringify(ambiguous)),
    /RFC3339/,
  );
  const dup = source();
  dup.projects[0].tasks.push(dup.projects[0].tasks[0]);
  assert.throws(() => parseHistoricalBatch(JSON.stringify(dup)), /重复/);
  const unsafe = source();
  unsafe.projects[0].repository_url = "https://user:secret@example.com";
  assert.throws(() => parseHistoricalBatch(JSON.stringify(unsafe)), /账号口令/);
});
