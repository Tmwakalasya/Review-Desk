import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import vm from "node:vm";
import * as transforms from "../dist/transform.js";

// Exercise the shipped controller with a tiny DOM and a controllable bridge.
// No production test hooks or browser dependencies are needed.
function controller(bridge) {
  const nodes = new Map();
  class Element {
    children = []; value = ""; textContent = ""; listeners = {}; style = {};
    scrollTop = 0; rebuilds = 0; className = ""; title = ""; type = ""; disabled = false; hidden = false;
    constructor(tag = "") { this.tag = tag; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.rebuilds += 1; this.children = children; }
    addEventListener(type, listener) { (this.listeners[type] ??= []).push(listener); }
    dispatch(type, event = {}) { for (const listener of this.listeners[type] ?? []) listener(event); }
    setAttribute() {}
    focus() {}
    setSelectionRange() {}
    get childElementCount() { return this.children.length; }
  }
  const document = {
    getElementById(id) { if (!nodes.has(id)) nodes.set(id, new Element(id)); return nodes.get(id); },
    querySelector() { return null; },
    createElement(tag) { return new Element(tag); }, createTextNode(value) { return String(value); },
    addEventListener() {}, activeElement: undefined,
  };
  const context = vm.createContext({ ...transforms, document, HTMLTextAreaElement: Element, HTMLInputElement: Element,
    window: { __TAURI__: { core: { invoke: bridge } } }, localStorage: { getItem() { return null; }, setItem() {} },
    navigator: {}, performance: { now: () => Date.now() }, setInterval() {}, console });
  const source = fs.readFileSync(new URL("../dist/main.js", import.meta.url), "utf8")
    .replace(/^import .*;\n/, "").replace(/^void refresh\(\);$/m, "");
  vm.runInContext(source + "\nglobalThis.api = {state, loadReview, loadRound, refresh, targetComment, submitComment, submitVerdict, closeReview, deleteComment, toggleViewed, renderDetails, renderDiff, renderSetup, previewSetup, applySetup, startTutorial, advanceTutorial, exitTutorial, visibleFiles, activate};", context);
  return { ...context.api, nodes, Element };
}
function fixture(id = 1, number = 1) {
  const info = { number, id: number };
  return { review: { id, title: "Review", repoRoot: "/repo", status: "needs_review", rounds: [info], lookFor: [] },
    round: { info, files: [{ path: "file", change: "modified", viewed: false }], comments: [] } };
}
function install(c, value = fixture()) {
  Object.assign(c.state, value, { selectedId: value.review.id, selectedRound: value.round.info.number, selectedFile: "file" });
}
function findAll(node, predicate, out = []) {
  if (!node || typeof node !== "object") return out;
  if (predicate(node)) out.push(node);
  for (const child of node.children ?? []) findAll(child, predicate, out);
  return out;
}

test("draft text and anchor survive review, round, target and verdict changes", async () => {
  const calls = []; const c = controller((...args) => { calls.push(args); }); install(c);
  c.state.draft = { body: "keep me", path: "file", line: 2, side: "old" };
  await c.loadReview(2, false); await c.loadRound(1, 2, false); c.targetComment(); await c.submitVerdict("approved");
  assert.equal(calls.length, 0); assert.equal(c.state.draft.body, "keep me");
  assert.equal(c.state.draft.path, "file"); assert.equal(c.state.draft.line, 2);
  assert.equal(c.state.selectedId, 1); assert.equal(c.state.selectedRound, 1);
});

test("typing during an in-flight navigation prevents retargeting the draft", async () => {
  let resolve; const c = controller(() => new Promise(done => { resolve = done; })); install(c);
  const loading = c.loadReview(2, false); c.state.draft.body = "typed while loading";
  resolve(fixture(2).review); await loading;
  assert.equal(c.state.selectedId, 1); assert.equal(c.state.draft.body, "typed while loading");
});

test("late reads cannot replace a newer selection", async () => {
  let resolveOld;
  const c = controller((command, { id }) => {
    if (id === 2) return new Promise(done => { resolveOld = done; });
    return Promise.resolve(command === "load_review" ? fixture(id).review : fixture(id).round);
  }); install(c);
  const old = c.loadReview(2, false); await c.loadReview(3, false);
  resolveOld(fixture(2).review); await old;
  assert.equal(c.state.selectedId, 3);
});

test("failed composite refresh leaves all displayed detail coherent", async () => {
  const c = controller((command) => command === "load_interdiff" ? Promise.reject(new Error("read failed")) : Promise.resolve(command === "load_review" ? fixture(1, 2).review : fixture(1, 2).round));
  install(c); await c.loadRound(1, 2, false);
  assert.equal(c.state.selectedRound, 1); assert.equal(c.state.round.info.number, 1);
  assert.equal(c.state.review.rounds[0].number, 1);
});

test("successful comment clears the draft and failure retains it", async () => {
  let fail = true;
  const c = controller((command) => {
    if (command === "add_comment" && fail) return Promise.reject(new Error("stale round"));
    return Promise.resolve(command === "load_review" ? fixture().review : fixture().round);
  }); install(c); c.state.draft = { body: "save", path: "file", line: 1, side: "new" };
  await c.submitComment(); assert.equal(c.state.draft.body, "save");
  fail = false; await c.submitComment(); assert.equal(c.state.draft.body, "");
});

test("incremental file list exposes reverted paths absent from the full round", () => {
  const c = controller(() => {}); install(c); c.state.onlySince = true;
  c.state.interdiff = { earlier: 1, files: [{ path: "reverted", kind: "changed", backToBase: true }] };
  c.renderDetails();
  const serialized = JSON.stringify(c.nodes.get("review-pane"));
  assert.ok(serialized.includes("reverted")); assert.equal(c.visibleFiles()[0].path, "reverted");
});

test("pointer activation works when WebView2 does not synthesize click until after pointerup", () => {
  const c = controller(() => {});
  const node = new c.Element();
  let activations = 0;
  c.activate(node, () => { activations += 1; });
  node.dispatch("pointerup", { button: 0 });
  node.dispatch("click");
  assert.equal(activations, 1);
  node.dispatch("pointerup", { button: 0 });
  assert.equal(activations, 2);
});

test("setup preview and apply round-trip preserves raw snake_case keys and path input", async () => {
  const rawPlan = {
    repo_root: "/workspace/demo",
    steps: [{ path: "/workspace/demo/AGENTS.md", action: "created", detail: "agent instructions", before: null, after: "# guide" }],
    agent: "codex",
    command: "review-desk",
    allow_claude: false,
    require_approval: false,
    database: "/tmp/reviews.db",
    mcp: false,
    remove_mcp: false,
  };
  const calls = [];
  const c = controller((command, args) => {
    calls.push([command, args]);
    if (command === "setup_preview") return Promise.resolve(rawPlan);
    if (command === "setup_apply") return Promise.resolve(rawPlan);
    if (command === "list_reviews") return Promise.resolve([]);
    return Promise.resolve({});
  });

  c.state.page = "setup";
  c.state.setupPath = "/workspace/demo";
  c.renderSetup();
  const rebuildsBeforePoll = c.nodes.get("review-pane").rebuilds;

  // Desk polling must not clobber the setup screen or call list_reviews.
  await c.refresh();
  assert.equal(calls.length, 0);
  assert.equal(c.nodes.get("review-pane").rebuilds, rebuildsBeforePoll);

  await c.previewSetup();
  assert.equal(c.state.setupPlan.repoRoot, "/workspace/demo");
  assert.equal(c.state.rawSetupPlan.repo_root, "/workspace/demo");
  assert.equal(c.state.rawSetupPlan.allow_claude, false);
  const inputs = findAll(c.nodes.get("review-pane"), n => n.tag === "input");
  assert.equal(inputs[0].value, "/workspace/demo");

  await c.applySetup();
  const applyCall = calls.find(([command]) => command === "setup_apply");
  assert.ok(applyCall);
  assert.deepEqual(applyCall[1].plan, rawPlan);
  assert.equal("repoRoot" in applyCall[1].plan, false);
  assert.equal("allowClaude" in applyCall[1].plan, false);
  assert.equal(c.state.page, "desk");
});

test("background refresh avoids rebuilding unchanged diff and preserves scrollTop on updates", async () => {
  let comments = [];
  const c = controller((command) => {
    if (command === "list_reviews") {
      return Promise.resolve([{ id: 1, title: "Review", repo_root: "/repo", status: "needs_review", rounds: 1, files: 1 }]);
    }
    if (command === "load_review") {
      return Promise.resolve({
        id: 1, title: "Review", repo_root: "/repo", status: "needs_review", look_for: [],
        rounds: [{ id: 1, number: 1, base: "abc", submitted_at: 1, file_count: 1 }],
      });
    }
    if (command === "load_round") {
      return Promise.resolve({
        info: { id: 1, number: 1, base: "abc", submitted_at: 1, file_count: 1 },
        files: [{ path: "file", change: "modified", patch: "@@ -1,1 +1,1 @@\n-old\n+new\n", viewed: false }],
        comments,
      });
    }
    return Promise.resolve({});
  });

  await c.loadReview(1, false);
  const diffPane = c.nodes.get("diff-pane");
  const reviewPane = c.nodes.get("review-pane");
  const initialDiffRebuilds = diffPane.rebuilds;
  const initialReviewRebuilds = reviewPane.rebuilds;
  diffPane.scrollTop = 340;
  reviewPane.scrollTop = 120;

  // Unchanged background refresh must not clear or rebuild either pane.
  await c.refresh();
  assert.equal(diffPane.rebuilds, initialDiffRebuilds);
  assert.equal(reviewPane.rebuilds, initialReviewRebuilds);
  assert.equal(diffPane.scrollTop, 340);
  assert.equal(reviewPane.scrollTop, 120);

  // Changed data re-renders and restores scrollTop for the same file/round.
  comments = [{ id: 10, path: "file", line: 1, side: "new", body: "updated", created_at: 2 }];
  await c.refresh();
  assert.equal(diffPane.rebuilds, initialDiffRebuilds + 1);
  assert.equal(reviewPane.rebuilds, initialReviewRebuilds + 1);
  assert.equal(diffPane.scrollTop, 340);
  assert.equal(reviewPane.scrollTop, 120);
});

test("deleteComment and toggleViewed guard against concurrent writes", async () => {
  let resolveWrite;
  const calls = [];
  const c = controller((command, args) => {
    calls.push([command, args]);
    if (command === "delete_comment" || command === "set_viewed") {
      return new Promise(done => { resolveWrite = done; });
    }
    return Promise.resolve(command === "load_review" ? fixture().review : fixture().round);
  });
  install(c);

  const deleting = c.deleteComment({ id: 9, body: "note", createdAt: 1 });
  await c.deleteComment({ id: 9, body: "note", createdAt: 1 });
  await c.toggleViewed(c.state.round.files[0]);
  await c.refresh();
  assert.equal(calls.length, 1);
  assert.equal(calls[0][0], "delete_comment");
  resolveWrite({});
  await deleting;

  calls.length = 0;
  const toggling = c.toggleViewed(c.state.round.files[0]);
  await c.toggleViewed(c.state.round.files[0]);
  await c.deleteComment({ id: 9, body: "note", createdAt: 1 });
  assert.equal(calls.length, 1);
  assert.equal(calls[0][0], "set_viewed");
  resolveWrite({});
  await toggling;
});

test("tutorial routes commands to tutorial mode, blocks desk polling, advances, and exits", async () => {
  const calls = [];
  let status = "needs_review";
  let rounds = [{ id: 1, number: 1, base: "tutorial-base", submitted_at: 1, file_count: 1 }];
  const c = controller((command, args) => {
    calls.push([command, args]);
    if (command === "tutorial_start") return Promise.resolve({ id: 42 });
    if (command === "tutorial_advance") {
      status = "needs_review";
      rounds = [
        { id: 1, number: 1, base: "tutorial-base", verdict: "changes_requested", submitted_at: 1, file_count: 1 },
        { id: 2, number: 2, base: "tutorial-base", submitted_at: 2, file_count: 1 },
      ];
      return Promise.resolve({ round: 2 });
    }
    if (command === "tutorial_end") return Promise.resolve({});
    if (command === "load_review") {
      return Promise.resolve({ id: 42, title: "Paginate a list", repo_root: "/tmp/t/Sample project", status, rounds, look_for: [] });
    }
    if (command === "load_round") {
      const info = rounds.find(r => r.number === args.number) ?? rounds.at(-1);
      return Promise.resolve({
        info,
        files: [{ path: "src/pagination.js", change: "modified", patch: "@@ -1,1 +1,1 @@\n-old\n+new\n", viewed: false }],
        comments: [{ id: 1, path: "src/pagination.js", line: 2, side: "new", body: "fix offset", created_at: 1 }],
      });
    }
    if (command === "load_interdiff") {
      return Promise.resolve({ earlier: 1, base_moved: false, files: [{ path: "src/pagination.js", kind: "changed", patch: "@@ -1,1 +1,1 @@\n-bad\n+good\n", back_to_base: false }] });
    }
    if (command === "set_verdict") {
      status = args.verdict;
      rounds[0].verdict = args.verdict;
      return Promise.resolve({ round: 1 });
    }
    if (command === "list_reviews") return Promise.resolve([]);
    return Promise.resolve({});
  });

  await c.startTutorial();
  assert.equal(c.state.page, "tutorial");
  assert.equal(c.state.selectedId, 42);
  assert.equal(calls.find(([cmd]) => cmd === "load_review")[1].tutorial, true);
  assert.equal(calls.find(([cmd]) => cmd === "load_round")[1].tutorial, true);

  // Desk polling must not call list_reviews or clear tutorial state.
  const countBeforePoll = calls.length;
  await c.refresh();
  assert.equal(calls.length, countBeforePoll);
  assert.equal(c.state.page, "tutorial");
  assert.equal(c.state.selectedId, 42);

  await c.submitVerdict("changes_requested");
  assert.equal(calls.find(([cmd]) => cmd === "set_verdict")[1].tutorial, true);
  const serializedBanner = JSON.stringify(c.nodes.get("review-pane"));
  assert.ok(serializedBanner.includes("Show agent's revision"));
  assert.ok(serializedBanner.includes("Exit tutorial"));

  await c.advanceTutorial();
  assert.equal(c.state.selectedRound, 2);
  assert.equal(calls.find(([cmd]) => cmd === "load_interdiff")[1].tutorial, true);

  await c.exitTutorial();
  assert.equal(c.state.page, "desk");
  assert.ok(calls.some(([cmd]) => cmd === "tutorial_end"));
  assert.ok(calls.some(([cmd]) => cmd === "list_reviews"));
});

test("rendered diffs avoid context duplication, cross-side leaks, and wrong tooltips", () => {
  const c = controller(() => {});
  const data = fixture();
  data.round.files[0].patch = "@@ -10,2 +20,2 @@\n same\n-old\n+new\n";
  data.round.comments = [
    { id: 1, path: "file", line: 20, side: "new", body: "ctx-new-comment", createdAt: 1 },
    { id: 2, path: "file", line: 10, side: "old", body: "ctx-old-comment", createdAt: 2 },
    { id: 3, path: "file", line: 11, side: "new", body: "new-11-no-leak", createdAt: 3 },
    { id: 4, path: "file", line: 11, side: "old", body: "removed-11-comment", createdAt: 4 },
  ];
  install(c, data);

  c.state.diffMode = "side-by-side";
  c.renderDiff();
  const sideSerialized = JSON.stringify(c.nodes.get("diff-pane"));
  assert.equal(sideSerialized.split("ctx-new-comment").length - 1, 1);
  assert.equal(sideSerialized.split("ctx-old-comment").length - 1, 1);
  assert.equal(sideSerialized.split("removed-11-comment").length - 1, 1);
  assert.equal(sideSerialized.split("new-11-no-leak").length - 1, 0);

  const sideButtons = findAll(c.nodes.get("diff-pane"), n => n.className === "side-line");
  assert.equal(sideButtons[0].title, "Base line 10");
  assert.equal(sideButtons[1].title, "Current line 20");
  // Left cell only renders oldLine (10), right cell only renders newLine (20).
  const leftLines = findAll(sideButtons[0], n => n.className === "line").map(n => n.children.join(""));
  const rightLines = findAll(sideButtons[1], n => n.className === "line").map(n => n.children.join(""));
  assert.deepEqual(leftLines, ["10"]);
  assert.deepEqual(rightLines, ["20"]);

  // Clicking left cell of context line targets old side; right cell targets new side.
  sideButtons[0].dispatch("pointerup", { button: 0 });
  assert.deepEqual({ ...c.state.draft }, { body: "", path: "file", line: 10, side: "old" });
  sideButtons[1].dispatch("pointerup", { button: 0 });
  assert.deepEqual({ ...c.state.draft }, { body: "", path: "file", line: 20, side: "new" });

  // In incremental interdiff mode, left column blocks old-side comments cleanly.
  c.state.onlySince = true;
  c.state.interdiff = { earlier: 1, baseMoved: false, files: [{ path: "file", kind: "changed", patch: "@@ -10,2 +20,2 @@\n same\n-old\n+new\n", backToBase: false }] };
  c.state.draft = { body: "" };
  c.renderDiff();
  const interdiffButtons = findAll(c.nodes.get("diff-pane"), n => n.className === "side-line");
  interdiffButtons[0].dispatch("pointerup", { button: 0 });
  assert.equal(c.nodes.get("error").hidden, false);
  assert.equal(c.state.draft.line, undefined);
  c.state.onlySince = false;

  // Unified mode tooltip uses newLine on context and blocks new-side comments on removed lines.
  c.state.diffMode = "unified";
  c.renderDiff();
  const unifiedSerialized = JSON.stringify(c.nodes.get("diff-pane"));
  assert.equal(unifiedSerialized.split("ctx-new-comment").length - 1, 1);
  assert.equal(unifiedSerialized.split("removed-11-comment").length - 1, 1);
  assert.equal(unifiedSerialized.split("new-11-no-leak").length - 1, 0);
  const unifiedButtons = findAll(c.nodes.get("diff-pane"), n => n.className.startsWith("diff-row ") && n.tag === "button");
  assert.equal(unifiedButtons[0].title, "Current line 20");
  assert.equal(unifiedButtons[1].title, "Base line 11");
  assert.equal(unifiedButtons[2].title, "Current line 21");
});

test("closeReview and v0.7.0 digest, attention, and evidence sections render cleanly", async () => {
  let status = "needs_review";
  const calls = [];
  const c = controller((command, args) => {
    calls.push([command, args]);
    if (command === "close_review") {
      status = "closed";
      return Promise.resolve({});
    }
    if (command === "load_review") {
      return Promise.resolve({
        id: 1, title: "Review", repo_root: "/repo", status, look_for: [],
        rounds: [{ id: 1, number: 1, base: "abc", submitted_at: 1, file_count: 1, snapshot_digest: "aaaaaaaaaaaa9999" }],
      });
    }
    if (command === "load_round") {
      return Promise.resolve({
        info: { id: 1, number: 1, base: "abc", submitted_at: 1, file_count: 1, snapshot_digest: "aaaaaaaaaaaa9999" },
        files: [{ path: "file", change: "modified", viewed: false }],
        comments: [],
        current_snapshot_digest: "bbbbbbbbbbbb1111",
        attention: [{ code: "stale_tree", level: "caution", title: "Working tree changed", detail: "Files changed after capture.", advisory: true }],
        evidence: [{ id: 1, digest: "aaaaaaaaaaaa9999", provider: "cargo", check: "unit-tests", result: "pass", started_at: 1, finished_at: 2, provenance: "agent_reported", run_id: "r1", verified: false, stale: false }],
      });
    }
    return Promise.resolve({});
  });

  await c.loadReview(1, false);
  const beforeClose = JSON.stringify(c.nodes.get("review-pane"));
  assert.ok(beforeClose.includes("Close review"));
  assert.ok(beforeClose.includes("aaaaaaaaaaaa"));
  assert.ok(beforeClose.includes("bbbbbbbbbbbb"));
  assert.ok(beforeClose.includes("Attention (advisory)"));
  assert.ok(beforeClose.includes("Working tree changed"));
  assert.ok(beforeClose.includes("Checks (1)"));
  assert.ok(beforeClose.includes("unit-tests"));
  assert.ok(beforeClose.includes("Unverified"));

  await c.closeReview();
  assert.ok(calls.some(([cmd, args]) => cmd === "close_review" && args.id === 1));
  const afterClose = JSON.stringify(c.nodes.get("review-pane"));
  assert.equal(afterClose.includes("Close review"), false);
});
