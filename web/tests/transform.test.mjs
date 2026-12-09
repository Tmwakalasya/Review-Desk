import assert from "node:assert/strict";
import test from "node:test";
import { camelize, isCommentableDiffRow, parsePatch, toSideBySide } from "../dist/transform.js";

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

test("toSideBySide aligns context, replacements, additions, and deletions", () => {
  const rows = parsePatch("@@ -2,4 +2,4 @@\n context\n-old\n+new\n-removed\n context\n");
  assert.deepEqual(toSideBySide(rows), [
    { kind: "hunk", left: rows[0], right: rows[0] },
    { kind: "pair", left: rows[1], right: rows[1] },
    { kind: "pair", left: rows[2], right: rows[3] },
    { kind: "pair", left: rows[4] },
    { kind: "pair", left: rows[5], right: rows[5] },
  ]);
});

test("toSideBySide keeps CRLF and terminal-newline coordinates", () => {
  const lf = parsePatch("@@ -4,1 +8,2 @@\n-old\n+new\n+\n");
  const crlf = parsePatch("@@ -4,1 +8,2 @@\r\n-old\r\n+new\r\n+\r\n");
  assert.deepEqual(toSideBySide(crlf), toSideBySide(lf));
  assert.equal(toSideBySide(lf)[2].right?.newLine, 9);
});

test("toSideBySide creates placeholders for pure additions and deletions", () => {
  const addition = toSideBySide(parsePatch("@@ -1,0 +1,1 @@\n+new\n"));
  const deletion = toSideBySide(parsePatch("@@ -1,1 +1,0 @@\n-old\n"));
  assert.equal(addition[1].left, undefined);
  assert.equal(addition[1].right?.newLine, 1);
  assert.equal(deletion[1].left?.oldLine, 1);
  assert.equal(deletion[1].right, undefined);
});

test("only source rows are commentable", () => {
  const rows = parsePatch("@@ -3,1 +3,1 @@\n-old\n+new\n");
  assert.equal(isCommentableDiffRow(rows[0]), false);
  assert.equal(isCommentableDiffRow(rows[1]), true);
  assert.equal(isCommentableDiffRow(undefined), false);
  assert.equal(rows[1].oldLine, 3);
  assert.equal(rows[2].newLine, 3);
  assert.equal(parsePatch("--- a/file\n+++ b/file\n\\ No newline at end of file\n").length, 0);
});
