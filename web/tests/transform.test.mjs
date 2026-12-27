import assert from "node:assert/strict";
import test from "node:test";
import {
  annotateUnifiedIntraline,
  buildExpandedDiff,
  buildFileTree,
  camelize,
  computeIntralineDiff,
  countPatchLines,
  detectLanguage,
  extendDraftRange,
  extractSourceLines,
  formatCommentRange,
  formatFeedbackPrompt,
  isCommentableDiffRow,
  isGeneratedOrLockfile,
  matchesSideComment,
  matchesUnifiedComment,
  mergeSyntaxAndIntraline,
  parseCommentBody,
  parsePatch,
  parseReviewIdFromLocation,
  sideCellTarget,
  sideCellTooltip,
  toSideBySide,
  tokenizeSyntax,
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

test("computeIntralineDiff highlights changed tokens and falls back on full rewrites", () => {
  const diff = computeIntralineDiff(
    "const start = page * pageSize;",
    "const start = (page - 1) * pageSize;",
  );
  assert.equal(diff.oldSegments.map(s => s.text).join(""), "const start = page * pageSize;");
  assert.equal(diff.newSegments.map(s => s.text).join(""), "const start = (page - 1) * pageSize;");
  assert.ok(diff.newSegments.some(s => s.changed && s.text.includes("1")));
  assert.ok(diff.newSegments.some(s => !s.changed && s.text.includes("const start = ")));

  // Completely dissimilar lines suppress redundant full-line intraline highlights.
  const rewritten = computeIntralineDiff("alpha()", "1234567890 + xyz");
  assert.equal(rewritten.oldSegments.every(s => !s.changed), true);
  assert.equal(rewritten.newSegments.every(s => !s.changed), true);
});

test("annotateUnifiedIntraline pairs consecutive removed/added blocks", () => {
  const rows = parsePatch("@@ -1,2 +1,2 @@\n-const limit = 10;\n+const limit = 25;\n return limit;\n");
  const annotated = annotateUnifiedIntraline(rows);
  assert.ok(annotated[1].segments?.some(s => s.changed && s.text === "10"));
  assert.ok(annotated[2].segments?.some(s => s.changed && s.text === "25"));
  assert.equal(annotated[3].segments, undefined);
});

test("tokenizeSyntax supports multiple languages and reconstructs lines verbatim", () => {
  const samples = [
    ["src/app.ts", 'export async function load(id: number): Promise<User> { return fetch(`/u/${id}`); } // ok'],
    ["src/lib.rs", '#[derive(Debug)] pub fn handle(count: usize) -> Result<String> { Ok("hi".into()) }'],
    ["scripts/run.py", '@dataclass\ndef parse(n: int = 42): # comment'],
    ["config.json", '  "timeoutMs": 3000, "enabled": true'],
    ["query.sql", "SELECT id, name FROM reviews WHERE status = 'approved' -- done"],
    ["main.go", 'func main() { fmt.Println("hello") }'],
    ["App.swift", 'struct DeskView: View { let count: Int = 5 }'],
  ];
  for (const [path, line] of samples) {
    const tokens = tokenizeSyntax(line, path);
    assert.equal(tokens.map(t => t.text).join(""), line, `verbatim reconstruction for ${path}`);
    assert.ok(tokens.some(t => t.kind !== "plain"), `expected syntax tokens for ${path}`);
  }
  assert.equal(detectLanguage("src/main.rs"), "rust");
  assert.equal(detectLanguage("src/ui.tsx"), "js");
  assert.equal(detectLanguage("Dockerfile"), "shell");

  // Merging syntax + intraline preserves both kinds and changed flags.
  const tokens = tokenizeSyntax("const limit = 25;", "app.ts");
  const { newSegments } = computeIntralineDiff("const limit = 10;", "const limit = 25;");
  const merged = mergeSyntaxAndIntraline(tokens, newSegments);
  assert.equal(merged.map(s => s.text).join(""), "const limit = 25;");
  assert.ok(merged.some(s => s.text === "25" && s.kind === "number" && s.changed));
  assert.ok(merged.some(s => s.text === "const" && s.kind === "keyword" && !s.changed));
});

test("buildFileTree compacts single-child directories and sorts dirs before files", () => {
  const tree = buildFileTree([
    { path: "README.md", change: "modified", viewed: true, added: 2, removed: 1, comments: 0 },
    { path: "src/components/diff/view.ts", change: "added", viewed: false, added: 40, removed: 0, comments: 2 },
    { path: "src/components/diff/style.css", change: "modified", viewed: false, added: 5, removed: 3, comments: 0 },
    { path: "Cargo.toml", change: "modified", viewed: false, added: 1, removed: 0, comments: 0 },
  ]);
  assert.equal(tree[0].kind, "dir");
  assert.equal(tree[0].name, "src/components/diff");
  assert.deepEqual(tree[0].children.map(c => c.name), ["style.css", "view.ts"]);
  assert.deepEqual(tree.slice(1).map(c => c.name), ["Cargo.toml", "README.md"]);
  assert.deepEqual(countPatchLines("@@ -1,2 +1,3 @@\n-old\n+new1\n+new2\n ctx\n"), { added: 2, removed: 1 });
});

test("buildExpandedDiff exposes gaps and reveals context lines on demand", () => {
  const after = Array.from({ length: 12 }, (_, i) => `line ${i + 1}`).join("\n") + "\n";
  const patch = "@@ -5,2 +5,2 @@\n-line 5\n+LINE 5\n line 6\n";
  const collapsed = buildExpandedDiff(patch, after, after, new Map());
  assert.equal(collapsed[0].kind, "gap");
  assert.equal(collapsed[0].gap.position, "top");
  assert.equal(collapsed[0].gap.count, 4);
  assert.equal(collapsed.at(-1).kind, "gap");
  assert.equal(collapsed.at(-1).gap.position, "bottom");
  assert.equal(collapsed.at(-1).gap.count, 6);

  const expanded = buildExpandedDiff(patch, after, after, new Map([[collapsed[0].gap.id, 4]]));
  assert.equal(expanded[0].kind, "row");
  assert.equal(expanded[0].row.newLine, 1);
  assert.equal(expanded[0].row.text, "line 1");
});

test("parseCommentBody splits prose and suggestion blocks and extractSourceLines pulls exact lines", () => {
  const body = "Fix off-by-one:\n```suggestion\nconst start = (page - 1) * pageSize;\n```\nThanks!";
  const parts = parseCommentBody(body);
  assert.deepEqual(parts, [
    { kind: "text", text: "Fix off-by-one:" },
    { kind: "suggestion", code: "const start = (page - 1) * pageSize;" },
    { kind: "text", text: "Thanks!" },
  ]);
  const extracted = extractSourceLines({ after: "a\nb\nc\nd\n" }, 2, 3, "new");
  assert.equal(extracted, "b\nc");
});

test("formatFeedbackPrompt builds agent-ready Markdown with ordered comments and code context", () => {
  const md = formatFeedbackPrompt({
    reviewId: 4,
    reviewTitle: "Keep drafts when switching rooms",
    repoRoot: "/repo/sideband",
    branch: "feat/drafts",
    base: "abcdef1234567890",
    roundNumber: 2,
    request: "Don't lose drafts when switching rooms.",
    files: [
      { path: "src/rooms.ts", after: "line 1\nline 2\nconst x = take() as string;\nline 4\nline 5\n" },
      { path: "src/tilde.ts", after: "const sep = \"~~~\";\nconst ok = true;\n" },
    ],
    comments: [
      { id: 3, path: "src/tilde.ts", line: 2, side: "new", body: "Keep it simple." },
      { id: 2, path: "src/rooms.ts", line: 3, side: "new", body: "Remove the cast.\n```suggestion\nconst x = take();\n```" },
      { id: 1, body: "Add a regression test." },
    ],
  });
  assert.ok(md.includes("# Review Feedback · #4 Keep drafts when switching rooms"));
  assert.ok(md.includes("Repository: /repo/sideband · Branch: feat/drafts · Round: 2 · Base: abcdef1"));
  assert.ok(md.includes("## 1. General"));
  assert.ok(md.includes("## 2. src/rooms.ts:3"));
  assert.ok(md.includes("> 3 | const x = take() as string;"));
  assert.ok(md.includes("Remove the cast."));
  assert.ok(md.includes("```suggestion\nconst x = take();\n```"));
  assert.ok(md.includes("Note: fenced `suggestion` blocks contain concrete replacement code for the referenced lines."));
  assert.ok(md.includes("~~~~\n  1 | const sep = \"~~~\";\n> 2 | const ok = true;\n~~~~"));
  assert.ok(md.includes("Please address each item above carefully and keep unrelated code unchanged."));
  assert.ok(md.indexOf("## 1. General") < md.indexOf("## 2. src/rooms.ts:3"));
  assert.ok(md.indexOf("## 2. src/rooms.ts:3") < md.indexOf("## 3. src/tilde.ts:2"));
});

test("parseReviewIdFromLocation reads positive review IDs from hash and query strings", () => {
  assert.equal(parseReviewIdFromLocation({ hash: "#review=12", search: "" }), 12);
  assert.equal(parseReviewIdFromLocation({ hash: "#tab=files&review=7", search: "?review=3" }), 7);
  assert.equal(parseReviewIdFromLocation({ hash: "", search: "?review=9" }), 9);
  assert.equal(parseReviewIdFromLocation({ hash: "#review=0", search: "?review=-2" }), undefined);
  assert.equal(parseReviewIdFromLocation({ hash: "#review=abc", search: "" }), undefined);
  assert.equal(parseReviewIdFromLocation(undefined), undefined);
});
