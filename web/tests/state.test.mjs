import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import vm from "node:vm";
import * as transforms from "../dist/transform.js";

// Exercise the shipped controller with a tiny DOM and a controllable bridge.
// No production test hooks or browser dependencies are needed.
function controller(bridge, options = {}) {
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
  const documentListeners = {};
  const document = {
    getElementById(id) { if (!nodes.has(id)) nodes.set(id, new Element(id)); return nodes.get(id); },
    querySelector() { return null; },
    createElement(tag) { return new Element(tag); }, createTextNode(value) { return String(value); },
    addEventListener(type, listener) { documentListeners[type] = listener; }, activeElement: undefined,
  };
  const confirm = options.confirm ?? (() => true);
  const storage = new Map();
  const localStorage = {
    getItem(k) { return storage.has(k) ? storage.get(k) : null; },
    setItem(k, v) { storage.set(k, String(v)); },
    removeItem(k) { storage.delete(k); },
  };
  let copiedText = "";
  const navigator = {
    clipboard: {
      writeText(v) { copiedText = String(v); return Promise.resolve(); },
    },
  };
  const windowObj = options.browserMode
    ? { confirm, location: options.location }
    : { __TAURI__: { core: { invoke: bridge } }, confirm, location: options.location };
  const context = vm.createContext({
    ...transforms,
    document: { ...document, documentElement: new Element("html") },
    HTMLTextAreaElement: Element,
    HTMLInputElement: Element,
    window: windowObj,
    fetch: options.fetch,
    localStorage,
    navigator,
    performance: { now: () => Date.now() },
    setInterval() {},
    setTimeout() { return 1; },
    clearTimeout() {},
    console,
  });
  const source = fs.readFileSync(new URL("../dist/main.js", import.meta.url), "utf8")
    .replace(/^import .*;\n/, "")
    .replace(/^void bootstrap\(\);$/m, "");
  vm.runInContext(
    source +
      "\nglobalThis.api = {state, expandedGeneratedFiles, bootstrap, loadReview, loadRound, refresh, targetComment, submitComment, submitVerdict, closeReview, deleteReview, deleteComment, toggleViewed, renderList, renderDetails, renderDiff, renderSetup, previewSetup, applySetup, startTutorial, advanceTutorial, exitTutorial, visibleFiles, activate, toggleTheme, copyFeedbackPrompt, insertSuggestionIntoDraft, captureLocalFolder, openPalette, invoke, setBrowserToken};",
    context,
  );
  return { ...context.api, nodes, Element, documentListeners, storage, getCopied: () => copiedText };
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

test("poll refresh skips full reads when the store revision is unchanged", async () => {
  let revision = "rev-1";
  let revisionFails = false;
  let listCalls = 0;
  let detailCalls = 0;
  const c = controller((command) => {
    if (command === "revision") {
      return revisionFails ? Promise.reject(new Error("unsupported")) : Promise.resolve({ revision });
    }
    if (command === "list_reviews") {
      listCalls += 1;
      return Promise.resolve([
        { id: 1, title: "Review", repo_root: "/repo", status: "needs_review", rounds: 1, files: 1 },
      ]);
    }
    if (command === "load_review") {
      detailCalls += 1;
      return Promise.resolve(fixture(1).review);
    }
    if (command === "load_round") {
      detailCalls += 1;
      return Promise.resolve(fixture(1).round);
    }
    return Promise.resolve({});
  });
  install(c);

  // A normal refresh records the current revision so the next idle poll can skip.
  await c.refresh();
  assert.equal(listCalls, 1);
  assert.equal(detailCalls, 2);
  await c.refresh(true);
  assert.equal(listCalls, 1);
  assert.equal(detailCalls, 2);

  // The first poll loads both the inbox and the selected review detail.
  revision = "rev-1b";
  await c.refresh(true);
  assert.equal(listCalls, 2);
  assert.equal(detailCalls, 4);

  // An idle poll with the same revision performs only the cheap revision check.
  await c.refresh(true);
  assert.equal(listCalls, 2);
  assert.equal(detailCalls, 4);

  // A changed revision triggers one full refresh.
  revision = "rev-2";
  await c.refresh(true);
  assert.equal(listCalls, 3);
  assert.equal(detailCalls, 6);
  await c.refresh(true);
  assert.equal(listCalls, 3);

  // A failing revision probe falls back to normal polling instead of stalling.
  revisionFails = true;
  await c.refresh(true);
  assert.equal(listCalls, 4);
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

test("renderList displays compact diffstats and viewed counts only when non-zero", () => {
  const c = controller(() => {});
  c.state.reviews = [
    { id: 1, title: "Full stats", repoRoot: "/repo/alpha", status: "needs_review", rounds: 2, files: 5, viewedFiles: 2, addedLines: 42, removedLines: 7 },
    { id: 2, title: "Lines only", repoRoot: "/repo/beta", status: "needs_review", rounds: 1, files: 3, viewedFiles: 0, addedLines: 10, removedLines: 0 },
    { id: 3, title: "Empty stats", repoRoot: "/repo/gamma", status: "approved", rounds: 1, files: 2, viewedFiles: 0, addedLines: 0, removedLines: 0 },
    { id: 4, title: "Viewed only", repoRoot: "/repo/delta", status: "approved", rounds: 1, files: 2, viewedFiles: 1, addedLines: 0, removedLines: 0 },
  ];
  c.renderList();
  const buttons = findAll(c.nodes.get("review-list"), n => n.className.startsWith("review-button"));
  assert.equal(buttons.length, 4);

  const textOf = node => (typeof node === "string" ? node : (node.children ?? []).map(textOf).join(""));
  assert.ok(textOf(buttons[0]).includes("+42 −7 · 2/5 viewed"));
  assert.ok(textOf(buttons[1]).includes("+10 −0"));
  assert.equal(textOf(buttons[1]).includes("viewed"), false);
  assert.equal(findAll(buttons[2], n => n.className.includes("review-stats")).length, 0);
  assert.ok(textOf(buttons[3]).includes("1/2 viewed"));
  assert.equal(textOf(buttons[3]).includes("+0"), false);
});

test("Shift-click extends range comments without losing draft body, highlights range rows, and sends end_line", async () => {
  const calls = [];
  const patch = "@@ -10,4 +20,4 @@\n ctx1\n-old1\n-old2\n+new1\n+new2\n ctx2\n";
  const c = controller((command, args) => {
    calls.push([command, args]);
    if (command === "load_review") return Promise.resolve(fixture().review);
    if (command === "load_round") {
      return Promise.resolve({
        info: { id: 1, number: 1 },
        files: [{ path: "file", change: "modified", patch, viewed: false }],
        comments: [{ id: 99, path: "file", line: 20, end_line: 22, side: "new", body: "Check range", created_at: 1 }],
      });
    }
    return Promise.resolve({ id: 99 });
  });
  const data = fixture();
  data.round.files[0].patch = patch;
  install(c, data);
  c.state.diffMode = "unified";
  c.renderDiff();

  const unifiedRows = () => findAll(c.nodes.get("diff-pane"), n => n.className.startsWith("diff-row ") && n.tag === "button");
  // Rows: [0] ctx1 (new 20), [1] old1 (old 11), [2] old2 (old 12), [3] new1 (new 21), [4] new2 (new 22), [5] ctx2 (new 23)
  unifiedRows()[3].dispatch("pointerup", { button: 0 });
  assert.deepEqual({ ...c.state.draft }, { body: "", path: "file", line: 21, side: "new" });
  c.state.draft.body = "Check range";

  // Shift-click forward to line 23 preserves body and highlights lines 21..=23.
  unifiedRows()[5].dispatch("pointerup", { button: 0, shiftKey: true });
  assert.deepEqual({ ...c.state.draft }, { body: "Check range", path: "file", line: 21, endLine: 23, side: "new" });
  assert.ok(JSON.stringify(c.nodes.get("review-pane")).includes("Comment on file:21-23 (current)"));
  const highlighted = unifiedRows().map(row => row.className.includes("in-range"));
  assert.deepEqual(highlighted, [false, false, false, true, true, true]);
  assert.equal(unifiedRows()[4].style.background, "var(--accent-soft)");

  // Shift-clicking opposite side with draft text is blocked without discarding draft.
  unifiedRows()[1].dispatch("pointerup", { button: 0, shiftKey: true });
  assert.equal(c.state.draft.body, "Check range");
  assert.equal(c.state.draft.line, 21);
  assert.equal(c.state.draft.endLine, 23);

  // Shift-clicking line 21 collapses range back to single line, then upward Shift-click to 20 normalizes 20..21.
  unifiedRows()[3].dispatch("pointerup", { button: 0, shiftKey: true });
  assert.equal(c.state.draft.line, 21);
  assert.equal(c.state.draft.endLine, undefined);
  assert.equal(c.state.draft.body, "Check range");

  unifiedRows()[0].dispatch("pointerup", { button: 0, shiftKey: true });
  assert.deepEqual({ ...c.state.draft }, { body: "Check range", path: "file", line: 20, endLine: 21, side: "new" });

  // Submitting passes end_line and anchors returned range comment at endLine (22) with range label.
  await c.submitComment();
  const addCall = calls.find(([cmd]) => cmd === "add_comment");
  assert.ok(addCall);
  assert.equal(addCall[1].line, 20);
  assert.equal(addCall[1].end_line, 21);
  assert.equal(addCall[1].side, "new");
  assert.equal(addCall[1].body, "Check range");

  const diffSerialized = JSON.stringify(c.nodes.get("diff-pane"));
  assert.equal(diffSerialized.split("Check range").length - 1, 1);
  assert.ok(diffSerialized.includes("file:20-22 (current)"));

  // Side-by-side mode: Shift-click on left column highlights old range only and anchors range comment on right endLine.
  c.state.diffMode = "side-by-side";
  c.renderDiff();
  const sideSerialized = JSON.stringify(c.nodes.get("diff-pane"));
  assert.equal(sideSerialized.split("Check range").length - 1, 1);
  assert.ok(sideSerialized.includes("file:20-22 (current)"));

  const sideButtons = () => findAll(c.nodes.get("diff-pane"), n => n.className.startsWith("side-line"));
  // Pair 0: [0] left ctx1 (old 10), [1] right ctx1 (new 20)
  // Pair 1: [2] left old1 (old 11), [3] right new1 (new 21)
  // Pair 2: [4] left old2 (old 12), [5] right new2 (new 22)
  sideButtons()[0].dispatch("pointerup", { button: 0 });
  c.state.draft.body = "Base range";
  sideButtons()[4].dispatch("pointerup", { button: 0, shiftKey: true });
  assert.deepEqual({ ...c.state.draft }, { body: "Base range", path: "file", line: 10, endLine: 12, side: "old" });
  assert.ok(JSON.stringify(c.nodes.get("review-pane")).includes("Comment on file:10-12 (base)"));
  assert.deepEqual(
    sideButtons().slice(0, 6).map(btn => btn.className.includes("in-range")),
    [true, false, true, false, true, false],
  );
});

test("generated and lockfiles collapse behind a Show diff banner and expand per file", () => {
  const c = controller(() => {});
  const data = fixture();
  data.round.files = [
    { path: "Cargo.lock", change: "modified", patch: "@@ -1,1 +1,1 @@\n-old = 1\n+new = 2\n", viewed: false },
    { path: "dist/app.min.js", change: "modified", patch: "@@ -1,1 +1,1 @@\n-a\n+b\n", viewed: false },
    { path: "src/main.rs", change: "modified", patch: "@@ -1,1 +1,1 @@\n-fn a() {}\n+fn b() {}\n", viewed: false },
  ];
  install(c, data);

  c.state.selectedFile = "Cargo.lock";
  c.renderDiff();
  assert.equal(findAll(c.nodes.get("diff-pane"), n => n.className === "patch").length, 0);
  const showButton = findAll(c.nodes.get("diff-pane"), n => n.tag === "button" && n.children.join("") === "Show diff")[0];
  assert.ok(showButton);

  // Expanding Cargo.lock reveals its diff without expanding other generated files.
  showButton.onclick();
  assert.equal(c.expandedGeneratedFiles.has("Cargo.lock"), true);
  assert.equal(findAll(c.nodes.get("diff-pane"), n => n.className === "patch").length, 1);

  c.state.selectedFile = "dist/app.min.js";
  c.renderDiff();
  assert.equal(findAll(c.nodes.get("diff-pane"), n => n.className === "patch").length, 0);
  assert.equal(findAll(c.nodes.get("diff-pane"), n => n.className.includes("generated-collapsed")).length, 1);

  // Normal source files render expanded immediately.
  c.state.selectedFile = "src/main.rs";
  c.renderDiff();
  assert.equal(findAll(c.nodes.get("diff-pane"), n => n.className === "patch").length, 1);
});

test("deleteReview confirms, guards concurrent writes, excludes tutorial mode, and clears selection", async () => {
  let confirmResult = false;
  let confirmCalls = 0;
  let resolveDelete;
  const calls = [];
  let remaining = [
    { id: 1, title: "Review", repo_root: "/repo", status: "needs_review", rounds: 1, files: 1 },
    { id: 2, title: "Second", repo_root: "/repo", status: "needs_review", rounds: 1, files: 1 },
  ];
  const c = controller(
    (command, args) => {
      calls.push([command, args]);
      if (command === "delete_review") {
        remaining = remaining.filter(r => r.id !== args.id);
        return new Promise(done => { resolveDelete = done; });
      }
      if (command === "list_reviews") return Promise.resolve(remaining);
      return Promise.resolve({});
    },
    { confirm: () => { confirmCalls += 1; return confirmResult; } },
  );
  install(c);
  c.state.reviews = [
    { id: 1, title: "Review", repoRoot: "/repo", status: "needs_review", rounds: 1, files: 1 },
    { id: 2, title: "Second", repoRoot: "/repo", status: "needs_review", rounds: 1, files: 1 },
  ];
  c.expandedGeneratedFiles.add("Cargo.lock");

  // Tutorial mode never renders Delete review or executes deleteReview.
  c.state.page = "tutorial";
  c.renderDetails();
  assert.equal(JSON.stringify(c.nodes.get("review-pane")).includes("Delete review"), false);
  confirmResult = true;
  await c.deleteReview();
  assert.equal(confirmCalls, 0);
  assert.equal(calls.length, 0);

  // Desk mode renders Delete review; cancelling confirm leaves selection untouched.
  c.state.page = "desk";
  c.renderDetails();
  assert.ok(JSON.stringify(c.nodes.get("review-pane")).includes("Delete review"));
  confirmResult = false;
  await c.deleteReview();
  assert.equal(confirmCalls, 1);
  assert.equal(calls.length, 0);
  assert.equal(c.state.selectedId, 1);

  // Confirming invokes delete_review (human-only, no tutorial flag), blocks concurrent writes, and clears selection.
  confirmResult = true;
  const deleting = c.deleteReview();
  await c.deleteReview();
  await c.refresh();
  assert.equal(calls.filter(([cmd]) => cmd === "delete_review").length, 1);
  assert.equal(calls[0][0], "delete_review");
  assert.deepEqual({ ...calls[0][1] }, { id: 1 });

  resolveDelete({ deleted_reviews: 1, remaining_reviews: 0 });
  await deleting;
  assert.equal(c.state.selectedId, undefined);
  assert.equal(c.state.review, undefined);
  assert.equal(c.state.round, undefined);
  assert.equal(c.state.selectedFile, undefined);
  assert.equal(c.expandedGeneratedFiles.size, 0);
  assert.deepEqual(c.state.reviews.map(r => r.id), [2]);
  assert.ok(JSON.stringify(c.nodes.get("review-pane")).includes("Select a review"));
  assert.ok(JSON.stringify(c.nodes.get("diff-pane")).includes("Select a file"));
});

test("deleteReview retains selection when backend rejects and renders welcome when last review is deleted", async () => {
  let rejectDelete = true;
  const c = controller(
    (command) => {
      if (command === "delete_review") {
        return rejectDelete ? Promise.reject(new Error("delete failed")) : Promise.resolve({ deleted_reviews: 1 });
      }
      if (command === "list_reviews") return Promise.resolve([]);
      return Promise.resolve({});
    },
    { confirm: () => true },
  );
  install(c);
  c.state.reviews = [{ id: 1, title: "Only review", repoRoot: "/repo", status: "needs_review", rounds: 1, files: 1 }];

  await c.deleteReview();
  assert.equal(c.state.selectedId, 1);
  assert.equal(c.nodes.get("error").hidden, false);

  rejectDelete = false;
  await c.deleteReview();
  assert.equal(c.state.selectedId, undefined);
  assert.equal(c.state.reviews.length, 0);
  assert.ok(JSON.stringify(c.nodes.get("review-pane")).includes("Welcome to Review Desk"));
});

test("diff search and hunk controls navigate and wrap in both display modes", () => {
  for (const mode of ["unified", "side-by-side"]) {
    const c = controller(() => {}); install(c);
    c.state.diffMode = mode;
    c.state.round.files[0].patch = "@@ -1 +1 @@\n-old\n+new";
    c.renderDiff();
    const root = c.nodes.get("diff-pane");
    const search = findAll(root, n => n.placeholder === "Search diff")[0];
    const rows = ["first needle", "second needle"].map(textContent => ({
      textContent, style: { backgroundColor: "draft" }, focus() { assert.fail("search must retain keyboard focus"); }, scrollIntoView() { this.visits = (this.visits ?? 0) + 1; }
    }));
    root.querySelectorAll = () => rows;
    search.value = "NEEDLE"; search.oninput();
    assert.ok(rows.every(row => row.style.outline));
    search.onkeydown({ key: "Enter", shiftKey: true, preventDefault() {} });
    assert.equal(rows[1].visits, 1);
    search.onkeydown({ key: "Enter", shiftKey: false, preventDefault() {} });
    assert.equal(rows[0].visits, 1);
    const previous = findAll(root, n => n.children?.includes("Previous hunk"))[0];
    previous.onclick(); assert.equal(rows[1].visits, 2);
    search.value = ""; search.oninput();
    assert.ok(rows.every(row => row.style.outline === "" && row.style.backgroundColor === "draft"));
  }
});

test("populated inbox has a neutral prompt and exposes onboarding", async () => {
  const c = controller(() => Promise.resolve([{ id: 1, status: "needs_review", title: "Existing", repoRoot: "/repo", rounds: 1, files: 1 }]));
  await c.refresh();
  assert.equal(findAll(c.nodes.get("review-pane"), n => n.children?.includes("Loading…")).length, 0);
  assert.equal(findAll(c.nodes.get("review-pane"), n => n.children?.includes("Select a review")).length, 1);
  assert.equal(c.state.railTab, "inbox");
  assert.equal(typeof c.nodes.get("try-sample-btn").onclick, "function");
  assert.equal(typeof c.nodes.get("setup-project-btn").onclick, "function");
  assert.equal(typeof c.nodes.get("open-capture-btn").onclick, "function");
});


test("pending inbox refresh cannot replace setup or tutorial", async () => {
  for (const page of ["setup", "tutorial"]) {
    let resolve;
    const c = controller(() => new Promise(done => { resolve = done; }));
    const pending = c.refresh();
    c.state.page = page;
    const before = c.nodes.get("review-pane")?.rebuilds;
    resolve([]);
    await pending;
    assert.equal(c.state.page, page);
    assert.equal(c.nodes.get("review-pane")?.rebuilds, before);
    assert.equal(c.state.loading, false);
  }
});

test("Escape leaves comment text and anchor intact", () => {
  const c = controller(() => {}); install(c);
  c.state.draft = { body: "unsaved feedback", path: "file", line: 3, side: "old" };
  const target = new c.Element("textarea");
  let blurred = false;
  target.blur = () => { blurred = true; };
  c.documentListeners.keydown({ target, key: "Escape", preventDefault() {} });
  assert.equal(blurred, true);
  assert.equal(c.state.draft.body, "unsaved feedback");
  assert.equal(c.state.draft.line, 3);
  assert.equal(c.state.draft.side, "old");
});

test("incremental approval is blocked by both button and handler; full diff enables approval", async () => {
  const calls = [];
  const c = controller((command, args) => {
    calls.push([command, args]);
    return Promise.resolve(command === "load_review" ? fixture().review : fixture().round);
  });
  install(c);
  c.state.onlySince = true;
  c.state.interdiff = { earlier: 1, files: [] };
  c.renderDetails();
  const approval = () => findAll(c.nodes.get("review-pane"), n => n.className === "approve-button")[0];
  assert.equal(approval().disabled, true);
  assert.match(JSON.stringify(c.nodes.get("review-pane")), /Approval applies to the entire round/);
  await c.submitVerdict("approved");
  assert.equal(calls.length, 0);
  const toggle = findAll(c.nodes.get("review-pane"), n => n.type === "checkbox")[0];
  toggle.checked = false;
  toggle.onchange();
  assert.equal(approval().disabled, false);
  await c.submitVerdict("approved");
  assert.equal(calls[0][0], "set_verdict");
  assert.equal(calls[0][1].verdict, "approved");
});

test("incremental comparison still permits requesting changes", async () => {
  const calls = [];
  const c = controller((command, args) => {
    calls.push([command, args]);
    return Promise.resolve(command === "load_review" ? fixture().review : fixture().round);
  });
  install(c);
  c.state.onlySince = true;
  c.state.round.comments = [{ id: 1, body: "Fix this" }];
  c.renderDetails();
  assert.equal(findAll(c.nodes.get("review-pane"), n => n.className === "request-button")[0].disabled, false);
  await c.submitVerdict("changes_requested");
  assert.equal(calls[0][0], "set_verdict");
  assert.equal(calls[0][1].verdict, "changes_requested");
});

test("browser HTTP transport posts to /api/<cmd>, sends token header, camelizes ok, and throws on errors", async () => {
  const requests = [];
  const c = controller(null, {
    browserMode: true,
    fetch: async (url, init) => {
      requests.push({ url, init });
      if (url === "/api/list_reviews") {
        return {
          ok: true,
          status: 200,
          json: async () => ({ ok: [{ id: 7, title: "Local", repo_root: "/repo", status: "needs_review", rounds: 1, files: 2 }] }),
        };
      }
      return {
        ok: false,
        status: 400,
        json: async () => ({ error: "Stale round rejected" }),
      };
    },
  });
  c.setBrowserToken("secret-token");
  const list = await c.invoke("list_reviews", { all: true });
  assert.equal(list.length, 1);
  assert.equal(list[0].repoRoot, "/repo");
  assert.equal(requests[0].url, "/api/list_reviews");
  assert.equal(requests[0].init.method, "POST");
  assert.equal(requests[0].init.credentials, "same-origin");
  assert.equal(requests[0].init.headers["X-Review-Desk-Token"], "secret-token");

  await assert.rejects(() => c.invoke("set_verdict", { id: 7 }), /Stale round rejected/);
});

test("theme toggle, inline suggestion insertion, durable draft storage, and 1-click copy feedback", async () => {
  const c = controller(() => Promise.resolve({}));
  const data = fixture();
  data.round.files[0].patch = "@@ -1,2 +1,2 @@\n-const limit = 10;\n+const limit = 25;\n return limit;\n";
  data.round.files[0].after = "const limit = 25;\nreturn limit;\n";
  data.round.comments = [{ id: 1, path: "file", line: 1, side: "new", body: "Use a named constant.", createdAt: 1 }];
  install(c, data);

  // Theme toggles dark -> light -> dark and persists.
  assert.equal(c.state.theme, "dark");
  c.toggleTheme();
  assert.equal(c.state.theme, "light");
  assert.equal(c.storage.get("review-desk-theme"), "light");
  c.toggleTheme();
  assert.equal(c.state.theme, "dark");

  // Inline suggestion prefills source lines and persists draft to localStorage.
  c.targetComment("file", 1, "new");
  c.insertSuggestionIntoDraft();
  assert.ok(c.state.draft.body.includes("```suggestion\nconst limit = 25;\n```"));
  assert.ok(c.storage.get("review-desk-draft:desk:1:1").includes("const limit = 25;"));

  // Inline composer renders inside diff-pane.
  c.renderDiff();
  assert.ok(JSON.stringify(c.nodes.get("diff-pane")).includes("Comment on file:1 (current)"));

  // Copy feedback prompt copies structured Markdown.
  await c.copyFeedbackPrompt();
  assert.ok(c.getCopied().includes("# Review Feedback · #1 Review"));
  assert.ok(c.getCopied().includes("Use a named constant."));
});

test("command palette and single-key shortcuts navigate files, views, and modals", () => {
  const c = controller(() => Promise.resolve({}));
  const data = fixture();
  data.round.files = [
    { path: "a.ts", change: "modified", patch: "@@ -1 +1 @@\n-a\n+b\n", viewed: false },
    { path: "b.ts", change: "modified", patch: "@@ -1 +1 @@\n-c\n+d\n", viewed: false },
  ];
  install(c, data);
  c.state.selectedFile = "a.ts";

  c.documentListeners.keydown({ key: "j", target: {}, preventDefault() {} });
  assert.equal(c.state.selectedFile, "b.ts");
  c.documentListeners.keydown({ key: "k", target: {}, preventDefault() {} });
  assert.equal(c.state.selectedFile, "a.ts");
  c.documentListeners.keydown({ key: "u", target: {}, preventDefault() {} });
  assert.equal(c.state.diffMode, "side-by-side");
  c.documentListeners.keydown({ key: "[", target: {}, preventDefault() {} });
  assert.equal(c.state.railCollapsed, true);
  c.documentListeners.keydown({ key: "k", metaKey: true, target: {}, preventDefault() {} });
  assert.equal(c.state.modal, "palette");
  c.documentListeners.keydown({ key: "Escape", target: {}, preventDefault() {} });
  assert.equal(c.state.modal, "none");
});

test("bootstrap auto-selects initialReviewId from ui_context and prioritizes URL #review hash", async () => {
  const makeFetch = (initialReviewId) => async (url, init) => {
    const body = JSON.parse(init?.body ?? "{}");
    if (url === "/api/ui_context") {
      return {
        ok: true,
        status: 200,
        json: async () => ({ ok: { mode: "browser", default_repo: "/repo/demo", initial_review_id: initialReviewId } }),
      };
    }
    if (url === "/api/list_reviews") {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: [
            { id: 1, title: "First", repo_root: "/repo/demo", status: "needs_review", rounds: 1, files: 1 },
            { id: 2, title: "Second", repo_root: "/repo/demo", status: "needs_review", rounds: 1, files: 1 },
          ],
        }),
      };
    }
    if (url === "/api/load_review") {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: {
            id: body.id,
            title: body.id === 2 ? "Second" : "First",
            repo_root: "/repo/demo",
            status: "needs_review",
            look_for: [],
            rounds: [{ id: 1, number: 1, base: "abc1234", submitted_at: 1, file_count: 1 }],
          },
        }),
      };
    }
    if (url === "/api/load_round") {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: {
            info: { id: 1, number: 1, base: "abc1234", submitted_at: 1, file_count: 1 },
            files: [{ path: `file-${body.id}.ts`, change: "modified", patch: "@@ -1 +1 @@\n-a\n+b\n", viewed: false }],
            comments: [],
          },
        }),
      };
    }
    return { ok: false, status: 404, json: async () => ({ error: `unexpected ${url}` }) };
  };

  // Auto-select from ui_context.initial_review_id lands directly on review #2's diff.
  const fromCtx = controller(null, { browserMode: true, fetch: makeFetch(2) });
  await fromCtx.bootstrap();
  assert.equal(fromCtx.state.selectedId, 2);
  assert.equal(fromCtx.state.railTab, "files");
  assert.equal(fromCtx.state.selectedFile, "file-2.ts");
  assert.equal(fromCtx.state.review.title, "Second");

  // URL hash #review=1 overrides server initial_review_id=2 cleanly.
  const fromHash = controller(null, {
    browserMode: true,
    fetch: makeFetch(2),
    location: { hash: "#review=1", search: "" },
  });
  await fromHash.bootstrap();
  assert.equal(fromHash.state.selectedId, 1);
  assert.equal(fromHash.state.railTab, "files");
  assert.equal(fromHash.state.selectedFile, "file-1.ts");
  assert.equal(fromHash.state.review.title, "First");
});
