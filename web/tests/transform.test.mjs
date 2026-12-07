import assert from "node:assert/strict";
import test from "node:test";
import { camelize, parsePatch } from "../dist/transform.js";

test("camelize preserves values and maps bridge field names", () => {
  assert.deepEqual(camelize({ repo_root: "repo", nested_value: { file_count: 2 } }), {
    repoRoot: "repo",
    nestedValue: { fileCount: 2 },
  });
});

test("parsePatch preserves line coordinates and diff kinds", () => {
  assert.deepEqual(parsePatch("@@ -2,2 +2,2 @@ context\n-old\n+new\n same\n"), [
    { kind: "hunk", text: "@@ -2,2 +2,2 @@ context" },
    { kind: "removed", oldLine: 2, text: "old" },
    { kind: "added", newLine: 2, text: "new" },
    { kind: "context", oldLine: 3, newLine: 3, text: "same" },
  ]);
});
