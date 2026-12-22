import { camelize, extendDraftRange, formatCommentRange, isCommentableDiffRow, isGeneratedOrLockfile, matchesSideComment, matchesUnifiedComment, parsePatch, sideCellTarget, sideCellTooltip, toSideBySide, unifiedRowTarget, unifiedRowTooltip, type DiffRow, type DiffSide, type SideColumn } from "./transform.js";

type Status = "needs_review" | "changes_requested" | "approved" | "closed";
type Side = DiffSide;
type Verdict = "approved" | "changes_requested";
type DiffMode = "unified" | "side-by-side";
type AttentionLevel = "info" | "caution" | "high";
interface ReviewSummary { id: number; title: string; repoRoot: string; status: Status; rounds: number; files: number; viewedFiles?: number; addedLines?: number; removedLines?: number; }
interface RoundInfo { id: number; number: number; summary?: string; base: string; head?: string; branch?: string; verdict?: Verdict; verdictAt?: number; submittedAt: number; fileCount: number; snapshotDigest?: string | null; }
interface Review { id: number; title: string; request?: string; lookFor: string[]; repoRoot: string; status: Status; rounds: RoundInfo[]; }
interface RoundFile { path: string; previousPath?: string; change: string; patch?: string; notice?: string; before?: string; after?: string; viewed: boolean; }
interface Comment { id: number; path?: string; line?: number; endLine?: number; side?: Side; body: string; createdAt: number; }
interface Evidence { id: number; digest: string; provider: string; check: string; result: string; startedAt: number; finishedAt: number; provenance: string; runId?: string | null; verified: boolean; stale: boolean; }
interface AttentionSignal { code: string; level: AttentionLevel; title: string; detail: string; advisory: boolean; }
interface Round { info: RoundInfo; files: RoundFile[]; comments: Comment[]; evidence?: Evidence[]; currentSnapshotDigest?: string | null; attention?: AttentionSignal[]; }
interface InterdiffFile { path: string; kind: string; patch?: string; backToBase: boolean; }
interface Interdiff { earlier: number; baseMoved: boolean; files: InterdiffFile[]; }
interface SetupPlan { repoRoot: string; steps: Array<{ path: string; action: string; detail: string; before?: string; after?: string }>; agent: string; command: string; allowClaude: boolean; requireApproval?: boolean; database?: string | null; mcp?: boolean; removeMcp?: boolean; }

declare global { interface Window { __TAURI__?: { core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> } } } }
const invokeRaw = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
  const api = window.__TAURI__?.core;
  if (!api) throw new Error("Review Desk is not running inside Tauri.");
  return api.invoke<T>(command, args);
};
const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => camelize(await invokeRaw<unknown>(command, args)) as T;
const byId = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const text = (value: string): Text => document.createTextNode(value);
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string): HTMLElementTagNameMap[K] => { const node = document.createElement(tag); if (className) node.className = className; return node; };
const withText = <K extends keyof HTMLElementTagNameMap>(tag: K, className: string, value: string): HTMLElementTagNameMap[K] => { const node = el(tag, className); node.append(text(value)); return node; };
const clear = (node: HTMLElement): void => node.replaceChildren();
const statusLabel = (status: Status): string => ({ needs_review: "Needs review", changes_requested: "Waiting on agent", approved: "Approved", closed: "Closed" }[status]);
const savedMode = localStorage.getItem("review-desk-diff-mode");
const state: {
  reviews: ReviewSummary[];
  review?: Review;
  round?: Round;
  interdiff?: Interdiff;
  earlierComments: Comment[];
  selectedId?: number;
  selectedRound?: number;
  selectedFile?: string;
  onlySince: boolean;
  diffMode: DiffMode;
  loading: boolean;
  draft: { body: string; path?: string; line?: number; endLine?: number; side?: Side };
  page: "desk" | "welcome" | "setup" | "tutorial";
  setupPath: string;
  setupPlan?: SetupPlan;
  rawSetupPlan?: Record<string, unknown>;
  setupAgent: string;
} = {
  reviews: [],
  earlierComments: [],
  onlySince: false,
  diffMode: savedMode === "side-by-side" ? "side-by-side" : "unified",
  loading: false,
  draft: { body: "" },
  page: "desk",
  setupPath: "",
  setupAgent: "codex",
};

let readGeneration = 0;
let backgroundReadInFlight = false;
let writing = false;
let lastListFingerprint = "";
let lastRoundFingerprint = "";
let lastRenderedView: "none" | "welcome" | "setup" | "empty-desk" | "detail" = "none";
let lastRenderedDiffKey: string | undefined;
let lastRenderedDetailKey: string | undefined;
const expandedGeneratedFiles = new Set<string>();

function resetRenderCache(): void {
  lastListFingerprint = "";
  lastRoundFingerprint = "";
  lastRenderedView = "none";
  lastRenderedDiffKey = undefined;
  lastRenderedDetailKey = undefined;
}
function reviewArgs(args: Record<string, unknown>): Record<string, unknown> {
  return state.page === "tutorial" ? { ...args, tutorial: true } : args;
}
function roundDataFingerprint(review: Review | undefined, round: Round | undefined, interdiff: Interdiff | undefined, earlierComments: Comment[]): string {
  return JSON.stringify({ review, round, interdiff, earlierComments });
}
function listDataFingerprint(): string {
  return JSON.stringify({ reviews: state.reviews, selectedId: state.selectedId, page: state.page });
}

/**
 * WebView2 can deliver a pointer activation without synthesizing the legacy
 * click event when a scrollable button is rebuilt during interaction. Handle
 * pointerup explicitly, while retaining click for keyboard activation.
 */
function activate(node: HTMLElement, action: (event: MouseEvent) => void): void {
  let pointerAt = -Infinity;
  node.addEventListener("pointerup", event => {
    if (typeof PointerEvent !== "undefined" && event instanceof PointerEvent && event.button !== 0) return;
    pointerAt = performance.now();
    action(event);
  });
  node.addEventListener("click", event => {
    if (performance.now() - pointerAt < 500) return;
    action(event);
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
function targetComment(path?: string, line?: number, side?: Side, extend = false): void {
  if (!canComment()) return;
  saveDraft();
  const sameAnchor = extend
    && path !== undefined
    && line !== undefined
    && state.draft.path === path
    && state.draft.line !== undefined
    && (state.draft.side ?? "new") === (side ?? "new");
  if (sameAnchor) {
    if (writing) {
      showError("Add or clear your comment before leaving its context.");
      return;
    }
    const ranged = extendDraftRange(state.draft, { path, line, side });
    state.draft = ranged.endLine === undefined
      ? { body: state.draft.body, path: ranged.path, line: ranged.line, side: ranged.side }
      : { body: state.draft.body, path: ranged.path, line: ranged.line, endLine: ranged.endLine, side: ranged.side };
    clearError();
    renderDetails();
    renderDiff();
    byId<HTMLTextAreaElement>("comment-body")?.focus();
    return;
  }
  if (protectDraft()) return;
  state.draft = { body: "", path, line, side };
  renderDetails();
  renderDiff();
  byId<HTMLTextAreaElement>("comment-body")?.focus();
}
function isLineInDraftRange(path: string | undefined, line: number | undefined, side: Side): boolean {
  if (!path || line === undefined) return false;
  if (state.draft.path !== path || state.draft.line === undefined) return false;
  if ((state.draft.side ?? "new") !== side) return false;
  const start = state.draft.line;
  const end = state.draft.endLine ?? start;
  return line >= start && line <= end;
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
  lastRenderedView = "welcome";
  lastRenderedDetailKey = undefined;
  lastRenderedDiffKey = undefined;
  const root = byId<HTMLElement>("review-pane");
  clear(root);
  byId<HTMLElement>("diff-pane").replaceChildren(withText("div", "empty", "Start with a sample review or connect a project"));
  const card = el("div", "welcome-card");
  card.append(
    withText("div", "eyebrow", "Welcome to Review Desk"),
    withText("h1", "", "Your first review, step by step."),
    withText("p", "muted", "Read an agent's changes, leave feedback, and review its next attempt."),
  );
  const actions = el("div", "welcome-actions");
  const tutorial = withText("button", "primary-button", "Try a sample review");
  tutorial.type = "button";
  tutorial.onclick = () => { void startTutorial(); };
  const setup = withText("button", "secondary-button", "Set up my project");
  setup.type = "button";
  setup.onclick = () => { state.page = "setup"; renderSetup(); };
  actions.append(tutorial, setup);
  card.append(actions, withText("p", "muted", "The tutorial runs locally. No agent or account needed."));
  root.append(card);
}
async function startTutorial(): Promise<void> {
  if (writing) return;
  writing = true;
  ++readGeneration;
  let startedId: number | undefined;
  try {
    const result = await invoke<{ id: number }>("tutorial_start");
    startedId = result.id;
    state.page = "tutorial";
    state.selectedId = undefined;
    state.selectedRound = undefined;
    state.selectedFile = undefined;
    state.review = undefined;
    state.round = undefined;
    state.interdiff = undefined;
    state.earlierComments = [];
    state.onlySince = false;
    state.draft = { body: "" };
    expandedGeneratedFiles.clear();
    resetRenderCache();
    clearError();
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (startedId !== undefined) await loadReview(startedId, false);
}
async function advanceTutorial(): Promise<void> {
  const review = state.review;
  if (writing || state.page !== "tutorial" || !review) return;
  if (protectDraft()) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  let advanced = false;
  try {
    await invoke("tutorial_advance", { id: review.id });
    clearError();
    advanced = true;
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (advanced) await loadReview(review.id, false);
  else renderDetails();
}
async function exitTutorial(shouldRefresh = true): Promise<boolean> {
  if (writing || state.page !== "tutorial") return false;
  if (protectDraft()) return false;
  writing = true;
  ++readGeneration;
  try {
    await invoke("tutorial_end");
    state.page = "desk";
    state.selectedId = undefined;
    state.selectedRound = undefined;
    state.selectedFile = undefined;
    state.review = undefined;
    state.round = undefined;
    state.interdiff = undefined;
    state.earlierComments = [];
    state.onlySince = false;
    state.draft = { body: "" };
    expandedGeneratedFiles.clear();
    resetRenderCache();
    clearError();
  } catch (error) {
    showError(error);
    return false;
  } finally {
    writing = false;
  }
  if (shouldRefresh) await refresh();
  return true;
}
async function previewSetup(): Promise<void> {
  const trimmed = state.setupPath.trim();
  if (writing || !trimmed) return;
  writing = true;
  try {
    const raw = await invokeRaw<Record<string, unknown>>("setup_preview", { path: trimmed, agent: state.setupAgent, command: "review-desk" });
    state.rawSetupPlan = raw;
    state.setupPlan = camelize(raw) as SetupPlan;
    clearError();
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (state.page === "setup") renderSetup();
}
async function applySetup(): Promise<void> {
  if (writing || !state.rawSetupPlan) return;
  writing = true;
  let applied = false;
  try {
    await invokeRaw("setup_apply", { plan: state.rawSetupPlan });
    state.setupPlan = undefined;
    state.rawSetupPlan = undefined;
    state.page = "desk";
    resetRenderCache();
    clearError();
    applied = true;
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (applied) await refresh();
}
function renderSetup(): void {
  lastRenderedView = "setup";
  lastRenderedDetailKey = undefined;
  lastRenderedDiffKey = undefined;
  const root = byId<HTMLElement>("review-pane");
  clear(root);
  const card = el("div", "welcome-card");
  card.append(
    withText("div", "eyebrow", "Project setup"),
    withText("h1", "", "Connect your coding agent."),
    withText("p", "muted", "Preview the instruction files Review Desk would add to a project."),
  );
  const path = document.createElement("input");
  path.className = "setup-path";
  path.placeholder = "Absolute project path";
  path.value = state.setupPath;
  path.setAttribute("aria-label", "Project path");
  path.oninput = () => { state.setupPath = path.value; };
  const agent = document.createElement("select");
  agent.setAttribute("aria-label", "Coding agent");
  for (const value of ["codex", "claude", "both"]) {
    const option = withText("option", "", value === "codex" ? "Codex" : value === "claude" ? "Claude Code" : "Both");
    option.value = value;
    option.selected = value === state.setupAgent;
    agent.append(option);
  }
  agent.onchange = () => {
    state.setupAgent = agent.value;
    state.setupPlan = undefined;
    state.rawSetupPlan = undefined;
    renderSetup();
  };
  const preview = withText("button", "primary-button", "Preview setup changes");
  preview.type = "button";
  preview.disabled = writing;
  preview.onclick = () => { state.setupPath = path.value; void previewSetup(); };
  card.append(withText("label", "muted", "Project folder"), path, agent, preview);
  if (state.setupPlan) {
    card.append(withText("h2", "", "Changes"));
    for (const step of state.setupPlan.steps) card.append(withText("div", "setup-step", `${step.path}: ${step.detail}`));
    const apply = withText("button", "primary-button", "Apply setup changes");
    apply.type = "button";
    apply.disabled = writing || !state.rawSetupPlan;
    apply.onclick = () => { void applySetup(); };
    card.append(apply);
  }
  const back = withText("button", "secondary-button", "Back to inbox");
  back.type = "button";
  back.onclick = () => {
    state.page = "desk";
    lastRenderedView = "none";
    if (!state.reviews.length) renderWelcome();
    else { renderDetails(); renderDiff(); }
  };
  card.append(back);
  root.append(card);
  byId<HTMLElement>("diff-pane").replaceChildren(withText("div", "empty", "Setup preview"));
}
function saveDraft(): void { const input = document.querySelector<HTMLTextAreaElement>("#comment-body"); if (input) state.draft.body = input.value; }
function targetLabel(): string { const target = state.draft; return target.path ? formatCommentRange(target.path, target.line, target.endLine, target.side) : "general review comment"; }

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
  if (state.loading || writing) return;
  if (state.page === "setup" || state.page === "tutorial") return;
  saveDraft();
  state.loading = true;
  clearError();
  try {
    const reviews = await invoke<ReviewSummary[]>("list_reviews", { all: true });
    // The user may have entered onboarding while the inbox request was pending.
    if (state.page !== "desk") return;
    state.reviews = reviews;
    let selectionCleared = false;
    if (state.selectedId && !reviews.some(review => review.id === state.selectedId)) {
      if (protectDraft()) return;
      state.selectedId = undefined;
      state.review = undefined;
      state.round = undefined;
      state.interdiff = undefined;
      state.earlierComments = [];
      state.selectedRound = undefined;
      state.selectedFile = undefined;
      state.draft = { body: "" };
      expandedGeneratedFiles.clear();
      resetRenderCache();
      selectionCleared = true;
    }
    if (listDataFingerprint() !== lastListFingerprint) renderList();
    if (state.selectedId) {
      if (!backgroundReadInFlight) {
        backgroundReadInFlight = true;
        try { await loadReview(state.selectedId, true); } finally { backgroundReadInFlight = false; }
      }
    } else if (!reviews.length) {
      if (lastRenderedView !== "welcome") renderWelcome();
    } else if (selectionCleared || lastRenderedView !== "empty-desk") {
      const wasWelcome = lastRenderedView === "welcome";
      renderDetails();
      if (selectionCleared || wasWelcome) renderDiff();
    }
  } catch (error) {
    showError(error);
  } finally {
    state.loading = false;
  }
}
async function selectReviewFromSidebar(id: number): Promise<void> {
  if (state.page === "tutorial") {
    const exited = await exitTutorial(false);
    if (!exited) return;
  } else if (state.page === "setup") {
    state.page = "desk";
    lastRenderedView = "none";
  }
  await loadReview(id, false);
}
async function loadReview(id: number, keepPosition: boolean): Promise<void> {
  if (id !== state.selectedId && protectDraft()) return;
  const generation = ++readGeneration;
  try {
    const review = await invoke<Review>("load_review", reviewArgs({ id }));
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
      review ?? invoke<Review>("load_review", reviewArgs({ id })),
      invoke<Round>("load_round", reviewArgs({ id, number })),
      number > 1 ? invoke<Interdiff>("load_interdiff", reviewArgs({ id, number })) : undefined,
      number > 1 ? invoke<Round>("load_round", reviewArgs({ id, number: number - 1 })) : undefined,
    ]);
    if (generation !== readGeneration) return;
    // Text may have been entered while these reads were in flight.
    if (changesContext() && protectDraft()) { renderDetails(); return; }
    const earlierComments = earlier?.comments ?? [];
    const nextOnlySince = interdiff ? state.onlySince : false;
    const nextFiles: Array<RoundFile | InterdiffFile> = nextOnlySince && interdiff ? interdiff.files : round.files;
    const paths = nextFiles.map(file => file.path);
    const nextSelectedFile = keepPosition && state.selectedFile && paths.includes(state.selectedFile) ? state.selectedFile : paths[0];
    const nextFingerprint = roundDataFingerprint(freshReview, round, interdiff, earlierComments);
    const unchanged = keepPosition
      && !changesContext()
      && nextOnlySince === state.onlySince
      && nextSelectedFile === state.selectedFile
      && lastRenderedView === "detail"
      && nextFingerprint === lastRoundFingerprint;
    if (changesContext()) {
      state.draft = { body: "" };
      expandedGeneratedFiles.clear();
    }
    state.review = freshReview;
    state.selectedId = id;
    state.round = round;
    state.selectedRound = number;
    state.interdiff = interdiff;
    state.earlierComments = earlierComments;
    state.onlySince = nextOnlySince;
    state.selectedFile = nextSelectedFile;
    if (unchanged) return;
    lastRoundFingerprint = nextFingerprint;
    if (listDataFingerprint() !== lastListFingerprint) renderList();
    renderDetails();
    renderDiff();
  } catch (error) { if (generation === readGeneration) showError(error); }
}
function visibleFiles(): Array<RoundFile | InterdiffFile> { return state.onlySince && state.interdiff ? state.interdiff.files : state.round?.files ?? []; }
function activeFile(): RoundFile | undefined { return state.round?.files.find(file => file.path === state.selectedFile); }

function renderList(): void {
  lastListFingerprint = listDataFingerprint();
  const root = byId<HTMLDivElement>("review-list");
  clear(root);
  const groups: Status[] = ["needs_review", "changes_requested", "approved", "closed"];
  for (const status of groups) {
    const reviews = state.reviews.filter(review => review.status === status);
    if (!reviews.length) continue;
    root.append(withText("div", "group-title", `${statusLabel(status)} · ${reviews.length}`));
    for (const review of reviews) {
      const button = withText("button", `review-button${review.id === state.selectedId && state.page !== "tutorial" ? " selected" : ""}`, "");
      button.type = "button";
      const children: HTMLElement[] = [
        withText("div", "review-title", review.title),
        withText("div", "review-meta", `${review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot} · ${review.rounds} round${review.rounds === 1 ? "" : "s"}`),
      ];
      const added = review.addedLines ?? 0;
      const removed = review.removedLines ?? 0;
      const viewed = review.viewedFiles ?? 0;
      const statParts: Array<HTMLElement | Text> = [];
      if (added > 0 || removed > 0) {
        const plus = withText("span", "stat-added", `+${added}`);
        if (plus.style) plus.style.color = "var(--green)";
        const minus = withText("span", "stat-removed", `−${removed}`);
        if (minus.style) minus.style.color = "var(--red)";
        statParts.push(plus, text(" "), minus);
      }
      if (viewed > 0 && review.files > 0) {
        if (statParts.length) statParts.push(text(" · "));
        statParts.push(withText("span", "stat-viewed", `${viewed}/${review.files} viewed`));
      }
      if (statParts.length) {
        const stats = el("div", "review-meta review-stats");
        stats.append(...statParts);
        children.push(stats);
      }
      button.replaceChildren(...children);
      activate(button, () => { void selectReviewFromSidebar(review.id); });
      root.append(button);
    }
  }
  if (!root.childElementCount) root.append(withText("div", "empty", "No reviews yet"));
  byId<HTMLSpanElement>("subtitle").textContent = `${state.reviews.filter(review => review.status === "needs_review").length} waiting for you`;
}

function renderDetails(): void {
  const focused = document.activeElement instanceof HTMLTextAreaElement && document.activeElement.id === "comment-body" ? document.activeElement : undefined;
  const selection = focused ? [focused.selectionStart, focused.selectionEnd] : undefined;
  const root = byId<HTMLElement>("review-pane");
  const review = state.review;
  const round = state.round;
  const detailKey = review && round ? `${state.page}:${review.id}:${round.info.number}` : undefined;
  const sameDetail = detailKey !== undefined && detailKey === lastRenderedDetailKey;
  const savedScrollTop = sameDetail && typeof root.scrollTop === "number" ? root.scrollTop : 0;
  clear(root);
  if (!review || !round) {
    lastRenderedView = "empty-desk";
    lastRenderedDetailKey = undefined;
    root.append(withText("div", "empty", "Select a review"));
    return;
  }
  lastRenderedView = "detail";
  lastRenderedDetailKey = detailKey;
  if (state.page === "tutorial") {
    const banner = el("div", "notice");
    const message = review.status === "approved"
      ? "Sample review complete. Exit tutorial when you're ready to return to your inbox."
      : review.rounds.length > 1
        ? "The simulated agent submitted round 2. Compare changes since round 1, then turn off Changes since round to inspect the full diff before approving."
        : review.status === "changes_requested"
          ? "You requested changes on round 1. Show the simulated agent's revision to continue."
          : round.comments.length > 0
            ? "Sample review: click Request changes to send your feedback to the simulated agent."
            : "Sample review: inspect src/pagination.js, click line 2 to add a comment, then request changes.";
    banner.append(withText("div", "eyebrow", "Tutorial"), withText("p", "", message));
    const bannerActions = el("div", "review-actions");
    if (review.rounds.length === 1 && review.status === "changes_requested") {
      const advance = withText("button", "primary-button", "Show agent's revision");
      advance.type = "button";
      advance.disabled = writing;
      advance.onclick = () => { void advanceTutorial(); };
      bannerActions.append(advance);
    }
    const exit = withText("button", "secondary-button", "Exit tutorial");
    exit.type = "button";
    exit.disabled = writing;
    exit.onclick = () => { void exitTutorial(); };
    bannerActions.append(exit);
    banner.append(bannerActions);
    root.append(banner);
  }
  const header = el("header", "review-header");
  header.append(
    withText("h1", "", review.title),
    withText("span", `pill ${review.status}`, statusLabel(review.status)),
    withText("p", "muted", `${review.repoRoot} · ${round.info.branch ?? "detached HEAD"} · round ${round.info.number}`),
  );
  if (round.info.snapshotDigest) {
    const captured = round.info.snapshotDigest.slice(0, 12);
    if (round.currentSnapshotDigest && round.currentSnapshotDigest !== round.info.snapshotDigest) {
      header.append(withText("div", "notice", `Captured snapshot ${captured} · working tree is now ${round.currentSnapshotDigest.slice(0, 12)} (differs from reviewed snapshot)`));
    } else if (round.currentSnapshotDigest) {
      header.append(withText("p", "muted", `Snapshot ${captured} · matches working tree`));
    } else {
      header.append(withText("p", "muted", `Snapshot ${captured}`));
    }
  }
  if (review.rounds.at(-1)?.number !== round.info.number) {
    header.append(withText("div", "notice", `A newer round is available (round ${review.rounds.at(-1)?.number}). Select it when ready.`));
  }
  root.append(header);
  if (review.request) root.append(withText("div", "request", review.request));
  if (review.lookFor.length) root.append(withText("div", "look-for", review.lookFor.map(item => `• ${item}`).join("\n")));
  if (round.info.summary) root.append(withText("div", "summary", round.info.summary));
  const attention = round.attention ?? [];
  if (attention.length) {
    root.append(withText("h2", "", "Attention (advisory)"));
    for (const signal of attention) {
      const card = el("div", "comment");
      card.append(withText("div", "comment-label", `${signal.level.toUpperCase()} · ${signal.title}`), text(signal.detail));
      root.append(card);
    }
  }
  const evidence = round.evidence ?? [];
  if (evidence.length) {
    root.append(withText("h2", "", `Checks (${evidence.length})`));
    for (const item of evidence) {
      const card = el("div", "comment");
      const label = el("div", "comment-label");
      label.append(text(`${item.check} · ${item.provider} · ${item.result}`), withText("span", "muted", item.verified ? "Verified" : "Unverified"));
      const meta = [
        item.provenance.replaceAll("_", " "),
        ...(item.runId ? [`run ${item.runId}`] : []),
        `snapshot ${item.digest.slice(0, 12)}`,
        ...(item.stale ? ["stale"] : []),
      ].join(" · ");
      card.append(label, withText("div", "muted", meta));
      root.append(card);
    }
  }
  const controls = el("div", "round-controls");
  controls.append(text("Round"));
  const select = document.createElement("select");
  select.setAttribute("aria-label", "Active review round");
  for (const info of review.rounds) {
    const option = withText("option", "", String(info.number));
    option.value = String(info.number);
    option.selected = info.number === round.info.number;
    select.append(option);
  }
  select.onchange = () => { void loadRound(review.id, Number(select.value), false); };
  controls.append(select);
  const refreshButton = withText("button", "secondary-button", "Refresh round");
  refreshButton.type = "button";
  refreshButton.onclick = () => { void loadRound(review.id, round.info.number, true); };
  controls.append(refreshButton);
  if (state.interdiff) {
    const label = el("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = state.onlySince;
    checkbox.onchange = () => {
      if (protectDraft()) { checkbox.checked = state.onlySince; return; }
      state.onlySince = checkbox.checked;
      const paths = visibleFiles().map(file => file.path);
      if (!paths.includes(state.selectedFile ?? "")) state.selectedFile = paths[0];
      renderDetails();
      renderDiff();
    };
    label.append(checkbox, text(` Changes since round ${state.interdiff.earlier}`));
    controls.append(label);
  }
  root.append(controls);
  const actions = el("div", "review-actions");
  const approve = withText("button", "approve-button", "Approve");
  approve.type = "button";
  approve.disabled = writing || !canDecide() || state.onlySince;
  approve.onclick = () => { void submitVerdict("approved"); };
  const request = withText("button", "request-button", "Request changes");
  request.type = "button";
  request.disabled = writing || !canDecide() || round.comments.length === 0;
  request.onclick = () => { void submitVerdict("changes_requested"); };
  actions.append(approve, request);
  if (review.status !== "closed") {
    const close = withText("button", "secondary-button", "Close review");
    close.type = "button";
    close.disabled = writing;
    close.onclick = () => { void closeReview(); };
    actions.append(close);
  }
  if (state.page !== "tutorial") {
    const remove = withText("button", "request-button", "Delete review");
    remove.type = "button";
    remove.disabled = writing;
    remove.onclick = () => { void deleteReview(); };
    actions.append(remove);
  }
  root.append(actions);
  if (state.onlySince) root.append(withText("p", "muted", "Approval applies to the entire round. Turn off Changes since round to inspect the full diff before approving. You can still request changes from this comparison."));
  const files = el("div", "file-list");
  for (const source of visibleFiles()) {
    const file = { ...source, viewed: round.files.find(item => item.path === source.path)?.viewed ?? false, change: "kind" in source ? source.kind : source.change };
    const button = withText("button", `file-button${file.path === state.selectedFile ? " selected" : ""}`, "");
    button.type = "button";
    button.setAttribute("aria-label", `${file.viewed ? "Viewed" : "Unviewed"} ${file.path}`);
    activate(button, () => {
      if (protectDraft()) return;
      state.selectedFile = file.path;
      state.draft = { body: "", path: file.path };
      renderDetails();
      renderDiff();
    });
    button.append(
      withText("span", `view-dot${file.viewed ? " viewed" : ""}`, file.viewed ? "✓" : "•"),
      withText("span", "file-name", file.path),
      withText("span", "file-stat", file.change),
    );
    files.append(button);
  }
  root.append(files);
  for (const comment of round.comments.filter(item => !item.line)) appendComment(root, comment, true);
  renderCommentForm(root);
  if (sameDetail) root.scrollTop = savedScrollTop;
  if (selection) {
    const input = byId<HTMLTextAreaElement>("comment-body");
    input.focus();
    input.setSelectionRange(selection[0], selection[1]);
  }
}
function renderCommentForm(root: HTMLElement): void {
  const form = el("form", "comment-form");
  form.append(withText("label", "muted", `Comment on ${targetLabel()}`));
  const input = document.createElement("textarea");
  input.id = "comment-body";
  input.disabled = writing;
  input.rows = 4;
  input.placeholder = "Leave a comment…";
  input.value = state.draft.body;
  input.setAttribute("aria-label", "Comment text");
  input.oninput = () => { state.draft.body = input.value; };
  form.append(input);
  const submit = withText("button", "primary-button", "Add comment");
  submit.type = "submit";
  submit.disabled = writing;
  const general = withText("button", "secondary-button", "General comment");
  general.type = "button";
  general.onclick = () => { targetComment(); };
  const clearButton = withText("button", "secondary-button", "Clear");
  clearButton.type = "button";
  clearButton.onclick = () => { if (writing) return; state.draft = { body: "" }; renderDetails(); renderDiff(); };
  form.append(submit, general, clearButton);
  form.onsubmit = event => { event.preventDefault(); void submitComment(); };
  root.append(form);
}
async function submitComment(): Promise<void> {
  const review = state.review;
  const round = state.round;
  const body = state.draft.body.trim();
  if (writing || !review || !round || !body || !canComment()) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  try {
    await invoke("add_comment", reviewArgs({ id: review.id, round: round.info.number, path: state.draft.path, line: state.draft.line, end_line: state.draft.endLine, side: state.draft.side, body }));
    state.draft = { body: "" };
    renderDetails();
    renderDiff();
    await loadRound(review.id, round.info.number, true);
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderDetails();
  }
}
async function submitVerdict(verdict: Verdict): Promise<void> {
  const review = state.review;
  const round = state.round;
  if (writing || !review || !round || !canDecide() || (verdict === "changes_requested" && round.comments.length === 0) || protectDraft()) return;
  if (verdict === "approved" && state.onlySince) {
    showError("Switch to the full diff before approving the entire round.");
    return;
  }
  writing = true;
  ++readGeneration;
  renderDetails();
  try {
    await invoke("set_verdict", reviewArgs({ id: review.id, round: round.info.number, verdict }));
    await loadReview(review.id, true);
    const summary = state.reviews.find(item => item.id === review.id);
    if (summary && state.review && state.page !== "tutorial") {
      summary.status = state.review.status;
      renderList();
    }
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderDetails();
  }
}
async function closeReview(): Promise<void> {
  const review = state.review;
  if (writing || !review || review.status === "closed" || protectDraft()) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  try {
    await invoke("close_review", reviewArgs({ id: review.id }));
    await loadReview(review.id, true);
    const summary = state.reviews.find(item => item.id === review.id);
    if (summary && state.review && state.page !== "tutorial") {
      summary.status = state.review.status;
      renderList();
    }
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderDetails();
  }
}
async function deleteReview(): Promise<void> {
  const review = state.review;
  if (writing || state.page === "tutorial" || !review) return;
  if (!window.confirm(`Permanently delete "${review.title}" and all of its rounds and comments?`)) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  let deleted = false;
  try {
    await invoke("delete_review", { id: review.id });
    state.reviews = state.reviews.filter(item => item.id !== review.id);
    state.selectedId = undefined;
    state.selectedRound = undefined;
    state.selectedFile = undefined;
    state.review = undefined;
    state.round = undefined;
    state.interdiff = undefined;
    state.earlierComments = [];
    state.onlySince = false;
    state.draft = { body: "" };
    expandedGeneratedFiles.clear();
    resetRenderCache();
    clearError();
    deleted = true;
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (deleted) {
    renderList();
    if (!state.reviews.length) renderWelcome();
    else {
      renderDetails();
      renderDiff();
    }
    await refresh();
  } else {
    renderDetails();
  }
}
async function deleteComment(comment: Comment): Promise<void> {
  const review = state.review;
  const round = state.round;
  if (writing || !review || !round) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  try {
    await invoke("delete_comment", reviewArgs({ id: review.id, round: round.info.number, comment: comment.id }));
    await loadRound(review.id, round.info.number, true);
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderDetails();
  }
}
async function toggleViewed(file: RoundFile): Promise<void> {
  const review = state.review;
  const round = state.round;
  if (writing || !review || !round) return;
  writing = true;
  ++readGeneration;
  renderDetails();
  try {
    await invoke("set_viewed", reviewArgs({ id: review.id, round: round.info.number, path: file.path, viewed: !file.viewed }));
    await loadRound(review.id, round.info.number, true);
    const summary = state.reviews.find(item => item.id === review.id);
    if (summary && state.review && state.round && state.page !== "tutorial" && state.review.rounds.at(-1)?.number === state.round.info.number) {
      summary.viewedFiles = state.round.files.filter(item => item.viewed).length;
      summary.files = state.round.files.length;
      renderList();
    }
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderDetails();
  }
}

function renderDiff(): void {
  const root = byId<HTMLElement>("diff-pane");
  const round = state.round;
  const path = state.selectedFile;
  const collapsed = !!path && isGeneratedOrLockfile(path) && !expandedGeneratedFiles.has(path);
  const diffKey = round && path ? `${state.page}:${state.selectedId ?? ""}:${round.info.number}:${path}:${state.onlySince}:${collapsed}` : undefined;
  const sameDiff = diffKey !== undefined && diffKey === lastRenderedDiffKey;
  const savedScrollTop = sameDiff && typeof root.scrollTop === "number" ? root.scrollTop : 0;
  clear(root);
  if (!round || !path) {
    lastRenderedDiffKey = undefined;
    root.append(withText("div", "empty", "Select a file"));
    return;
  }
  const source = state.onlySince ? state.interdiff?.files.find(file => file.path === path) : round.files.find(file => file.path === path);
  if (!source) {
    lastRenderedDiffKey = undefined;
    return;
  }
  const header = el("header", "diff-header");
  header.append(withText("h2", "", path));
  const modes = el("div", "diff-modes");
  for (const mode of ["unified", "side-by-side"] as const) {
    const button = withText("button", `secondary-button${state.diffMode === mode ? " selected" : ""}`, mode === "unified" ? "Unified" : "Side by side");
    button.type = "button";
    button.setAttribute("aria-pressed", String(state.diffMode === mode));
    button.onclick = () => { state.diffMode = mode; localStorage.setItem("review-desk-diff-mode", mode); renderDiff(); };
    modes.append(button);
  }
  header.append(modes);
  const search = el("input");
  search.type = "search";
  search.placeholder = "Search diff";
  search.setAttribute("aria-label", "Search diff");
  const count = withText("span", "", "");
  let matchIndex = -1;
  let hunkIndex = -1;
  const matches = (): HTMLElement[] => Array.from(root.querySelectorAll<HTMLElement>(".diff-row:not(.hunk), .side-line"))
    .filter(node => search.value.length > 0 && (node.textContent ?? "").toLocaleLowerCase().includes(search.value.toLocaleLowerCase()));
  const jumpMatch = (direction: number): void => {
    const rows = matches();
    if (!rows.length) { count.textContent = "0 matches"; return; }
    matchIndex = (matchIndex < 0 ? (direction > 0 ? 0 : rows.length - 1) : (matchIndex + direction + rows.length) % rows.length);
    rows[matchIndex].scrollIntoView({ block: "center" });
    count.textContent = `${matchIndex + 1} of ${rows.length} matching lines`;
  };
  search.oninput = () => {
    matchIndex = -1;
    for (const row of Array.from(root.querySelectorAll<HTMLElement>(".diff-row, .side-line"))) row.style.outline = "";
    const rows = matches();
    for (const row of rows) row.style.outline = "2px solid #d99b00";
    count.textContent = search.value ? `${rows.length} matching lines` : "";
  };
  search.onkeydown = event => {
    if (event.key === "Enter") { event.preventDefault(); jumpMatch(event.shiftKey ? -1 : 1); }
  };
  header.append(search, count);
  for (const [label, direction] of [["Previous match", -1], ["Next match", 1], ["Previous hunk", -1], ["Next hunk", 1]] as const) {
    const button = withText("button", "secondary-button", label);
    button.type = "button";
    button.onclick = () => {
      if (label.endsWith("match")) { jumpMatch(direction); return; }
      const hunks = Array.from(root.querySelectorAll<HTMLElement>(".hunk, .side-hunk"));
      if (!hunks.length) return;
      hunkIndex = (hunkIndex < 0 ? (direction > 0 ? 0 : hunks.length - 1) : (hunkIndex + direction + hunks.length) % hunks.length);
      hunks[hunkIndex].scrollIntoView({ block: "center" });
    };
    header.append(button);
  }
  const copy = withText("button", "secondary-button", "Copy path");
  copy.type = "button";
  copy.onclick = () => { void navigator.clipboard?.writeText(path); };
  header.append(copy);
  const file = activeFile();
  if (file) {
    const viewed = withText("button", "secondary-button", file.viewed ? "Mark unviewed" : "Mark viewed");
    viewed.type = "button";
    viewed.disabled = writing;
    viewed.onclick = () => { void toggleViewed(file); };
    header.append(viewed);
  }
  root.append(header);
  if ("notice" in source && source.notice) {
    root.append(withText("div", "notice", source.notice));
  }
  if ("kind" in source && source.kind === "unreadable") {
    root.append(withText("div", "notice", "Content unavailable; changes cannot be ruled out."));
    lastRenderedDiffKey = diffKey;
    if (sameDiff) root.scrollTop = savedScrollTop;
    return;
  }
  if (source.patch) {
    const comments = round.comments.filter(comment => comment.path === path);
    if (collapsed) {
      const banner = el("div", "notice generated-collapsed");
      const note = comments.length
        ? `Generated or lockfile diff collapsed by default (${comments.length} comment${comments.length === 1 ? "" : "s"}).`
        : "Generated or lockfile diff collapsed by default.";
      banner.append(withText("p", "", note));
      const show = withText("button", "secondary-button", "Show diff");
      show.type = "button";
      show.onclick = () => {
        expandedGeneratedFiles.add(path);
        renderDiff();
      };
      banner.append(show);
      root.append(banner);
    } else if (state.diffMode === "side-by-side") {
      renderSideBySide(root, source.patch, comments);
    } else {
      renderPatch(root, source.patch, comments);
    }
  } else {
    root.append(withText("div", "empty", "No textual changes. File metadata or path may have changed."));
  }
  lastRenderedDiffKey = diffKey;
  if (sameDiff) root.scrollTop = savedScrollTop;
}
function renderPatch(root: HTMLElement, patch: string, comments: Comment[]): void {
  const container = el("div", "patch");
  if (state.onlySince) {
    for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path)) {
      appendComment(container, comment, false);
    }
  }
  for (const row of parsePatch(patch)) {
    if (row.kind === "hunk") {
      container.append(withText("div", "diff-row hunk", row.text));
      continue;
    }
    const target = unifiedRowTarget(row);
    const inRange = isLineInDraftRange(state.selectedFile, target.line, target.side);
    const node = withText("button", `diff-row ${row.kind}${inRange ? " in-range" : ""}`, "");
    node.type = "button";
    node.title = unifiedRowTooltip(row);
    if (inRange && node.style) {
      node.style.background = "var(--accent-soft)";
      node.style.boxShadow = "inset 3px 0 0 var(--accent)";
    }
    node.append(
      withText("span", "line", row.oldLine ? String(row.oldLine) : ""),
      withText("span", "line", row.newLine ? String(row.newLine) : ""),
      text(row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " "),
    );
    appendHighlightedCode(node, row.text, state.selectedFile ?? "");
    activate(node, event => {
      if (state.onlySince && row.kind === "removed") {
        showError("Comments on earlier-round lines must be added in the full diff.");
        return;
      }
      targetComment(state.selectedFile, target.line, target.side, Boolean(event?.shiftKey));
    });
    container.append(node);
    for (const comment of comments.filter(item => matchesUnifiedComment(row, item))) {
      appendComment(container, comment, true);
    }
  }
  root.append(container);
}
function commentable(row?: DiffRow): boolean { return isCommentableDiffRow(row); }
function renderSideBySide(root: HTMLElement, patch: string, comments: Comment[]): void {
  const container = el("div", "side-by-side");
  const labels = el("div", "side-labels");
  labels.append(
    withText("span", "side-label", state.onlySince ? `Round ${state.interdiff?.earlier ?? 1}` : "Before"),
    withText("span", "side-label", state.onlySince ? `Round ${state.selectedRound ?? 1}` : "After"),
  );
  container.append(labels);
  if (state.onlySince) {
    for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path)) {
      appendComment(container, comment, false);
    }
  }
  for (const row of toSideBySide(parsePatch(patch))) {
    if (row.kind === "hunk") {
      container.append(withText("div", "side-hunk", row.left?.text ?? ""));
      continue;
    }
    const pair = el("div", "side-pair");
    pair.append(
      renderSideCell(row.left, "left", comments),
      renderSideCell(row.right, "right", comments),
    );
    container.append(pair);
  }
  root.append(container);
}
function renderSideCell(row: DiffRow | undefined, column: SideColumn, comments: Comment[]): HTMLElement {
  const cell = el("div", `side-cell${row ? ` ${row.kind}` : " placeholder"}`);
  if (!row || !commentable(row)) return cell;
  const target = sideCellTarget(row, column);
  const inRange = isLineInDraftRange(state.selectedFile, target.line, target.side);
  const button = withText("button", `side-line${inRange ? " in-range" : ""}`, "");
  button.type = "button";
  if (button.style) {
    button.style.gridTemplateColumns = "52px 18px minmax(0, 1fr)";
    if (inRange) {
      button.style.background = "var(--accent-soft)";
      button.style.boxShadow = "inset 3px 0 0 var(--accent)";
    }
  }
  button.title = sideCellTooltip(row, column);
  const lineNumber = column === "left" ? row.oldLine : row.newLine;
  const marker = column === "left"
    ? (row.kind === "removed" ? "-" : " ")
    : (row.kind === "added" ? "+" : " ");
  button.append(
    withText("span", "line", lineNumber ? String(lineNumber) : ""),
    text(marker),
  );
  appendHighlightedCode(button, row.text, state.selectedFile ?? "");
  activate(button, event => {
    if (state.onlySince && column === "left") {
      showError("Comments on earlier-round lines must be added in the full diff.");
      return;
    }
    targetComment(state.selectedFile, target.line, target.side, Boolean(event?.shiftKey));
  });
  cell.append(button);
  for (const comment of comments.filter(item => matchesSideComment(row, column, item))) {
    appendComment(cell, comment, true);
  }
  return cell;
}
function appendComment(root: HTMLElement, comment: Comment, allowDelete: boolean): void {
  const card = el("article", "comment");
  const label = el("div", "comment-label");
  label.append(text(formatCommentRange(comment.path, comment.line, comment.endLine, comment.side)));
  if (allowDelete && !state.round?.info.verdict) {
    const remove = withText("button", "comment-delete", "Delete");
    remove.type = "button";
    remove.disabled = writing;
    remove.onclick = () => { void deleteComment(comment); };
    label.append(remove);
  }
  card.append(label, text(comment.body));
  root.append(card);
}

function manualRefresh(): void {
  if (state.page === "tutorial") {
    if (state.selectedId) void loadReview(state.selectedId, true);
    return;
  }
  if (state.page === "setup") return;
  void refresh();
}

byId<HTMLButtonElement>("refresh").onclick = manualRefresh;
document.addEventListener("keydown", event => {
  if (event.target instanceof HTMLTextAreaElement) {
    if (event.key === "Escape") { event.preventDefault(); (event.target as HTMLTextAreaElement).blur(); }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) { event.preventDefault(); void submitComment(); }
    return;
  }
  if (event.target instanceof HTMLInputElement || (typeof HTMLSelectElement !== "undefined" && event.target instanceof HTMLSelectElement)) return;
  if (event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
  if (event.key === "r") { event.preventDefault(); manualRefresh(); }
  if (state.page === "setup") return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    const files = visibleFiles();
    const index = files.findIndex(file => file.path === state.selectedFile);
    const next = event.key === "ArrowDown" ? index + 1 : index - 1;
    if (files[next]) {
      if (protectDraft()) return;
      event.preventDefault();
      state.selectedFile = files[next].path;
      renderDetails();
      renderDiff();
    }
  }
});
void refresh();
setInterval(() => { void refresh(); }, 2000);

// Keep onboarding available after the inbox contains reviews.
const sampleButton = withText("button", "", "Try sample");
sampleButton.type = "button";
sampleButton.onclick = () => { if (!protectDraft()) void startTutorial(); };
const setupButton = withText("button", "", "Set up project");
setupButton.type = "button";
setupButton.onclick = () => {
  if (protectDraft()) return;
  state.page = "setup";
  renderSetup();
};
byId<HTMLElement>("desk-actions").append(sampleButton, setupButton);

const shortcutHelp = el("details");
shortcutHelp.append(withText("summary", "", "Keyboard shortcuts"), withText("p", "muted", "Outside text fields: ↑/↓ select files; R refreshes. In a comment: Ctrl+Enter (⌘+Enter on Mac) submits; Escape leaves the field and keeps your draft."));
byId<HTMLElement>("desk-actions").append(shortcutHelp);
