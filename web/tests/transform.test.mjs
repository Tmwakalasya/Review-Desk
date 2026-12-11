import assert from "node:assert/strict";
import test from "node:test";
import {
  camelize,
  extendDraftRange,
  formatCommentRange,
  isCommentableDiffRow,
  isGeneratedOrLockfile,
  matchesSideComment,
  matchesUnifiedComment,
  parsePatch,
  sideCellTarget,
  sideCellTooltip,
  toSideBySide,
  unifiedRowTarget,
  unifiedRowTooltip,
} from "../dist/transform.js";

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
    "+++ a/file",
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

test("tooltips display newLine on context and added rows and oldLine on removed rows", () => {
  const [, context, removed, added] = parsePatch("@@ -10,2 +20,2 @@\n same\n-old\n+new\n");
  assert.equal(unifiedRowTooltip(context), "Current line 20");
  assert.equal(unifiedRowTooltip(removed), "Base line 11");
  assert.equal(unifiedRowTooltip(added), "Current line 21");

  assert.equal(sideCellTooltip(context, "left"), "Base line 10");
  assert.equal(sideCellTooltip(context, "right"), "Current line 20");
  assert.equal(sideCellTooltip(removed, "left"), "Base line 11");
  assert.equal(sideCellTooltip(added, "right"), "Current line 21");

  assert.deepEqual(unifiedRowTarget(context), { line: 20, side: "new" });
  assert.deepEqual(unifiedRowTarget(removed), { line: 11, side: "old" });
  assert.deepEqual(sideCellTarget(context, "left"), { line: 10, side: "old" });
  assert.deepEqual(sideCellTarget(context, "right"), { line: 20, side: "new" });
});

test("unified removed row never matches a new-side comment", () => {
  const [hunk, context, removed, added] = parsePatch("@@ -10,2 +20,2 @@\n same\n-old\n+new\n");
  assert.equal(matchesUnifiedComment(hunk, { line: 10, side: "old" }), false);
  assert.equal(matchesUnifiedComment(removed, { line: 11, side: "old" }), true);
  assert.equal(matchesUnifiedComment(removed, { line: 11, side: "new" }), false);
  assert.equal(matchesUnifiedComment(removed, { line: 11 }), false);

  assert.equal(matchesUnifiedComment(context, { line: 20, side: "new" }), true);
  assert.equal(matchesUnifiedComment(context, { line: 20 }), true);
  assert.equal(matchesUnifiedComment(context, { line: 10, side: "old" }), false);
  assert.equal(matchesUnifiedComment(context, { line: 20, side: "old" }), false);

  assert.equal(matchesUnifiedComment(added, { line: 21, side: "new" }), true);
  assert.equal(matchesUnifiedComment(added, { line: 21, side: "old" }), false);
  assert.equal(matchesUnifiedComment(added, { side: "new" }), false);
});

test("side-by-side context comments match strictly their own column with zero duplication", () => {
  const [, context, removed, added] = parsePatch("@@ -10,2 +20,2 @@\n same\n-old\n+new\n");
  const newOnContext = { line: 20, side: "new" };
  const implicitNewOnContext = { line: 20 };
  const oldOnContext = { line: 10, side: "old" };

  assert.equal(matchesSideComment(context, "left", newOnContext), false);
  assert.equal(matchesSideComment(context, "right", newOnContext), true);
  assert.equal(matchesSideComment(context, "left", implicitNewOnContext), false);
  assert.equal(matchesSideComment(context, "right", implicitNewOnContext), true);
  assert.equal(matchesSideComment(context, "left", oldOnContext), true);
  assert.equal(matchesSideComment(context, "right", oldOnContext), false);

  assert.equal(matchesSideComment(removed, "left", { line: 11, side: "old" }), true);
  assert.equal(matchesSideComment(removed, "left", { line: 11, side: "new" }), false);
  assert.equal(matchesSideComment(added, "right", { line: 21, side: "new" }), true);
  assert.equal(matchesSideComment(added, "right", { line: 21, side: "old" }), false);
  assert.equal(matchesSideComment(undefined, "left", { line: 11, side: "old" }), false);
});

test("isGeneratedOrLockfile matches lockfiles and generated artifacts across path styles", () => {
  const collapsed = [
    "Cargo.lock",
    "crates/core/Cargo.lock",
    "web\\package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "App.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved",
    "ios/Podfile.lock",
    "poetry.lock",
    "uv.lock",
    "composer.lock",
    "Gemfile.lock",
    "go.sum",
    "dist/bundle.min.js",
    "assets/app.min.css",
    "proto/review.pb.go",
    "src/schema.generated.ts",
    "src/schema.generated.d.ts",
    "lib/models/review.g.dart",
  ];
  for (const path of collapsed) {
    assert.equal(isGeneratedOrLockfile(path), true, `expected collapsed: ${path}`);
  }

  const normal = [
    "",
    "src/main.rs",
    "Cargo.toml",
    "package.json",
    "go.mod",
    "src/generated.ts",
    "src/foo.generated.",
    ".min.js",
    "min.js",
    "pb.go",
    "g.dart",
    "MyCargo.lock",
    "web/dist/main.js",
    "web/dist/style.css",
  ];
  for (const path of normal) {
    assert.equal(isGeneratedOrLockfile(path), false, `expected expanded: ${path}`);
  }
});

test("formatCommentRange formats general, file, single-line, and multi-line anchors", () => {
  assert.equal(formatCommentRange(), "General");
  assert.equal(formatCommentRange(undefined, 10, 12, "new"), "General");
  assert.equal(formatCommentRange("src/app.ts"), "src/app.ts");
  assert.equal(formatCommentRange("src/app.ts", 42), "src/app.ts:42 (current)");
  assert.equal(formatCommentRange("src/app.ts", 42, null, "new"), "src/app.ts:42 (current)");
  assert.equal(formatCommentRange("src/app.ts", 42, undefined, "old"), "src/app.ts:42 (base)");
  assert.equal(formatCommentRange("src/app.ts", 42, 42, "new"), "src/app.ts:42 (current)");
  assert.equal(formatCommentRange("src/app.ts", 42, 51, "new"), "src/app.ts:42-51 (current)");
  assert.equal(formatCommentRange("src/app.ts", 42, 51, "old"), "src/app.ts:42-51 (base)");
  assert.equal(formatCommentRange("src/app.ts", 51, 42, "new"), "src/app.ts:42-51 (current)");
});

test("extendDraftRange normalizes bounds, collapses equal endpoints, and resets across file/side", () => {
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 10, side: "new" }, { path: "a.ts", line: 15, side: "new" }),
    { path: "a.ts", line: 10, endLine: 15, side: "new" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 15, side: "new" }, { path: "a.ts", line: 10, side: "new" }),
    { path: "a.ts", line: 10, endLine: 15, side: "new" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 10, endLine: 15, side: "new" }, { path: "a.ts", line: 10, side: "new" }),
    { path: "a.ts", line: 10, endLine: undefined, side: "new" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 8, side: "old" }, { path: "a.ts", line: 4, side: "old" }),
    { path: "a.ts", line: 4, endLine: 8, side: "old" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 10, side: "old" }, { path: "a.ts", line: 12, side: "new" }),
    { path: "a.ts", line: 12, endLine: undefined, side: "new" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts", line: 10, side: "new" }, { path: "b.ts", line: 12, side: "new" }),
    { path: "b.ts", line: 12, endLine: undefined, side: "new" },
  );
  assert.deepEqual(
    extendDraftRange({ path: "a.ts" }, { path: "a.ts", line: 12, side: "new" }),
    { path: "a.ts", line: 12, endLine: undefined, side: "new" },
  );
});

test("range comments anchor cleanly at endLine in unified and side-by-side modes", () => {
  const [, ctx1, rem1, rem2, add1, add2, ctx2] = parsePatch(
    "@@ -10,4 +20,4 @@\n ctx1\n-old1\n-old2\n+new1\n+new2\n ctx2\n",
  );
  const newRange = { line: 20, endLine: 22, side: "new" };
  const oldRange = { line: 10, endLine: 12, side: "old" };

  assert.equal(matchesUnifiedComment(ctx1, newRange), false);
  assert.equal(matchesUnifiedComment(add1, newRange), false);
  assert.equal(matchesUnifiedComment(add2, newRange), true);
  assert.equal(matchesUnifiedComment(ctx2, newRange), false);
  assert.equal(matchesUnifiedComment(rem1, oldRange), false);
  assert.equal(matchesUnifiedComment(rem2, oldRange), true);
  assert.equal(matchesUnifiedComment(add2, oldRange), false);
  assert.equal(matchesUnifiedComment(add2, { endLine: 22, side: "new" }), false);
  assert.equal(matchesUnifiedComment(ctx1, { line: 20, endLine: null, side: "new" }), true);

  assert.equal(matchesSideComment(ctx1, "right", newRange), false);
  assert.equal(matchesSideComment(add1, "right", newRange), false);
  assert.equal(matchesSideComment(add2, "right", newRange), true);
  assert.equal(matchesSideComment(add2, "left", newRange), false);
  assert.equal(matchesSideComment(ctx1, "left", oldRange), false);
  assert.equal(matchesSideComment(rem1, "left", oldRange), false);
  assert.equal(matchesSideComment(rem2, "left", oldRange), true);
  assert.equal(matchesSideComment(rem2, "right", oldRange), false);
  assert.equal(matchesSideComment(add2, "right", { endLine: 22, side: "new" }), false);
});
