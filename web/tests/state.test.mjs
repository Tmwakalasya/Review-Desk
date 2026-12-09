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
    children = []; value = ""; textContent = ""; listeners = {};
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    addEventListener(type, listener) { (this.listeners[type] ??= []).push(listener); }
    dispatch(type, event = {}) { for (const listener of this.listeners[type] ?? []) listener(event); }
    setAttribute() {}
    focus() {}
    setSelectionRange() {}
    get childElementCount() { return this.children.length; }
  }
  const document = {
    getElementById(id) { if (!nodes.has(id)) nodes.set(id, new Element()); return nodes.get(id); },
    querySelector() { return null; },
    createElement() { return new Element(); }, createTextNode(value) { return String(value); },
    addEventListener() {}, activeElement: undefined,
  };
  const context = vm.createContext({ ...transforms, document, HTMLTextAreaElement: Element, HTMLInputElement: Element,
    window: { __TAURI__: { core: { invoke: bridge } } }, localStorage: { getItem() { return null; }, setItem() {} },
    navigator: {}, performance: { now: () => Date.now() }, setInterval() {}, console });
  const source = fs.readFileSync(new URL("../dist/main.js", import.meta.url), "utf8")
    .replace(/^import .*;\n/, "").replace(/^void refresh\(\);$/m, "");
  vm.runInContext(source + "\nglobalThis.api = {state, loadReview, loadRound, refresh, targetComment, submitComment, submitVerdict, renderDetails, visibleFiles, activate};", context);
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
