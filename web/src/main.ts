import { camelize, isCommentableDiffRow, parsePatch, toSideBySide, type DiffRow } from "./transform.js";

type Status = "needs_review" | "changes_requested" | "approved" | "closed";
type Side = "new" | "old";
type Verdict = "approved" | "changes_requested";
type DiffMode = "unified" | "side-by-side";
interface ReviewSummary { id: number; title: string; repoRoot: string; status: Status; rounds: number; files: number; }
interface RoundInfo { id: number; number: number; summary?: string; base: string; head?: string; branch?: string; verdict?: Verdict; submittedAt: number; fileCount: number; }
interface Review { id: number; title: string; request?: string; lookFor: string[]; repoRoot: string; status: Status; rounds: RoundInfo[]; }
interface RoundFile { path: string; previousPath?: string; change: string; patch?: string; notice?: string; before?: string; after?: string; viewed: boolean; }
interface Comment { id: number; path?: string; line?: number; side?: Side; body: string; createdAt: number; }
interface Round { info: RoundInfo; files: RoundFile[]; comments: Comment[]; }
interface InterdiffFile { path: string; kind: string; patch?: string; backToBase: boolean; }
interface Interdiff { earlier: number; baseMoved: boolean; files: InterdiffFile[]; }
interface SetupPlan { repoRoot: string; steps: Array<{ path: string; action: string; detail: string; before?: string; after?: string }>; agent: string; command: string; allowClaude: boolean; database?: string; }

declare global { interface Window { __TAURI__?: { core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> } } } }
const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => { const api = window.__TAURI__?.core; if (!api) throw new Error("Review Desk is not running inside Tauri."); return camelize(await api.invoke<unknown>(command, args)) as T; };
const byId = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const text = (value: string): Text => document.createTextNode(value);
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string): HTMLElementTagNameMap[K] => { const node = document.createElement(tag); if (className) node.className = className; return node; };
const withText = <K extends keyof HTMLElementTagNameMap>(tag: K, className: string, value: string): HTMLElementTagNameMap[K] => { const node = el(tag, className); node.append(text(value)); return node; };
const clear = (node: HTMLElement): void => node.replaceChildren();
const statusLabel = (status: Status): string => ({ needs_review: "Needs review", changes_requested: "Waiting on agent", approved: "Approved", closed: "Closed" }[status]);
const savedMode = localStorage.getItem("review-desk-diff-mode");
const state: { reviews: ReviewSummary[]; review?: Review; round?: Round; interdiff?: Interdiff; earlierComments: Comment[]; selectedId?: number; selectedRound?: number; selectedFile?: string; onlySince: boolean; diffMode: DiffMode; loading: boolean; draft: { body: string; path?: string; line?: number; side?: Side }; page: "desk" | "welcome" | "setup" | "tutorial"; setupPlan?: SetupPlan; setupAgent: string } = { reviews: [], earlierComments: [], onlySince: false, diffMode: savedMode === "side-by-side" ? "side-by-side" : "unified", loading: false, draft: { body: "" }, page: "desk", setupAgent: "codex" };

let readGeneration = 0;
let writing = false;

/**
 * WebView2 can deliver a pointer activation without synthesizing the legacy
 * click event when a scrollable button is rebuilt during interaction. Handle
 * pointerup explicitly, while retaining click for keyboard activation.
 */
function activate(node: HTMLElement, action: () => void): void {
  let pointerAt = -Infinity;
  node.addEventListener("pointerup", event => {
    if (typeof PointerEvent !== "undefined" && event instanceof PointerEvent && event.button !== 0) return;
    pointerAt = performance.now();
    action();
  });
  node.addEventListener("click", () => {
    if (performance.now() - pointerAt < 500) return;
    action();
  });
}
function protectDraft(): boolean {
  saveDraft();
  if (writing || state.draft.body.length > 0) {
    showError("Add or clear your comment before leaving its context.");
    return true;
  }
  return false;
}
function targetComment(path?: string, line?: number, side?: Side): void {
  if (!canComment()) return;
  if (protectDraft()) return;
  state.draft = { body: "", path, line, side };
  renderDetails(); renderDiff();
  byId<HTMLTextAreaElement>("comment-body")?.focus();
}
function canComment(): boolean {
  const review = state.review;
  const round = state.round;
  return !!review && !!round && review.status !== "closed" && !round.info.verdict && review.rounds.at(-1)?.number === round.info.number;
}
function canDecide(): boolean { return canComment() && state.review?.status === "needs_review"; }

function showError(error: unknown): void { const node = byId<HTMLDivElement>("error"); node.textContent = error instanceof Error ? error.message : String(error); node.hidden = false; }
function clearError(): void { byId<HTMLDivElement>("error").hidden = true; }
function renderWelcome(): void {
  const root = byId<HTMLElement>("review-pane"); clear(root); byId<HTMLElement>("diff-pane").replaceChildren(withText("div", "empty", "Start with a sample review or connect a project"));
  const card = el("div", "welcome-card"); card.append(withText("div", "eyebrow", "Welcome to Review Desk"), withText("h1", "", "Your first review, step by step."), withText("p", "muted", "Read an agent's changes, leave feedback, and review its next attempt."));
  const actions = el("div", "welcome-actions"); const tutorial = withText("button", "primary-button", "Try a sample review"); tutorial.onclick = () => { void startTutorial(); }; const setup = withText("button", "secondary-button", "Set up my project"); setup.onclick = () => { state.page = "setup"; renderSetup(); }; actions.append(tutorial, setup); card.append(actions, withText("p", "muted", "The tutorial runs locally. No agent or account needed.")); root.append(card);
}
async function startTutorial(): Promise<void> { try { const result = await invoke<{ id: number }>("tutorial_start"); state.page = "tutorial"; await loadReview(result.id, false); } catch (error) { showError(error); } }
function renderSetup(): void { const root = byId<HTMLElement>("review-pane"); clear(root); const card = el("div", "welcome-card"); card.append(withText("div", "eyebrow", "Project setup"), withText("h1", "", "Connect your coding agent."), withText("p", "muted", "Preview the instruction files Review Desk would add to a project.")); const path = document.createElement("input"); path.className = "setup-path"; path.placeholder = "Absolute project path"; path.setAttribute("aria-label", "Project path"); const agent = document.createElement("select"); for (const value of ["codex", "claude", "both"]) { const option = withText("option", "", value === "codex" ? "Codex" : value === "claude" ? "Claude Code" : "Both"); option.value = value; option.selected = value === state.setupAgent; agent.append(option); } agent.onchange = () => { state.setupAgent = agent.value; }; const preview = withText("button", "primary-button", "Preview setup changes"); preview.onclick = async () => { if (!path.value.trim()) return; try { state.setupPlan = await invoke<SetupPlan>("setup_preview", { path: path.value.trim(), agent: state.setupAgent, command: "review-desk" }); renderSetup(); } catch (error) { showError(error); } }; card.append(withText("label", "muted", "Project folder"), path, agent, preview); if (state.setupPlan) { card.append(withText("h2", "", "Changes")); for (const step of state.setupPlan.steps) card.append(withText("div", "setup-step", `${step.path}: ${step.detail}`)); const apply = withText("button", "primary-button", "Apply setup changes"); apply.onclick = async () => { try { await invoke("setup_apply", { plan: state.setupPlan }); state.page = "desk"; await refresh(); } catch (error) { showError(error); } }; card.append(apply); } const back = withText("button", "secondary-button", "Back to inbox"); back.onclick = () => { state.page = "desk"; renderDetails(); renderDiff(); }; card.append(back); root.append(card); byId<HTMLElement>("diff-pane").replaceChildren(withText("div", "empty", "Setup preview")); }
function saveDraft(): void { const input = document.querySelector<HTMLTextAreaElement>("#comment-body"); if (input) state.draft.body = input.value; }
function targetLabel(): string { const target = state.draft; return target.path ? `${target.path}${target.line ? `:${target.line} (${target.side === "old" ? "base" : "current"})` : ""}` : "general review comment"; }

// Keep the Windows diff readable without depending on a native syntax engine.
// This deliberately uses a conservative lexer: unknown text remains plain and
// every token is inserted as a text node, so highlighting can never interpret
// source code as HTML.
function appendHighlightedCode(parent: HTMLElement, value: string, path: string): void {
  const code = el("code", "");
  const ext = path.toLowerCase().split(".").at(-1) ?? "";
  const keywords = /^(if|else|for|while|return|const|let|var|function|class|struct|enum|fn|pub|impl|use|import|from|async|await|throw|try|catch|switch|case|break|continue|new|true|false|null|nil|None|Some|match|def|in|as|export|extends)$/;
  const token = /(\/\/.*|#.*|\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_$][\w$]*\b)/g;
  let end = 0;
  for (const match of value.matchAll(token)) {
    const index = match.index ?? 0;
    if (index > end) code.append(text(value.slice(end, index)));
    const item = match[0];
    const span = el("span", "syntax-plain");
    span.append(text(item));
    if (/^(\/\/|#|\/\*)/.test(item)) span.className = "syntax-comment";
    else if (/^["'`]/.test(item)) span.className = "syntax-string";
    else if (/^\d/.test(item)) span.className = "syntax-number";
    else if (keywords.test(item) && (ext || item)) span.className = "syntax-keyword";
    code.append(span);
    end = index + item.length;
  }
  if (end < value.length) code.append(text(value.slice(end)));
  parent.append(code);
}

async function refresh(): Promise<void> {
  if (state.loading || writing) return; saveDraft(); state.loading = true; clearError();
  try { const reviews = await invoke<ReviewSummary[]>("list_reviews", { all: true }); state.reviews = reviews; if (state.selectedId && !reviews.some(review => review.id === state.selectedId)) { if (protectDraft()) return; state.selectedId = undefined; state.review = undefined; state.round = undefined; state.interdiff = undefined; state.selectedRound = undefined; state.draft = { body: "" }; renderDiff(); } renderList(); if (state.page === "setup") renderSetup(); else if (state.selectedId) await loadReview(state.selectedId, true); else if (!reviews.length) renderWelcome(); else renderDetails(); }
  catch (error) { showError(error); } finally { state.loading = false; }
}
async function loadReview(id: number, keepPosition: boolean): Promise<void> {
  if (id !== state.selectedId && protectDraft()) return;
  const generation = ++readGeneration;
  try {
    const review = await invoke<Review>("load_review", { id });
    if (generation !== readGeneration) return;
    const previous = id === state.selectedId ? state.selectedRound : undefined;
    const number = keepPosition && previous && review.rounds.some(round => round.number === previous) ? previous : review.rounds.at(-1)?.number;
    if (number) await loadRound(id, number, keepPosition, review);
  } catch (error) { if (generation === readGeneration) showError(error); }
}
async function loadRound(id: number, number: number, keepPosition: boolean, review?: Review): Promise<void> {
  const changesContext = () => id !== state.selectedId || number !== state.selectedRound;
  if (changesContext() && protectDraft()) { renderDetails(); return; }
  const generation = ++readGeneration;
  try {
    const [freshReview, round, interdiff, earlier] = await Promise.all([
      review ?? invoke<Review>("load_review", { id }),
      invoke<Round>("load_round", { id, number }),
      number > 1 ? invoke<Interdiff>("load_interdiff", { id, number }) : undefined,
      number > 1 ? invoke<Round>("load_round", { id, number: number - 1 }) : undefined,
    ]);
    if (generation !== readGeneration) return;
    // Text may have been entered while these reads were in flight.
    if (changesContext() && protectDraft()) { renderDetails(); return; }
    if (changesContext()) state.draft = { body: "" };
    state.review = freshReview; state.selectedId = id;
    state.round = round; state.selectedRound = number;
    state.interdiff = interdiff; state.earlierComments = earlier?.comments ?? [];
    if (!interdiff) state.onlySince = false;
    const paths = visibleFiles().map(file => file.path);
    if (!keepPosition || !state.selectedFile || !paths.includes(state.selectedFile)) state.selectedFile = paths[0];
    renderList(); renderDetails(); renderDiff();
  } catch (error) { if (generation === readGeneration) showError(error); }
}
function visibleFiles(): Array<RoundFile | InterdiffFile> { return state.onlySince && state.interdiff ? state.interdiff.files : state.round?.files ?? []; }
function activeFile(): RoundFile | undefined { return state.round?.files.find(file => file.path === state.selectedFile); }

function renderList(): void { const root = byId<HTMLDivElement>("review-list"); clear(root); const groups: Status[] = ["needs_review", "changes_requested", "approved", "closed"]; for (const status of groups) { const reviews = state.reviews.filter(review => review.status === status); if (!reviews.length) continue; root.append(withText("div", "group-title", `${statusLabel(status)} · ${reviews.length}`)); for (const review of reviews) { const button = withText("button", `review-button${review.id === state.selectedId ? " selected" : ""}`, ""); button.type = "button"; button.replaceChildren(withText("div", "review-title", review.title), withText("div", "review-meta", `${review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot} · ${review.rounds} round${review.rounds === 1 ? "" : "s"}`)); activate(button, () => { void loadReview(review.id, false); }); root.append(button); } } if (!root.childElementCount) root.append(withText("div", "empty", "No reviews yet")); byId<HTMLSpanElement>("subtitle").textContent = `${state.reviews.filter(review => review.status === "needs_review").length} waiting for you`; }

function renderDetails(): void {
  const focused = document.activeElement instanceof HTMLTextAreaElement && document.activeElement.id === "comment-body" ? document.activeElement : undefined;
  const selection = focused ? [focused.selectionStart, focused.selectionEnd] : undefined;
  const root = byId<HTMLElement>("review-pane"); clear(root); const review = state.review; const round = state.round; if (!review || !round) { root.append(withText("div", "empty", state.loading ? "Loading…" : "Select a review")); return; }
  const header = el("header", "review-header"); header.append(withText("h1", "", review.title), withText("span", `pill ${review.status}`, statusLabel(review.status)), withText("p", "muted", `${review.repoRoot} · ${round.info.branch ?? "detached HEAD"} · round ${round.info.number}`)); if (review.rounds.at(-1)?.number !== round.info.number) header.append(withText("div", "notice", `A newer round is available (round ${review.rounds.at(-1)?.number}). Select it when ready.`)); root.append(header);
  if (review.request) root.append(withText("div", "request", review.request)); if (review.lookFor.length) root.append(withText("div", "look-for", review.lookFor.map(item => `• ${item}`).join("\n"))); if (round.info.summary) root.append(withText("div", "summary", round.info.summary));
  const controls = el("div", "round-controls"); controls.append(text("Round")); const select = document.createElement("select"); select.setAttribute("aria-label", "Active review round"); for (const info of review.rounds) { const option = withText("option", "", String(info.number)); option.value = String(info.number); option.selected = info.number === round.info.number; select.append(option); } select.onchange = () => { void loadRound(review.id, Number(select.value), false); }; controls.append(select);
  const refreshButton = withText("button", "secondary-button", "Refresh round"); refreshButton.type = "button"; refreshButton.onclick = () => { void loadRound(review.id, round.info.number, true); }; controls.append(refreshButton); if (state.interdiff) { const label = el("label"); const checkbox = document.createElement("input"); checkbox.type = "checkbox"; checkbox.checked = state.onlySince; checkbox.onchange = () => { if (protectDraft()) { checkbox.checked = state.onlySince; return; } state.onlySince = checkbox.checked; const paths = visibleFiles().map(file => file.path); if (!paths.includes(state.selectedFile ?? "")) state.selectedFile = paths[0]; renderDetails(); renderDiff(); }; label.append(checkbox, text(` Changes since round ${state.interdiff.earlier}`)); controls.append(label); } root.append(controls);
  const actions = el("div", "review-actions"); const approve = withText("button", "approve-button", "Approve"); approve.type = "button"; approve.disabled = !canDecide(); approve.onclick = () => { void submitVerdict("approved"); }; const request = withText("button", "request-button", "Request changes"); request.type = "button"; request.disabled = !canDecide() || round.comments.length === 0; request.onclick = () => { void submitVerdict("changes_requested"); }; actions.append(approve, request); root.append(actions);
  const files = el("div", "file-list"); for (const source of visibleFiles()) { const file = { ...source, viewed: round.files.find(item => item.path === source.path)?.viewed ?? false, change: "kind" in source ? source.kind : source.change }; const button = withText("button", `file-button${file.path === state.selectedFile ? " selected" : ""}`, ""); button.type = "button"; button.setAttribute("aria-label", `${file.viewed ? "Viewed" : "Unviewed"} ${file.path}`); activate(button, () => { if (protectDraft()) return; state.selectedFile = file.path; state.draft = { body: "", path: file.path }; renderDetails(); renderDiff(); }); button.append(withText("span", `view-dot${file.viewed ? " viewed" : ""}`, file.viewed ? "✓" : "•"), withText("span", "file-name", file.path), withText("span", "file-stat", file.change)); files.append(button); } root.append(files); for (const comment of round.comments.filter(item => !item.line)) appendComment(root, comment, true); renderCommentForm(root);
  if (selection) { const input = byId<HTMLTextAreaElement>("comment-body"); input.focus(); input.setSelectionRange(selection[0], selection[1]); }
}
function renderCommentForm(root: HTMLElement): void { const form = el("form", "comment-form"); form.append(withText("label", "muted", `Comment on ${targetLabel()}`)); const input = document.createElement("textarea"); input.id = "comment-body"; input.disabled = writing; input.rows = 4; input.placeholder = "Leave a comment…"; input.value = state.draft.body; input.setAttribute("aria-label", "Comment text"); input.oninput = () => { state.draft.body = input.value; }; form.append(input); const submit = withText("button", "primary-button", "Add comment"); submit.type = "submit"; const general = withText("button", "secondary-button", "General comment"); general.type = "button"; general.onclick = () => { targetComment(); }; const clearButton = withText("button", "secondary-button", "Clear"); clearButton.type = "button"; clearButton.onclick = () => { if (writing) return; state.draft = { body: "" }; renderDetails(); renderDiff(); }; form.append(submit, general, clearButton); form.onsubmit = event => { event.preventDefault(); void submitComment(); }; root.append(form); }
async function submitComment(): Promise<void> {
  const review = state.review; const round = state.round; const body = state.draft.body.trim();
  if (writing || !review || !round || !body || !canComment()) return;
  writing = true; ++readGeneration; renderDetails();
  try {
    await invoke("add_comment", { id: review.id, round: round.info.number, path: state.draft.path, line: state.draft.line, side: state.draft.side, body });
    state.draft = { body: "" }; renderDetails();
    await loadRound(review.id, round.info.number, true);
  } catch (error) { showError(error); }
  finally { writing = false; renderDetails(); }
}
async function submitVerdict(verdict: Verdict): Promise<void> {
  const review = state.review; const round = state.round;
  if (!review || !round || !canDecide() || (verdict === "changes_requested" && round.comments.length === 0) || protectDraft()) return;
  writing = true; ++readGeneration; renderDetails();
  try {
    await invoke("set_verdict", { id: review.id, round: round.info.number, verdict });
    await loadReview(review.id, true);
  } catch (error) { showError(error); }
  finally { writing = false; renderDetails(); }
}
async function deleteComment(comment: Comment): Promise<void> { const review = state.review; const round = state.round; if (!review || !round) return; try { await invoke("delete_comment", { id: review.id, round: round.info.number, comment: comment.id }); await loadRound(review.id, round.info.number, true); } catch (error) { showError(error); } }
async function toggleViewed(file: RoundFile): Promise<void> { const review = state.review; const round = state.round; if (!review || !round) return; try { await invoke("set_viewed", { id: review.id, round: round.info.number, path: file.path, viewed: !file.viewed }); await loadRound(review.id, round.info.number, true); } catch (error) { showError(error); } }

function renderDiff(): void { const root = byId<HTMLElement>("diff-pane"); clear(root); const round = state.round; const path = state.selectedFile; if (!round || !path) { root.append(withText("div", "empty", "Select a file")); return; } const source = state.onlySince ? state.interdiff?.files.find(file => file.path === path) : round.files.find(file => file.path === path); if (!source) return; const header = el("header", "diff-header"); header.append(withText("h2", "", path)); const modes = el("div", "diff-modes"); for (const mode of ["unified", "side-by-side"] as const) { const button = withText("button", `secondary-button${state.diffMode === mode ? " selected" : ""}`, mode === "unified" ? "Unified" : "Side by side"); button.type = "button"; button.setAttribute("aria-pressed", String(state.diffMode === mode)); button.onclick = () => { state.diffMode = mode; localStorage.setItem("review-desk-diff-mode", mode); renderDiff(); }; modes.append(button); } header.append(modes); const copy = withText("button", "secondary-button", "Copy path"); copy.type = "button"; copy.onclick = () => { void navigator.clipboard?.writeText(path); }; header.append(copy); const file = activeFile(); if (file) { const viewed = withText("button", "secondary-button", file.viewed ? "Mark unviewed" : "Mark viewed"); viewed.type = "button"; viewed.onclick = () => { void toggleViewed(file); }; header.append(viewed); } root.append(header); if ("notice" in source && source.notice) { root.append(withText("div", "notice", source.notice)); } if ("kind" in source && source.kind === "unreadable") { root.append(withText("div", "notice", "Content unavailable; changes cannot be ruled out.")); return; } if (source.patch) { const comments = round.comments.filter(comment => comment.path === path); if (state.diffMode === "side-by-side") renderSideBySide(root, source.patch, comments); else renderPatch(root, source.patch, comments); } else root.append(withText("div", "empty", "No textual changes. File metadata or path may have changed.")); }
function renderPatch(root: HTMLElement, patch: string, comments: Comment[]): void { const container = el("div", "patch"); if (state.onlySince) for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path)) appendComment(container, comment, false); for (const row of parsePatch(patch)) { if (row.kind === "hunk") { container.append(withText("div", "diff-row hunk", row.text)); continue; } const node = withText("button", `diff-row ${row.kind}`, ""); node.type = "button"; node.title = `${row.kind === "removed" ? "Base" : "Current"} line ${row.oldLine ?? row.newLine}`; node.append(withText("span", "line", row.oldLine ? String(row.oldLine) : ""), withText("span", "line", row.newLine ? String(row.newLine) : ""), text(row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " ")); appendHighlightedCode(node, row.text, state.selectedFile ?? ""); activate(node, () => { if (state.onlySince && row.kind === "removed") { showError("Comments on earlier-round lines must be added in the full diff."); return; } targetComment(state.selectedFile, row.kind === "removed" ? row.oldLine : row.newLine, row.kind === "removed" ? "old" : "new"); }); container.append(node); for (const comment of comments.filter(item => item.line === (row.kind === "removed" ? row.oldLine : row.newLine) && (item.side !== "old" || row.kind === "removed"))) appendComment(container, comment, true); } root.append(container); }
function commentable(row?: DiffRow): boolean { return isCommentableDiffRow(row); }
function renderSideBySide(root: HTMLElement, patch: string, comments: Comment[]): void { const container = el("div", "side-by-side"); const labels = el("div", "side-labels"); labels.append(withText("span", "side-label", state.onlySince ? `Round ${state.interdiff?.earlier ?? 1}` : "Before"), withText("span", "side-label", state.onlySince ? `Round ${state.selectedRound ?? 1}` : "After")); container.append(labels); if (state.onlySince) for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path)) appendComment(container, comment, false); for (const row of toSideBySide(parsePatch(patch))) { if (row.kind === "hunk") { container.append(withText("div", "side-hunk", row.left?.text ?? "")); continue; } const pair = el("div", "side-pair"); pair.append(renderSideCell(row.left, comments), renderSideCell(row.right, comments)); container.append(pair); } root.append(container); }
function renderSideCell(row: DiffRow | undefined, comments: Comment[]): HTMLElement { const cell = el("div", `side-cell${row ? ` ${row.kind}` : " placeholder"}`); if (!row || !commentable(row)) return cell; const button = withText("button", "side-line", ""); button.type = "button"; button.title = `${row.kind === "removed" ? "Base" : "Current"} line ${row.oldLine ?? row.newLine}`; button.append(withText("span", "line", row.oldLine ? String(row.oldLine) : ""), withText("span", "line", row.newLine ? String(row.newLine) : ""), text(row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " ")); appendHighlightedCode(button, row.text, state.selectedFile ?? ""); activate(button, () => { if (state.onlySince && row.kind === "removed") { showError("Comments on earlier-round lines must be added in the full diff."); return; } targetComment(state.selectedFile, row.kind === "removed" ? row.oldLine : row.newLine, row.kind === "removed" ? "old" : "new"); }); cell.append(button); for (const comment of comments.filter(item => item.line === (row.kind === "removed" ? row.oldLine : row.newLine) && item.side === (row.kind === "removed" ? "old" : "new"))) appendComment(cell, comment, true); return cell; }
function appendComment(root: HTMLElement, comment: Comment, allowDelete: boolean): void { const card = el("article", "comment"); const label = el("div", "comment-label"); label.append(text(`${comment.path ?? "General"}${comment.line ? `:${comment.line} (${comment.side === "old" ? "base" : "current"})` : ""}`)); if (allowDelete && !state.round?.info.verdict) { const remove = withText("button", "comment-delete", "Delete"); remove.type = "button"; remove.onclick = () => { void deleteComment(comment); }; label.append(remove); } card.append(label, text(comment.body)); root.append(card); }

byId<HTMLButtonElement>("refresh").onclick = () => { void refresh(); };
document.addEventListener("keydown", event => { if (event.target instanceof HTMLTextAreaElement) { if (event.key === "Escape" && !writing) { state.draft = { body: "" }; renderDetails(); renderDiff(); } if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) { event.preventDefault(); void submitComment(); } return; } if (event.target instanceof HTMLInputElement) return; if (event.key === "r") { event.preventDefault(); void refresh(); } if (event.key === "ArrowDown" || event.key === "ArrowUp") { const files = visibleFiles(); const index = files.findIndex(file => file.path === state.selectedFile); const next = event.key === "ArrowDown" ? index + 1 : index - 1; if (files[next]) { if (protectDraft()) return; state.selectedFile = files[next].path; renderDetails(); renderDiff(); } } });
void refresh(); setInterval(() => { void refresh(); }, 2000);
