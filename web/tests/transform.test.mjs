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
  const actual = parsePatch("@@ -2,2 +2,2 @@ context\n-old\n+new\n same\n");

  assert.deepEqual(actual, [
    { kind: "hunk", text: "@@ -2,2 +2,2 @@ context" },
    { kind: "removed", oldLine: 2, text: "old" },
    { kind: "added", newLine: 2, text: "new" },
    { kind: "context", oldLine: 3, newLine: 3, text: "same" },
  ]);
});

test("parsePatch treats CRLF and LF patches identically", () => {
  const patch = "@@ -2,2 +2,2 @@ context\n-old\n+new\n same\n";
  assert.deepEqual(parsePatch(patch.replaceAll("\n", "\r\n")), parsePatch(patch));
});

test("parsePatch preserves an empty context line before the terminal newline", () => {
  assert.deepEqual(parsePatch("@@ -1,1 +1,1 @@\n \n"), [
    { kind: "hunk", text: "@@ -1,1 +1,1 @@" },
    { kind: "context", oldLine: 1, newLine: 1, text: "" },
  ]);
});

test("parsePatch handles mixed hunks, non-1 starts, and no-newline notices", () => {
  assert.deepEqual(parsePatch([
    "diff --git a/file b/file",
    "--- a/file",
    "+++ b/file",
    "@@ -10,3 +20,4 @@ context",
    " context",
    "-old",
    "+new",
    "+another",
    "\\ No newline at end of file",
  ].join("\n")), [
    { kind: "hunk", text: "@@ -10,3 +20,4 @@ context" },
    { kind: "context", oldLine: 10, newLine: 20, text: "context" },
    { kind: "removed", oldLine: 11, text: "old" },
    { kind: "added", newLine: 21, text: "new" },
    { kind: "added", newLine: 22, text: "another" },
  ]);
});
