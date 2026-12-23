import test from "node:test";
import assert from "node:assert/strict";
import { summarizeRanges } from "../src/completion-ranges.ts";

test("source filters keep pending checks across sources and respect author policies", () => {
  const rows = [
    {
      author: "甲",
      source: "JM",
      state: "complete",
      lastCompleteAt: 10,
      issueCount: 1,
    },
    {
      author: "甲",
      source: "Pica",
      state: "idle",
      lastCompleteAt: null,
      lastAttemptAt: 20,
      issueCount: 2,
    },
    { author: "乙", source: "JM", state: "idle", lastCompleteAt: null },
  ];
  const policies = [{ source: "Pica", author: "甲", queries: ["别名"] }];
  const jm = summarizeRanges(rows, policies, "甲", "JM");
  assert.deepEqual(jm, {
    ranges: [rows[0]],
    pendingScopes: 1,
    issueCount: 1,
    catalogScopes: 1,
    lastCheck: 10,
    lastFullCheck: 10,
    allComplete: true,
    allPages: true,
    incremental: false,
  });
  const all = summarizeRanges(rows, policies, "甲", "all");
  assert.equal(all.lastCheck, 20);
  assert.equal(all.allComplete, false);
  assert.equal(all.issueCount, 3);
  assert.equal(summarizeRanges(rows, policies, "未知", "all").allPages, false);
});
test("an incremental check cannot certify a full catalog after a query change", () => {
  const rows = [
    {
      source: "JM",
      author: "甲",
      lastCheckMode: "incremental",
      state: "complete",
      lastCompleteAt: 10,
      queryFingerprint: "old",
    },
  ];
  const summary = summarizeRanges(
    rows,
    [{ source: "JM", author: "甲", queries: ["甲"], queryFingerprint: "new" }],
    "",
    "all",
  );
  assert.equal(summary.incremental, true);
  assert.equal(summary.allPages, false);
  assert.equal(summary.catalogScopes, 0);
  assert.equal(summary.lastFullCheck, 0);
});
