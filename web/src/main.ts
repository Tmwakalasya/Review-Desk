import {
  buildExpandedDiff,
  buildFileTree,
  camelize,
  computeIntralineDiff,
  countPatchLines,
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
  type DiffRow,
  type DiffSide,
  type FileTreeEntry,
  type FileTreeNode,
  type InlineSegment,
  type SideColumn,
} from "./transform.js";

type Status = "needs_review" | "changes_requested" | "approved" | "closed";
type Side = DiffSide;
type Verdict = "approved" | "changes_requested";
type DiffMode = "unified" | "side-by-side";
type ThemeMode = "dark" | "light";
type RailTab = "files" | "inbox" | "brief";
type AttentionLevel = "info" | "caution" | "high";

interface ReviewSummary {
  id: number;
  title: string;
  repoRoot: string;
  status: Status;
  rounds: number;
  files: number;
  viewedFiles?: number;
  addedLines?: number;
  removedLines?: number;
}
interface RoundInfo {
  id: number;
  number: number;
  summary?: string;
  base: string;
  head?: string;
  branch?: string;
  verdict?: Verdict;
  verdictAt?: number;
  submittedAt: number;
  fileCount: number;
  snapshotDigest?: string | null;
}
interface Review {
  id: number;
  title: string;
  request?: string;
  lookFor: string[];
  repoRoot: string;
  status: Status;
  rounds: RoundInfo[];
}
interface RoundFile {
  path: string;
  previousPath?: string;
  change: string;
  patch?: string;
  notice?: string;
  before?: string;
  after?: string;
  viewed: boolean;
}
interface Comment {
  id: number;
  path?: string;
  line?: number;
  endLine?: number;
  side?: Side;
  body: string;
  createdAt: number;
}
interface Evidence {
  id: number;
  digest: string;
  provider: string;
  check: string;
  result: string;
  startedAt: number;
  finishedAt: number;
  provenance: string;
  runId?: string | null;
  verified: boolean;
  stale: boolean;
}
interface AttentionSignal {
  code: string;
  level: AttentionLevel;
  title: string;
  detail: string;
  advisory: boolean;
}
interface Round {
  info: RoundInfo;
  files: RoundFile[];
  comments: Comment[];
  evidence?: Evidence[];
  currentSnapshotDigest?: string | null;
  attention?: AttentionSignal[];
}
interface InterdiffFile {
  path: string;
  kind: string;
  patch?: string;
  backToBase: boolean;
}
interface Interdiff {
  earlier: number;
  baseMoved: boolean;
  files: InterdiffFile[];
}
interface SetupPlan {
  repoRoot: string;
  steps: Array<{ path: string; action: string; detail: string; before?: string; after?: string }>;
  agent: string;
  command: string;
  allowClaude: boolean;
  requireApproval?: boolean;
  database?: string | null;
  mcp?: boolean;
  removeMcp?: boolean;
}
interface UiContext {
  mode: string;
  dbPath?: string;
  defaultRepo?: string | null;
  defaultBase?: string | null;
  initialReviewId?: number | null;
}
interface DraftState {
  body: string;
  path?: string;
  line?: number;
  endLine?: number;
  side?: Side;
}

declare global {
  interface Window {
    __TAURI__?: {
      core: {
        invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
      };
    };
  }
}

let browserToken: string | undefined;

function setBrowserToken(token?: string): void {
  browserToken = token;
}

const invokeRaw = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
  const api = window.__TAURI__?.core;
  if (api) return api.invoke<T>(command, args);
  if (typeof fetch !== "function") {
    throw new Error("Review Desk is not running inside Tauri or a browser.");
  }
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (browserToken) headers["X-Review-Desk-Token"] = browserToken;
  const response = await fetch(`/api/${encodeURIComponent(command)}`, {
    method: "POST",
    credentials: "same-origin",
    headers,
    body: JSON.stringify(args ?? {}),
  });
  let payload: unknown = {};
  try {
    payload = await response.json();
  } catch {
    payload = {};
  }
  if (!response.ok || (payload && typeof payload === "object" && "error" in payload)) {
    const message = payload && typeof payload === "object" && "error" in payload
      ? String((payload as { error: unknown }).error)
      : `Request failed with status ${response.status}`;
    throw new Error(message);
  }
  return (payload as { ok: T }).ok;
};

const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
  camelize(await invokeRaw<unknown>(command, args)) as T;

const byId = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const text = (value: string): Text => document.createTextNode(value);
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string): HTMLElementTagNameMap[K] => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  return node;
};
const withText = <K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  value: string,
): HTMLElementTagNameMap[K] => {
  const node = el(tag, className);
  if (value) node.append(text(value));
  return node;
};
const clear = (node: HTMLElement | null | undefined): void => {
  if (node) node.replaceChildren();
};

const statusLabel = (status: Status): string =>
  ({
    needs_review: "Needs review",
    changes_requested: "Waiting on agent",
    approved: "Approved",
    closed: "Closed",
  }[status]);

function changeBadgeLetter(change: string): { letter: string; cls: string } {
  const lower = change.toLowerCase();
  if (lower.startsWith("add") || lower === "a") return { letter: "A", cls: "A" };
  if (lower.startsWith("del") || lower.startsWith("rem") || lower === "d") return { letter: "D", cls: "D" };
  if (lower.startsWith("ren") || lower === "r") return { letter: "R", cls: "R" };
  return { letter: "M", cls: "M" };
}

function safeStorageGet(key: string): string | null {
  try {
    return typeof localStorage !== "undefined" ? localStorage.getItem(key) : null;
  } catch {
    return null;
  }
}

function safeStorageSet(key: string, value: string): void {
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or disabled storage errors.
  }
}

function safeStorageRemove(key: string): void {
  try {
    if (typeof localStorage !== "undefined" && typeof localStorage.removeItem === "function") {
      localStorage.removeItem(key);
    }
  } catch {
    // Ignore storage errors.
  }
}

function initialTheme(): ThemeMode {
  const saved = safeStorageGet("review-desk-theme");
  return saved === "light" ? "light" : "dark";
}

const savedMode = safeStorageGet("review-desk-diff-mode");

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
  theme: ThemeMode;
  railTab: RailTab;
  railCollapsed: boolean;
  fileFilter: string;
  loading: boolean;
  draft: DraftState;
  composerOpen: boolean;
  page: "desk" | "welcome" | "setup" | "tutorial";
  setupPath: string;
  setupPlan?: SetupPlan;
  rawSetupPlan?: Record<string, unknown>;
  setupAgent: string;
  capturePath: string;
  captureBase: string;
  captureTitle: string;
  modal: "none" | "palette" | "capture" | "shortcuts";
  paletteQuery: string;
  paletteIndex: number;
  defaultRepo?: string;
  defaultBase?: string;
} = {
  reviews: [],
  earlierComments: [],
  onlySince: false,
  diffMode: savedMode === "side-by-side" ? "side-by-side" : "unified",
  theme: initialTheme(),
  railTab: "files",
  railCollapsed: false,
  fileFilter: "",
  loading: false,
  draft: { body: "" },
  composerOpen: false,
  page: "desk",
  setupPath: "",
  setupAgent: "codex",
  capturePath: "",
  captureBase: "",
  captureTitle: "",
  modal: "none",
  paletteQuery: "",
  paletteIndex: 0,
};

let readGeneration = 0;
let backgroundReadInFlight = false;
let writing = false;
let lastKnownRevision: string | undefined;
let lastListFingerprint = "";
let lastRoundFingerprint = "";
let lastRenderedView: "none" | "welcome" | "setup" | "empty-desk" | "detail" = "none";
let lastRenderedDiffKey: string | undefined;
let lastRenderedDetailKey: string | undefined;
let toastTimer: ReturnType<typeof setTimeout> | undefined;
let currentHunkIndex = -1;

const expandedGeneratedFiles = new Set<string>();
const collapsedDirs = new Set<string>();
const expandedContextGaps = new Map<string, number>();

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

function roundDataFingerprint(
  review: Review | undefined,
  round: Round | undefined,
  interdiff: Interdiff | undefined,
  earlierComments: Comment[],
): string {
  return JSON.stringify({ review, round, interdiff, earlierComments });
}

function listDataFingerprint(): string {
  return JSON.stringify({ reviews: state.reviews, selectedId: state.selectedId, page: state.page });
}

function draftStorageKey(
  page = state.page,
  reviewId = state.selectedId,
  roundNum = state.selectedRound,
): string | undefined {
  if (reviewId === undefined || roundNum === undefined) return undefined;
  return `review-desk-draft:${page}:${reviewId}:${roundNum}`;
}

function persistDraftToStorage(): void {
  const key = draftStorageKey();
  if (!key) return;
  if (state.draft.body.length > 0) {
    safeStorageSet(key, JSON.stringify(state.draft));
  } else {
    safeStorageRemove(key);
  }
}

function restoreDraftFromStorage(page: string, reviewId: number, roundNum: number): DraftState | undefined {
  const raw = safeStorageGet(`review-desk-draft:${page}:${reviewId}:${roundNum}`);
  if (!raw) return undefined;
  try {
    const parsed = JSON.parse(raw) as Partial<DraftState>;
    if (typeof parsed.body === "string" && parsed.body.length > 0) {
      return {
        body: parsed.body,
        path: typeof parsed.path === "string" ? parsed.path : undefined,
        line: typeof parsed.line === "number" ? parsed.line : undefined,
        endLine: typeof parsed.endLine === "number" ? parsed.endLine : undefined,
        side: parsed.side === "old" || parsed.side === "new" ? parsed.side : undefined,
      };
    }
  } catch {
    // Ignore corrupt local draft.
  }
  return undefined;
}

function applyTheme(): void {
  if (typeof document !== "undefined" && document.documentElement?.setAttribute) {
    document.documentElement.setAttribute("data-theme", state.theme);
  }
  const btn = byId<HTMLButtonElement>("theme-toggle");
  if (btn) {
    btn.title = state.theme === "dark" ? "Switch to Warm Stone Light theme" : "Switch to Obsidian Dark theme";
    btn.setAttribute("aria-label", btn.title);
    btn.textContent = state.theme === "dark" ? "☀" : "☾";
  }
}

function toggleTheme(): void {
  state.theme = state.theme === "dark" ? "light" : "dark";
  safeStorageSet("review-desk-theme", state.theme);
  applyTheme();
}

function updateLayoutClasses(): void {
  const layout = byId<HTMLElement>("app-layout");
  if (!layout) return;
  const fullStage = state.page === "welcome" || state.page === "setup" || (state.page === "desk" && !state.reviews.length && !state.review);
  const classes = ["layout"];
  if (fullStage) classes.push("full-stage");
  else if (state.railCollapsed) classes.push("rail-collapsed");
  layout.className = classes.join(" ");
}

function setRailTab(tab: RailTab): void {
  state.railTab = tab;
  if (state.railCollapsed) {
    state.railCollapsed = false;
    updateLayoutClasses();
  }
  syncRailTabs();
  if (tab === "files" || tab === "brief") {
    renderDetails();
  }
}

function syncRailTabs(): void {
  const filesTab = byId<HTMLButtonElement>("tab-files");
  const inboxTab = byId<HTMLButtonElement>("tab-inbox");
  const briefTab = byId<HTMLButtonElement>("tab-brief");
  const inboxPanel = byId<HTMLElement>("inbox-panel");
  const reviewPane = byId<HTMLElement>("review-pane");

  const tabs: Array<[HTMLButtonElement | null, RailTab, string, number | undefined]> = [
    [filesTab, "files", "Files", state.round ? visibleFiles().length : undefined],
    [inboxTab, "inbox", "Sessions", state.reviews.filter(r => r.status === "needs_review").length || undefined],
    [briefTab, "brief", "Brief", (state.round?.attention?.length ?? 0) + (state.round?.evidence?.length ?? 0) || undefined],
  ];
  for (const [btn, tab, label, badge] of tabs) {
    if (!btn) continue;
    const active = state.railTab === tab;
    btn.className = `rail-tab${active ? " active" : ""}`;
    btn.setAttribute("aria-selected", String(active));
    clear(btn);
    btn.append(text(label));
    if (badge && badge > 0) {
      btn.append(withText("span", "tab-badge", String(badge)));
    }
  }
  const fullStage = state.page === "welcome" || state.page === "setup";
  if (inboxPanel) inboxPanel.hidden = fullStage || state.railTab !== "inbox";
  if (reviewPane) reviewPane.hidden = !fullStage && state.railTab === "inbox";
}

function showToast(message: string): void {
  const node = byId<HTMLDivElement>("toast");
  if (!node) return;
  node.textContent = message;
  node.hidden = false;
  if (toastTimer !== undefined) clearTimeout(toastTimer);
  if (typeof setTimeout === "function") {
    toastTimer = setTimeout(() => {
      node.hidden = true;
    }, 2600);
  }
}

function showError(error: unknown): void {
  const node = byId<HTMLDivElement>("error");
  if (!node) return;
  node.textContent = error instanceof Error ? error.message : String(error);
  node.hidden = false;
}

function clearError(): void {
  const node = byId<HTMLDivElement>("error");
  if (node) node.hidden = true;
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

function saveDraft(): void {
  const input = document.querySelector<HTMLTextAreaElement>("#comment-body");
  if (input) state.draft.body = input.value;
  persistDraftToStorage();
}

function protectDraft(): boolean {
  saveDraft();
  if (writing || state.draft.body.length > 0) {
    showError("Add or clear your comment before leaving its context.");
    return true;
  }
  return false;
}

function targetLabel(): string {
  const target = state.draft;
  return target.path
    ? formatCommentRange(target.path, target.line, target.endLine, target.side)
    : "general review comment";
}

function canComment(): boolean {
  const review = state.review;
  const round = state.round;
  return !!review && !!round && review.status !== "closed" && !round.info.verdict && review.rounds.at(-1)?.number === round.info.number;
}

function canDecide(): boolean {
  return canComment() && state.review?.status === "needs_review";
}

function isLineInDraftRange(path: string | undefined, line: number | undefined, side: Side): boolean {
  if (!path || line === undefined) return false;
  if (state.draft.path !== path || state.draft.line === undefined) return false;
  if ((state.draft.side ?? "new") !== side) return false;
  const start = state.draft.line;
  const end = state.draft.endLine ?? start;
  return line >= start && line <= end;
}

function isDraftAnchoredAtRow(row: DiffRow, side?: Side): boolean {
  if (!state.composerOpen || !state.draft.path || state.draft.path !== state.selectedFile || state.draft.line === undefined) {
    return false;
  }
  const anchorLine = state.draft.endLine ?? state.draft.line;
  const draftSide = state.draft.side ?? "new";
  if (side && side !== draftSide) return false;
  if (draftSide === "old") return row.oldLine === anchorLine && (side === "old" || row.kind === "removed");
  return row.newLine === anchorLine && row.kind !== "removed";
}

function targetComment(path?: string, line?: number, side?: Side, extend = false): void {
  if (!canComment()) return;
  saveDraft();
  const sameAnchor =
    extend &&
    path !== undefined &&
    line !== undefined &&
    state.draft.path === path &&
    state.draft.line !== undefined &&
    (state.draft.side ?? "new") === (side ?? "new");
  if (sameAnchor) {
    if (writing) {
      showError("Add or clear your comment before leaving its context.");
      return;
    }
    const ranged = extendDraftRange(state.draft, { path, line, side });
    state.draft = ranged.endLine === undefined
      ? { body: state.draft.body, path: ranged.path, line: ranged.line, side: ranged.side }
      : { body: state.draft.body, path: ranged.path, line: ranged.line, endLine: ranged.endLine, side: ranged.side };
    state.composerOpen = true;
    persistDraftToStorage();
    clearError();
    renderDetails();
    renderDiff();
    byId<HTMLTextAreaElement>("comment-body")?.focus();
    return;
  }
  if (protectDraft()) return;
  state.draft = { body: "", path, line, side };
  state.composerOpen = true;
  persistDraftToStorage();
  if (!path || line === undefined) {
    state.railTab = "brief";
    syncRailTabs();
  }
  renderDetails();
  renderDiff();
  byId<HTMLTextAreaElement>("comment-body")?.focus();
}

function insertSuggestionIntoDraft(): void {
  const file = activeFile();
  const excerpt = extractSourceLines(file, state.draft.line, state.draft.endLine, state.draft.side);
  const block = `\`\`\`suggestion\n${excerpt}\n\`\`\``;
  const prefix = state.draft.body.trim().length > 0 ? `${state.draft.body.trimEnd()}\n\n` : "";
  state.draft.body = `${prefix}${block}`;
  persistDraftToStorage();
  const textarea = document.querySelector<HTMLTextAreaElement>("#comment-body");
  if (textarea) {
    textarea.value = state.draft.body;
    textarea.focus();
  } else {
    renderDiff();
    renderDetails();
  }
}

async function copyFeedbackPrompt(): Promise<void> {
  const review = state.review;
  const round = state.round;
  if (!review || !round) return;
  const prompt = formatFeedbackPrompt({
    reviewId: review.id,
    reviewTitle: review.title,
    repoRoot: review.repoRoot,
    branch: round.info.branch,
    base: round.info.base,
    roundNumber: round.info.number,
    request: review.request,
    files: round.files,
    comments: round.comments,
  });
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(prompt);
    } else {
      throw new Error("Clipboard API unavailable");
    }
    const count = round.comments.length;
    showToast(
      count > 0
        ? `Copied feedback prompt (${count} comment${count === 1 ? "" : "s"})`
        : "Copied feedback prompt",
    );
  } catch {
    showError("Could not access clipboard. Grant clipboard permission or copy from the Brief tab.");
  }
}

async function exportReviewJson(): Promise<void> {
  const review = state.review;
  if (!review || writing) return;
  try {
    const exported = await invokeRaw<unknown>("export_review", reviewArgs({ id: review.id }));
    const jsonText = JSON.stringify(exported, null, 2);
    if (typeof Blob !== "undefined" && typeof URL !== "undefined" && typeof URL.createObjectURL === "function") {
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const link = el("a");
      link.href = url;
      link.download = `review-desk-${review.id}.json`;
      link.click();
      URL.revokeObjectURL(url);
      showToast(`Exported review #${review.id} JSON`);
    } else if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(jsonText);
      showToast(`Copied review #${review.id} JSON to clipboard`);
    }
  } catch (error) {
    showError(error);
  }
}

function renderTopbar(): void {
  const reviewSlot = byId<HTMLElement>("topbar-review");
  const interdiffSlot = byId<HTMLElement>("topbar-interdiff");
  const verdictSlot = byId<HTMLElement>("topbar-verdict");
  const copyBtn = byId<HTMLButtonElement>("copy-feedback");
  if (!reviewSlot || !verdictSlot) return;

  const review = state.review;
  const round = state.round;
  clear(reviewSlot);
  clear(interdiffSlot);
  clear(verdictSlot);

  if (!review || !round || state.page === "welcome" || state.page === "setup") {
    const waiting = state.reviews.filter(item => item.status === "needs_review").length;
    const sub = withText("span", "subtitle", `${waiting} waiting for you`);
    sub.id = "subtitle";
    reviewSlot.append(sub);
    if (copyBtn) copyBtn.hidden = true;
    return;
  }

  const dot = withText("span", `status-dot ${review.status}`, "");
  dot.title = statusLabel(review.status);
  const title = withText("span", "topbar-title", review.title);
  title.title = review.title;

  const repoName = review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot;
  const branchText = round.info.branch ? `${repoName} / ${round.info.branch}` : repoName;

  const roundSelect = el("select", "round-select-quiet");
  roundSelect.setAttribute("aria-label", "Active review round");
  for (const info of review.rounds) {
    const option = withText("option", "", `Round ${info.number}`);
    option.value = String(info.number);
    option.selected = info.number === round.info.number;
    roundSelect.append(option);
  }
  roundSelect.onchange = () => {
    void loadRound(review.id, Number(roundSelect.value), false);
  };

  reviewSlot.append(
    dot,
    title,
    withText("span", "topbar-breadcrumb", branchText),
    roundSelect,
  );

  if (state.interdiff && interdiffSlot) {
    const sw = el("div", "inline-switch");
    const interBtn = withText(
      "button",
      `inline-switch-btn${state.onlySince ? " active" : ""}`,
      `Since R${state.interdiff.earlier}`,
    );
    interBtn.type = "button";
    interBtn.title = "Show only changes since previous round (i)";
    interBtn.onclick = () => {
      if (!state.onlySince) toggleInterdiff();
    };
    const fullBtn = withText(
      "button",
      `inline-switch-btn${!state.onlySince ? " active" : ""}`,
      "Full",
    );
    fullBtn.type = "button";
    fullBtn.title = "Show full diff for this round (i)";
    fullBtn.onclick = () => {
      if (state.onlySince) toggleInterdiff();
    };
    sw.append(interBtn, fullBtn);
    interdiffSlot.append(sw);
  }

  if (copyBtn) {
    copyBtn.hidden = false;
    clear(copyBtn);
    copyBtn.append(text("Copy feedback"));
    const count = round.comments.length;
    if (count > 0) copyBtn.append(withText("span", "count-chip", String(count)));
  }

  const requestBtn = withText("button", "request-button", "Request changes");
  requestBtn.type = "button";
  requestBtn.disabled = writing || !canDecide() || round.comments.length === 0;
  requestBtn.title = round.comments.length === 0
    ? "Add at least one comment before requesting changes"
    : "Send comments back to the agent";
  requestBtn.onclick = () => {
    void submitVerdict("changes_requested");
  };

  const approveBtn = el("button", "approve-button");
  approveBtn.type = "button";
  approveBtn.append(withText("span", "approve-check", "✓"), text("Approve"));
  approveBtn.disabled = writing || !canDecide() || state.onlySince;
  approveBtn.title = state.onlySince
    ? "Switch to Full diff before approving the entire round"
    : "Approve this round";
  approveBtn.onclick = () => {
    void submitVerdict("approved");
  };

  verdictSlot.append(requestBtn, approveBtn);
}

function toggleInterdiff(): void {
  if (!state.interdiff) return;
  if (protectDraft()) return;
  state.onlySince = !state.onlySince;
  const paths = visibleFiles().map(file => file.path);
  if (!paths.includes(state.selectedFile ?? "")) state.selectedFile = paths[0];
  renderTopbar();
  renderDetails();
  renderDiff();
}

function renderWelcome(): void {
  lastRenderedView = "welcome";
  lastRenderedDetailKey = undefined;
  lastRenderedDiffKey = undefined;
  updateLayoutClasses();
  syncRailTabs();
  renderTopbar();
  const root = byId<HTMLElement>("review-pane");
  clear(root);
  byId<HTMLElement>("diff-pane").replaceChildren(
    withText("div", "empty", "Start with a local folder, a sample review, or connect a project"),
  );

  const stage = el("div", "welcome-stage");
  const card = el("div", "welcome-card");
  card.append(
    withText("div", "eyebrow", "Welcome to Review Desk"),
    withText("h1", "", "Your first review, step by step."),
    withText(
      "p",
      "muted",
      "Inspect agent diffs with intraline highlights, anchor inline comments with suggested edits, and copy structured feedback back to any coding agent.",
    ),
  );
  const actions = el("div", "welcome-actions");

  const folderBtn = withText(
    "button",
    "primary-button",
    state.defaultRepo ? "Review current folder" : "Review a local folder",
  );
  folderBtn.type = "button";
  folderBtn.onclick = () => {
    openCaptureModal();
  };

  const tutorial = withText("button", "secondary-button", "Try a sample review");
  tutorial.type = "button";
  tutorial.onclick = () => {
    void startTutorial();
  };

  const setup = withText("button", "ghost-button", "Set up my project");
  setup.type = "button";
  setup.onclick = () => {
    state.page = "setup";
    renderSetup();
  };

  actions.append(folderBtn, tutorial, setup);
  card.append(
    actions,
    withText(
      "p",
      "muted",
      state.defaultRepo
        ? `Detected git repository: ${state.defaultRepo}`
        : "Runs 100% locally. No account, cloud sync, or agent config required.",
    ),
  );
  stage.append(card);
  root.append(stage);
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
    state.railTab = "files";
    state.selectedId = undefined;
    state.selectedRound = undefined;
    state.selectedFile = undefined;
    state.review = undefined;
    state.round = undefined;
    state.interdiff = undefined;
    state.earlierComments = [];
    state.onlySince = false;
    state.draft = { body: "" };
    state.composerOpen = false;
    expandedGeneratedFiles.clear();
    expandedContextGaps.clear();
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
  renderDiff();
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
  else {
    renderDetails();
    renderDiff();
  }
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
    state.composerOpen = false;
    expandedGeneratedFiles.clear();
    expandedContextGaps.clear();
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
    const raw = await invokeRaw<Record<string, unknown>>("setup_preview", {
      path: trimmed,
      agent: state.setupAgent,
      command: "review-desk",
    });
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
  if (applied) {
    showToast("Project setup applied");
    await refresh();
  }
}

function renderSetup(): void {
  lastRenderedView = "setup";
  lastRenderedDetailKey = undefined;
  lastRenderedDiffKey = undefined;
  updateLayoutClasses();
  syncRailTabs();
  renderTopbar();
  const root = byId<HTMLElement>("review-pane");
  clear(root);

  const stage = el("div", "welcome-stage");
  const card = el("div", "welcome-card");
  card.append(
    withText("div", "eyebrow", "Project setup"),
    withText("h1", "", "Connect your coding agent."),
    withText("p", "muted", "Preview the instruction files Review Desk would add to a project."),
  );
  const path = document.createElement("input");
  path.className = "setup-path";
  path.placeholder = "Absolute project path";
  path.value = state.setupPath || state.defaultRepo || "";
  if (!state.setupPath && state.defaultRepo) state.setupPath = state.defaultRepo;
  path.setAttribute("aria-label", "Project path");
  path.oninput = () => {
    state.setupPath = path.value;
  };
  const agent = document.createElement("select");
  agent.setAttribute("aria-label", "Coding agent");
  for (const value of ["codex", "claude", "both"]) {
    const option = withText(
      "option",
      "",
      value === "codex" ? "Codex" : value === "claude" ? "Claude Code" : "Both",
    );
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

  const actions = el("div", "welcome-actions");
  const preview = withText("button", "primary-button", "Preview setup changes");
  preview.type = "button";
  preview.disabled = writing;
  preview.onclick = () => {
    state.setupPath = path.value;
    void previewSetup();
  };
  const back = withText("button", "secondary-button", "Back to inbox");
  back.type = "button";
  back.onclick = () => {
    state.page = "desk";
    lastRenderedView = "none";
    updateLayoutClasses();
    if (!state.reviews.length) renderWelcome();
    else {
      renderTopbar();
      renderDetails();
      renderDiff();
    }
  };
  actions.append(preview, back);

  card.append(withText("label", "muted", "Project folder"), path, agent, actions);
  if (state.setupPlan) {
    card.append(withText("h2", "section-heading", "Changes"));
    for (const step of state.setupPlan.steps) {
      card.append(withText("div", "setup-step", `${step.path}: ${step.detail}`));
    }
    const apply = withText("button", "primary-button", "Apply setup changes");
    apply.type = "button";
    apply.disabled = writing || !state.rawSetupPlan;
    apply.onclick = () => {
      void applySetup();
    };
    card.append(apply);
  }
  stage.append(card);
  root.append(stage);
  byId<HTMLElement>("diff-pane").replaceChildren(withText("div", "empty", "Setup preview"));
}

async function captureLocalFolder(path: string, base?: string, title?: string): Promise<void> {
  const trimmed = path.trim();
  if (writing || !trimmed) return;
  if (protectDraft()) return;
  writing = true;
  ++readGeneration;
  let createdId: number | undefined;
  try {
    const result = await invoke<{ id: number; round: number; files: number }>("capture_folder", {
      path: trimmed,
      base: base?.trim() || null,
      title: title?.trim() || null,
    });
    createdId = result.id;
    state.modal = "none";
    renderModal();
    state.page = "desk";
    state.railTab = "files";
    clearError();
    showToast(`Captured ${result.files} changed file${result.files === 1 ? "" : "s"}`);
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
  }
  if (createdId !== undefined) {
    await refresh();
    await loadReview(createdId, false);
  }
}

/** Render syntax-highlighted code with optional intraline word diff chips. */
function appendHighlightedCode(
  parent: HTMLElement,
  value: string,
  path: string,
  segments?: InlineSegment[],
): void {
  const code = el("code", "");
  const tokens = tokenizeSyntax(value, path);
  const spans = mergeSyntaxAndIntraline(tokens, segments);
  for (const span of spans) {
    if (!span.text) continue;
    if (span.kind === "plain" && !span.changed) {
      code.append(text(span.text));
      continue;
    }
    const classes: string[] = [];
    if (span.kind !== "plain") classes.push(`syntax-${span.kind}`);
    if (span.changed) classes.push("intraline-change");
    const node = el("span", classes.join(" "));
    node.append(text(span.text));
    code.append(node);
  }
  parent.append(code);
}

async function readRevision(): Promise<string | undefined> {
  try {
    const result = await invoke<{ revision?: string }>("revision");
    return typeof result?.revision === "string" ? result.revision : undefined;
  } catch {
    return undefined;
  }
}

async function rememberRevision(): Promise<void> {
  const revision = await readRevision();
  if (revision !== undefined) lastKnownRevision = revision;
}

function blocksDeskRefresh(): boolean {
  return state.page === "setup" || state.page === "tutorial";
}

async function refresh(fromPoll = false): Promise<void> {
  if (state.loading || writing) return;
  if (blocksDeskRefresh()) return;
  let pollRevision: string | undefined;
  if (fromPoll) {
    pollRevision = await readRevision();
    if (pollRevision !== undefined && pollRevision === lastKnownRevision) return;
    if (state.loading || writing) return;
    if (blocksDeskRefresh()) return;
  }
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
      state.composerOpen = false;
      expandedGeneratedFiles.clear();
      expandedContextGaps.clear();
      resetRenderCache();
      selectionCleared = true;
    }
    if (listDataFingerprint() !== lastListFingerprint) renderList();
    if (state.selectedId) {
      if (!backgroundReadInFlight) {
        backgroundReadInFlight = true;
        try {
          await loadReview(state.selectedId, true);
        } finally {
          backgroundReadInFlight = false;
        }
      }
    } else if (!reviews.length) {
      if (lastRenderedView !== "welcome") renderWelcome();
    } else if (selectionCleared || lastRenderedView !== "empty-desk") {
      const wasWelcome = lastRenderedView === "welcome";
      state.railTab = "inbox";
      updateLayoutClasses();
      syncRailTabs();
      renderTopbar();
      renderDetails();
      if (selectionCleared || wasWelcome) renderDiff();
    }
    if (pollRevision !== undefined) lastKnownRevision = pollRevision;
    else await rememberRevision();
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
  state.railTab = "files";
  await loadReview(id, false);
}

async function loadReview(id: number, keepPosition: boolean): Promise<void> {
  if (id !== state.selectedId && protectDraft()) return;
  const generation = ++readGeneration;
  try {
    const review = await invoke<Review>("load_review", reviewArgs({ id }));
    if (generation !== readGeneration) return;
    const previous = id === state.selectedId ? state.selectedRound : undefined;
    const number =
      keepPosition && previous && review.rounds.some(round => round.number === previous)
        ? previous
        : review.rounds.at(-1)?.number;
    if (number) await loadRound(id, number, keepPosition, review);
  } catch (error) {
    if (generation === readGeneration) showError(error);
  }
}

async function loadRound(
  id: number,
  number: number,
  keepPosition: boolean,
  review?: Review,
): Promise<void> {
  const changesContext = () => id !== state.selectedId || number !== state.selectedRound;
  if (changesContext() && protectDraft()) {
    renderDetails();
    return;
  }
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
    if (changesContext() && protectDraft()) {
      renderDetails();
      return;
    }
    const earlierComments = earlier?.comments ?? [];
    const nextOnlySince = interdiff ? state.onlySince : false;
    const nextFiles: Array<RoundFile | InterdiffFile> = nextOnlySince && interdiff ? interdiff.files : round.files;
    const paths = nextFiles.map(file => file.path);
    const nextSelectedFile =
      keepPosition && state.selectedFile && paths.includes(state.selectedFile) ? state.selectedFile : paths[0];
    const nextFingerprint = roundDataFingerprint(freshReview, round, interdiff, earlierComments);
    const unchanged =
      keepPosition &&
      !changesContext() &&
      nextOnlySince === state.onlySince &&
      nextSelectedFile === state.selectedFile &&
      lastRenderedView === "detail" &&
      nextFingerprint === lastRoundFingerprint;
    if (changesContext()) {
      const restored = restoreDraftFromStorage(state.page, id, number);
      state.draft = restored ?? { body: "" };
      state.composerOpen = Boolean(restored?.body);
      expandedGeneratedFiles.clear();
      expandedContextGaps.clear();
      currentHunkIndex = -1;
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
    updateLayoutClasses();
    syncRailTabs();
    renderTopbar();
    if (listDataFingerprint() !== lastListFingerprint) renderList();
    renderDetails();
    renderDiff();
  } catch (error) {
    if (generation === readGeneration) showError(error);
  }
}

function visibleFiles(): Array<RoundFile | InterdiffFile> {
  return state.onlySince && state.interdiff ? state.interdiff.files : state.round?.files ?? [];
}

function activeFile(): RoundFile | undefined {
  return state.round?.files.find(file => file.path === state.selectedFile);
}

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
      const button = withText(
        "button",
        `review-button${review.id === state.selectedId && state.page !== "tutorial" ? " selected" : ""}`,
        "",
      );
      button.type = "button";
      const titleRow = el("div", "review-title-row");
      titleRow.append(
        withText("span", `status-dot ${review.status}`, ""),
        withText("div", "review-title", review.title),
      );
      const children: HTMLElement[] = [
        titleRow,
        withText(
          "div",
          "review-meta",
          `${review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot} · ${review.rounds} round${review.rounds === 1 ? "" : "s"}`,
        ),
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
      activate(button, () => {
        void selectReviewFromSidebar(review.id);
      });
      root.append(button);
    }
  }
  if (!root.childElementCount) root.append(withText("div", "empty", "No reviews yet"));
  const sub = byId<HTMLSpanElement>("subtitle");
  if (sub) {
    sub.textContent = `${state.reviews.filter(review => review.status === "needs_review").length} waiting for you`;
  }
  syncRailTabs();
}

function renderTutorialBanner(review: Review, round: Round): HTMLElement {
  const banner = el("div", "notice tutorial-banner");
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
    advance.onclick = () => {
      void advanceTutorial();
    };
    bannerActions.append(advance);
  }
  const exit = withText("button", "secondary-button", "Exit tutorial");
  exit.type = "button";
  exit.disabled = writing;
  exit.onclick = () => {
    void exitTutorial();
  };
  bannerActions.append(exit);
  banner.append(bannerActions);
  return banner;
}

function renderFileTreeNodes(
  container: HTMLElement,
  nodes: FileTreeNode[],
  depth: number,
  round: Round,
): void {
  for (const node of nodes) {
    if (node.kind === "dir") {
      const collapsed = collapsedDirs.has(node.fullPath);
      const dirBtn = el("button", "tree-dir-btn");
      dirBtn.type = "button";
      if (dirBtn.style) dirBtn.style.paddingLeft = `${6 + depth * 12}px`;
      dirBtn.append(
        withText("span", `tree-chevron${collapsed ? " collapsed" : ""}`, "▾"),
        withText("span", "", node.name),
      );
      dirBtn.onclick = () => {
        if (collapsedDirs.has(node.fullPath)) collapsedDirs.delete(node.fullPath);
        else collapsedDirs.add(node.fullPath);
        renderDetails();
      };
      container.append(dirBtn);
      if (!collapsed && node.children) {
        renderFileTreeNodes(container, node.children, depth + 1, round);
      }
      continue;
    }

    const entry = node.entry;
    if (!entry) continue;
    const selected = entry.path === state.selectedFile;
    const button = el(
      "button",
      `file-button${selected ? " selected" : ""}${entry.viewed ? " viewed-file" : ""}`,
    );
    button.type = "button";
    button.title = entry.path;
    button.setAttribute("aria-label", `${entry.viewed ? "Viewed" : "Unviewed"} ${entry.path}`);
    if (button.style) button.style.paddingLeft = `${8 + depth * 12}px`;
    activate(button, () => {
      if (protectDraft()) return;
      state.selectedFile = entry.path;
      state.draft = { body: "", path: entry.path };
      state.composerOpen = false;
      currentHunkIndex = -1;
      renderDetails();
      renderDiff();
    });

    const badge = changeBadgeLetter(entry.change);
    const metaRight = el("span", "file-meta-right");
    if (entry.added > 0 || entry.removed > 0) {
      const stat = el("span", "file-stat");
      if (entry.added > 0) stat.append(withText("span", "stat-added", `+${entry.added}`));
      if (entry.removed > 0) stat.append(withText("span", "stat-removed", `−${entry.removed}`));
      metaRight.append(stat);
    }
    if (entry.comments > 0) {
      metaRight.append(withText("span", "comment-badge", String(entry.comments)));
    }
    metaRight.append(withText("span", `view-dot${entry.viewed ? " viewed" : ""}`, entry.viewed ? "✓" : "•"));

    button.append(
      withText("span", `change-badge ${badge.cls}`, badge.letter),
      withText("span", "file-name", node.name),
      metaRight,
    );
    container.append(button);
  }
}

function renderDetails(): void {
  const focused =
    document.activeElement instanceof HTMLTextAreaElement && document.activeElement.id === "comment-body"
      ? document.activeElement
      : undefined;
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
  updateLayoutClasses();
  syncRailTabs();
  renderTopbar();

  // ── Files Panel (visible when Files tab active) ──
  const filesPanel = el("div", "rail-section");
  filesPanel.hidden = state.railTab !== "files";

  const totalFiles = round.files.length;
  const viewedCount = round.files.filter(item => item.viewed).length;
  const pct = totalFiles > 0 ? Math.round((viewedCount / totalFiles) * 100) : 0;
  const progressCard = el("div", "progress-card");
  const progressHeader = el("div", "progress-header");
  progressHeader.append(
    withText("span", "progress-label", "Review progress"),
    withText("span", "progress-count", `${viewedCount}/${totalFiles} files viewed`),
  );
  const track = el("div", "progress-track");
  const fill = el("div", `progress-fill${pct === 100 ? " complete" : ""}`);
  if (fill.style) fill.style.width = `${pct}%`;
  track.append(fill);
  progressCard.append(progressHeader, track);
  filesPanel.append(progressCard);

  const filterInput = el("input", "filter-input");
  filterInput.type = "search";
  filterInput.placeholder = "Filter files…";
  filterInput.value = state.fileFilter;
  filterInput.setAttribute("aria-label", "Filter files");
  filterInput.oninput = () => {
    state.fileFilter = filterInput.value;
    renderDetails();
  };
  filesPanel.append(filterInput);

  const query = state.fileFilter.trim().toLowerCase();
  const entries: FileTreeEntry[] = visibleFiles()
    .filter(item => !query || item.path.toLowerCase().includes(query))
    .map(source => {
      const roundFile = round.files.find(item => item.path === source.path);
      const stats = countPatchLines(source.patch);
      const commentCount = round.comments.filter(c => c.path === source.path).length;
      return {
        path: source.path,
        change: "kind" in source ? source.kind : source.change,
        viewed: roundFile?.viewed ?? false,
        added: stats.added,
        removed: stats.removed,
        comments: commentCount,
      };
    });

  const treeContainer = el("div", "file-tree");
  if (entries.length) {
    renderFileTreeNodes(treeContainer, buildFileTree(entries), 0, round);
  } else {
    treeContainer.append(withText("div", "empty", query ? "No matching files" : "No changed files"));
  }
  filesPanel.append(treeContainer);

  const filesFooter = el("div", "review-actions");
  if (filesFooter.style) filesFooter.style.marginTop = "12px";
  if (canComment()) {
    const genBtn = withText("button", "ghost-button full-width", "+ General comment");
    genBtn.type = "button";
    genBtn.onclick = () => {
      targetComment();
    };
    filesFooter.append(genBtn);
  }
  filesPanel.append(filesFooter);
  root.append(filesPanel);

  // ── Brief Panel (visible when Brief tab active) ──
  const briefPanel = el("div", "brief-section");
  briefPanel.hidden = state.railTab !== "brief";

  if (state.page === "tutorial") {
    briefPanel.append(renderTutorialBanner(review, round));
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
      header.append(
        withText(
          "div",
          "notice warning-banner",
          `Captured snapshot ${captured} · working tree is now ${round.currentSnapshotDigest.slice(0, 12)} (differs from reviewed snapshot)`,
        ),
      );
    } else if (round.currentSnapshotDigest) {
      header.append(withText("p", "muted", `Snapshot ${captured} · matches working tree`));
    } else {
      header.append(withText("p", "muted", `Snapshot ${captured}`));
    }
  }
  if (review.rounds.at(-1)?.number !== round.info.number) {
    header.append(
      withText(
        "div",
        "notice",
        `A newer round is available (round ${review.rounds.at(-1)?.number}). Select it when ready.`,
      ),
    );
  }
  briefPanel.append(header);

  if (review.rounds.length > 0) {
    const timelineBlock = el("div");
    timelineBlock.append(withText("h2", "section-heading", "Session timeline"));
    const timeline = el("div", "session-timeline");
    for (const info of review.rounds) {
      const isCurrent = info.number === round.info.number;
      const step = el("button", `timeline-step${isCurrent ? " active" : ""}`);
      step.type = "button";
      step.onclick = () => {
        if (!isCurrent) void loadRound(review.id, info.number, false);
      };
      const node = el("span", "timeline-node");
      const dotCls = info.verdict ? `timeline-dot ${info.verdict}` : "timeline-dot";
      node.append(withText("span", dotCls, ""));
      const body = el("span", "timeline-body");
      const verdictText = info.verdict === "approved"
        ? "Approved"
        : info.verdict === "changes_requested"
          ? "Changes requested"
          : isCurrent
            ? "Active round"
            : "Pending";
      const metaParts = [
        ...(typeof info.fileCount === "number" ? [`${info.fileCount} file${info.fileCount === 1 ? "" : "s"}`] : []),
        ...(info.base ? [`base ${info.base.slice(0, 7)}`] : []),
      ];
      body.append(
        withText("span", "timeline-title", `Round ${info.number} · ${verdictText}`),
        ...(metaParts.length ? [withText("span", "timeline-meta", metaParts.join(" · "))] : []),
      );
      step.append(node, body);
      timeline.append(step);
    }
    timelineBlock.append(timeline);
    briefPanel.append(timelineBlock);
  }

  if (review.request) {
    const block = el("div");
    block.append(withText("h2", "section-heading", "Request"), withText("div", "request", review.request));
    briefPanel.append(block);
  }
  if (review.lookFor.length) {
    const block = el("div");
    block.append(
      withText("h2", "section-heading", "Look for"),
      withText("div", "look-for", review.lookFor.map(item => `• ${item}`).join("\n")),
    );
    briefPanel.append(block);
  }
  if (round.info.summary) {
    const block = el("div");
    block.append(
      withText("h2", "section-heading", `Round ${round.info.number} summary`),
      withText("div", "summary", round.info.summary),
    );
    briefPanel.append(block);
  }

  const attention = round.attention ?? [];
  if (attention.length) {
    const block = el("div");
    block.append(withText("h2", "section-heading", "Attention (advisory)"));
    for (const signal of attention) {
      const card = el("div", "brief-card");
      const label = el("div", "brief-card-header");
      label.append(
        withText("span", `signal-badge ${signal.level}`, signal.level.toUpperCase()),
        withText("span", "", signal.title),
      );
      card.append(label, withText("div", "muted", signal.detail));
      block.append(card);
    }
    briefPanel.append(block);
  }

  const evidence = round.evidence ?? [];
  if (evidence.length) {
    const block = el("div");
    block.append(withText("h2", "section-heading", `Checks (${evidence.length})`));
    for (const item of evidence) {
      const card = el("div", "brief-card");
      const label = el("div", "brief-card-header");
      label.append(
        text(`${item.check} · ${item.provider} · ${item.result}`),
        withText("span", `verified-badge ${item.verified ? "yes" : "no"}`, item.verified ? "Verified" : "Unverified"),
      );
      const meta = [
        item.provenance.replaceAll("_", " "),
        ...(item.runId ? [`run ${item.runId}`] : []),
        `snapshot ${item.digest.slice(0, 12)}`,
        ...(item.stale ? ["stale"] : []),
      ].join(" · ");
      card.append(label, withText("div", "muted", meta));
      block.append(card);
    }
    briefPanel.append(block);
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
  select.onchange = () => {
    void loadRound(review.id, Number(select.value), false);
  };
  controls.append(select);
  const refreshButton = withText("button", "secondary-button", "Refresh round");
  refreshButton.type = "button";
  refreshButton.onclick = () => {
    void loadRound(review.id, round.info.number, true);
  };
  controls.append(refreshButton);
  if (state.interdiff) {
    const label = el("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = state.onlySince;
    checkbox.onchange = () => {
      if (protectDraft()) {
        checkbox.checked = state.onlySince;
        return;
      }
      state.onlySince = checkbox.checked;
      const paths = visibleFiles().map(file => file.path);
      if (!paths.includes(state.selectedFile ?? "")) state.selectedFile = paths[0];
      renderTopbar();
      renderDetails();
      renderDiff();
    };
    label.append(checkbox, text(` Changes since round ${state.interdiff.earlier}`));
    controls.append(label);
  }
  briefPanel.append(controls);

  const actions = el("div", "review-actions");
  const approve = withText("button", "approve-button", "Approve");
  approve.type = "button";
  approve.disabled = writing || !canDecide() || state.onlySince;
  approve.onclick = () => {
    void submitVerdict("approved");
  };
  const request = withText("button", "request-button", "Request changes");
  request.type = "button";
  request.disabled = writing || !canDecide() || round.comments.length === 0;
  request.onclick = () => {
    void submitVerdict("changes_requested");
  };
  const exportBtn = withText("button", "secondary-button", "Export JSON");
  exportBtn.type = "button";
  exportBtn.disabled = writing;
  exportBtn.onclick = () => {
    void exportReviewJson();
  };
  actions.append(approve, request, exportBtn);

  if (review.status !== "closed") {
    const close = withText("button", "secondary-button", "Close review");
    close.type = "button";
    close.disabled = writing;
    close.onclick = () => {
      void closeReview();
    };
    actions.append(close);
  }
  if (state.page !== "tutorial") {
    const remove = withText("button", "request-button", "Delete review");
    remove.type = "button";
    remove.disabled = writing;
    remove.onclick = () => {
      void deleteReview();
    };
    actions.append(remove);
  }
  briefPanel.append(actions);

  if (state.onlySince) {
    briefPanel.append(
      withText(
        "p",
        "muted",
        "Approval applies to the entire round. Turn off Changes since round to inspect the full diff before approving. You can still request changes from this comparison.",
      ),
    );
  }

  const generalComments = round.comments.filter(item => !item.line);
  if (generalComments.length) {
    briefPanel.append(withText("h2", "section-heading", `General comments (${generalComments.length})`));
    for (const comment of generalComments) {
      appendComment(briefPanel, comment, true);
    }
  }

  // Render the composer in Brief when targeting general/file-level comments or when not anchored inline.
  if (!state.draft.line || !state.composerOpen) {
    renderCommentForm(briefPanel, false);
  } else {
    // Still surface the active anchor label in Brief for quick reference.
    briefPanel.append(withText("p", "muted", `Comment on ${targetLabel()}`));
  }

  root.append(briefPanel);

  if (sameDetail) root.scrollTop = savedScrollTop;
  if (selection) {
    const input = byId<HTMLTextAreaElement>("comment-body");
    if (input) {
      input.focus();
      input.setSelectionRange(selection[0], selection[1]);
    }
  }
}

function renderCommentForm(root: HTMLElement, inline: boolean): void {
  const form = el("form", "comment-form");
  const header = el("div", "composer-header");
  header.append(withText("span", "composer-target", `Comment on ${targetLabel()}`));
  if (inline && state.draft.line !== undefined) {
    header.append(withText("span", "composer-hint", "Shift+click another line to select a range"));
  }
  form.append(header);

  const input = document.createElement("textarea");
  input.id = "comment-body";
  input.disabled = writing;
  input.rows = inline ? 3 : 4;
  input.placeholder = inline
    ? "Write feedback… (⌘/Ctrl+Enter to post, Esc to keep draft)"
    : "Leave a general review comment…";
  input.value = state.draft.body;
  input.setAttribute("aria-label", "Comment text");
  input.oninput = () => {
    state.draft.body = input.value;
    persistDraftToStorage();
  };
  form.append(input);

  const footer = el("div", "composer-footer");
  const leftActions = el("div", "composer-actions");
  if (state.draft.path && state.draft.line !== undefined) {
    const suggestBtn = withText("button", "ghost-button", "± Suggestion");
    suggestBtn.type = "button";
    suggestBtn.disabled = writing;
    suggestBtn.title = "Insert a code suggestion block prefilled with the selected lines";
    suggestBtn.onclick = () => {
      insertSuggestionIntoDraft();
    };
    leftActions.append(suggestBtn);
  }
  if (!inline) {
    const general = withText("button", "secondary-button", "General comment");
    general.type = "button";
    general.onclick = () => {
      targetComment();
    };
    leftActions.append(general);
  }

  const rightActions = el("div", "composer-actions");
  const clearButton = withText("button", "secondary-button", inline ? "Cancel" : "Clear");
  clearButton.type = "button";
  clearButton.onclick = () => {
    if (writing) return;
    state.draft = { body: "" };
    state.composerOpen = false;
    persistDraftToStorage();
    renderDetails();
    renderDiff();
  };
  const submit = withText("button", "primary-button", "Add comment");
  submit.type = "submit";
  submit.disabled = writing;
  rightActions.append(clearButton, submit);

  footer.append(leftActions, rightActions);
  form.append(footer);
  form.onsubmit = event => {
    event.preventDefault();
    void submitComment();
  };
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
    await invoke(
      "add_comment",
      reviewArgs({
        id: review.id,
        round: round.info.number,
        path: state.draft.path,
        line: state.draft.line,
        end_line: state.draft.endLine,
        side: state.draft.side,
        body,
      }),
    );
    state.draft = { body: "" };
    state.composerOpen = false;
    persistDraftToStorage();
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
  if (
    writing ||
    !review ||
    !round ||
    !canDecide() ||
    (verdict === "changes_requested" && round.comments.length === 0) ||
    protectDraft()
  ) {
    return;
  }
  if (verdict === "approved" && state.onlySince) {
    showError("Switch to the full diff before approving the entire round.");
    return;
  }
  writing = true;
  ++readGeneration;
  renderTopbar();
  renderDetails();
  try {
    await invoke("set_verdict", reviewArgs({ id: review.id, round: round.info.number, verdict }));
    await loadReview(review.id, true);
    const summary = state.reviews.find(item => item.id === review.id);
    if (summary && state.review && state.page !== "tutorial") {
      summary.status = state.review.status;
      renderList();
    }
    showToast(verdict === "approved" ? "Round approved" : "Changes requested");
  } catch (error) {
    showError(error);
  } finally {
    writing = false;
    renderTopbar();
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
    state.composerOpen = false;
    expandedGeneratedFiles.clear();
    expandedContextGaps.clear();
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
      renderTopbar();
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
    await invoke(
      "set_viewed",
      reviewArgs({ id: review.id, round: round.info.number, path: file.path, viewed: !file.viewed }),
    );
    await loadRound(review.id, round.info.number, true);
    const summary = state.reviews.find(item => item.id === review.id);
    if (
      summary &&
      state.review &&
      state.round &&
      state.page !== "tutorial" &&
      state.review.rounds.at(-1)?.number === state.round.info.number
    ) {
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

function stepHunk(direction: number): void {
  const root = byId<HTMLElement>("diff-pane");
  if (!root || typeof root.querySelectorAll !== "function") return;
  const hunks = Array.from(root.querySelectorAll<HTMLElement>(".hunk, .side-hunk"));
  if (!hunks.length) return;
  currentHunkIndex =
    currentHunkIndex < 0
      ? direction > 0
        ? 0
        : hunks.length - 1
      : (currentHunkIndex + direction + hunks.length) % hunks.length;
  hunks[currentHunkIndex].scrollIntoView?.({ block: "center" });
  const label = document.querySelector<HTMLElement>("#hunk-counter");
  if (label) label.textContent = `Hunk ${currentHunkIndex + 1}/${hunks.length}`;
}

function renderDiff(): void {
  const root = byId<HTMLElement>("diff-pane");
  const round = state.round;
  const path = state.selectedFile;
  const collapsed = !!path && isGeneratedOrLockfile(path) && !expandedGeneratedFiles.has(path);
  const diffKey =
    round && path
      ? `${state.page}:${state.selectedId ?? ""}:${round.info.number}:${path}:${state.onlySince}:${collapsed}:${state.diffMode}`
      : undefined;
  const sameDiff = diffKey !== undefined && diffKey === lastRenderedDiffKey;
  const savedScrollTop = sameDiff && typeof root.scrollTop === "number" ? root.scrollTop : 0;
  clear(root);

  if (!round || !path) {
    lastRenderedDiffKey = undefined;
    root.append(withText("div", "empty", "Select a file"));
    return;
  }

  const source = state.onlySince
    ? state.interdiff?.files.find(file => file.path === path)
    : round.files.find(file => file.path === path);
  if (!source) {
    lastRenderedDiffKey = undefined;
    return;
  }

  if (state.page === "tutorial" && state.review) {
    root.append(renderTutorialBanner(state.review, round));
  }

  const header = el("header", "diff-header");
  const titleWrap = el("div", "diff-file-title");
  const stats = countPatchLines(source.patch);
  const parts = path.split("/");
  const fileName = parts.pop() ?? path;
  const dirPrefix = parts.length ? `${parts.join("/")}/` : "";
  const h2 = el("h2");
  if (dirPrefix) h2.append(withText("span", "diff-file-dir", dirPrefix));
  h2.append(text(fileName));
  titleWrap.append(h2);
  if (stats.added > 0 || stats.removed > 0) {
    const statBadge = el("span", "file-stat");
    if (stats.added > 0) statBadge.append(withText("span", "stat-added", `+${stats.added}`));
    if (stats.removed > 0) statBadge.append(withText("span", "stat-removed", `−${stats.removed}`));
    titleWrap.append(statBadge);
  }
  const copy = withText("button", "ghost-button", "Copy path");
  copy.type = "button";
  copy.onclick = () => {
    void navigator.clipboard?.writeText(path);
    showToast(`Copied ${path}`);
  };
  titleWrap.append(copy);
  header.append(titleWrap);

  const controls = el("div", "diff-toolbar-controls");

  // Search box
  const searchBox = el("div", "diff-search-box");
  const search = el("input");
  search.id = "diff-search";
  search.type = "search";
  search.placeholder = "Search diff";
  search.setAttribute("aria-label", "Search diff");
  const count = withText("span", "search-count", "");
  let matchIndex = -1;
  const matches = (): HTMLElement[] =>
    Array.from(root.querySelectorAll<HTMLElement>(".diff-row:not(.hunk), .side-line")).filter(
      node =>
        search.value.length > 0 &&
        (node.textContent ?? "").toLocaleLowerCase().includes(search.value.toLocaleLowerCase()),
    );
  const jumpMatch = (direction: number): void => {
    const rows = matches();
    if (!rows.length) {
      count.textContent = "0";
      return;
    }
    matchIndex =
      matchIndex < 0 ? (direction > 0 ? 0 : rows.length - 1) : (matchIndex + direction + rows.length) % rows.length;
    rows[matchIndex].scrollIntoView?.({ block: "center" });
    count.textContent = `${matchIndex + 1}/${rows.length}`;
  };
  search.oninput = () => {
    matchIndex = -1;
    for (const row of Array.from(root.querySelectorAll<HTMLElement>(".diff-row, .side-line"))) {
      row.style.outline = "";
    }
    const rows = matches();
    for (const row of rows) row.style.outline = "2px solid var(--search-active)";
    count.textContent = search.value ? `${rows.length}` : "";
  };
  search.onkeydown = event => {
    if (event.key === "Enter") {
      event.preventDefault();
      jumpMatch(event.shiftKey ? -1 : 1);
    }
    if (event.key === "Escape") {
      search.value = "";
      search.oninput?.(event as unknown as Event);
      search.blur();
    }
  };
  const prevMatchBtn = withText("button", "step-btn", "‹");
  prevMatchBtn.type = "button";
  prevMatchBtn.title = "Previous match";
  prevMatchBtn.setAttribute("aria-label", "Previous match");
  prevMatchBtn.onclick = () => jumpMatch(-1);
  const nextMatchBtn = withText("button", "step-btn", "›");
  nextMatchBtn.type = "button";
  nextMatchBtn.title = "Next match";
  nextMatchBtn.setAttribute("aria-label", "Next match");
  nextMatchBtn.onclick = () => jumpMatch(1);
  searchBox.append(search, count, prevMatchBtn, nextMatchBtn);
  controls.append(searchBox);

  // Hunk stepper
  const hunkCount = source.patch ? parsePatch(source.patch).filter(r => r.kind === "hunk").length : 0;
  const hunkStepper = el("div", "hunk-stepper");
  const prevHunk = withText("button", "step-btn", "Previous hunk");
  prevHunk.type = "button";
  prevHunk.title = "Previous hunk (p)";
  prevHunk.onclick = () => stepHunk(-1);
  const hunkLabel = withText("span", "hunk-stepper-label", hunkCount ? `${hunkCount} hunk${hunkCount === 1 ? "" : "s"}` : "0 hunks");
  hunkLabel.id = "hunk-counter";
  const nextHunk = withText("button", "step-btn", "Next hunk");
  nextHunk.type = "button";
  nextHunk.title = "Next hunk (n)";
  nextHunk.onclick = () => stepHunk(1);
  hunkStepper.append(prevHunk, hunkLabel, nextHunk);
  controls.append(hunkStepper);

  // Unified / Split segmented toggle
  const modes = el("div", "segmented");
  for (const mode of ["unified", "side-by-side"] as const) {
    const button = withText(
      "button",
      `secondary-button${state.diffMode === mode ? " selected" : ""}`,
      mode === "unified" ? "Unified" : "Split",
    );
    button.type = "button";
    button.setAttribute("aria-pressed", String(state.diffMode === mode));
    button.onclick = () => {
      state.diffMode = mode;
      safeStorageSet("review-desk-diff-mode", mode);
      renderDiff();
    };
    modes.append(button);
  }
  controls.append(modes);

  const file = activeFile();
  if (file) {
    const viewed = withText(
      "button",
      file.viewed ? "approve-button" : "secondary-button",
      file.viewed ? "✓ Viewed" : "Mark viewed",
    );
    viewed.type = "button";
    viewed.title = "Toggle viewed (v)";
    viewed.disabled = writing;
    viewed.onclick = () => {
      void toggleViewed(file);
    };
    controls.append(viewed);
  }

  header.append(controls);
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
      renderSideBySide(root, source.patch, comments, file);
    } else {
      renderPatch(root, source.patch, comments, file);
    }
  } else {
    root.append(withText("div", "empty", "No textual changes. File metadata or path may have changed."));
  }

  lastRenderedDiffKey = diffKey;
  if (sameDiff) root.scrollTop = savedScrollTop;
}

function renderPatch(root: HTMLElement, patch: string, comments: Comment[], file?: RoundFile): void {
  const container = el("div", "patch");
  if (state.onlySince) {
    const earlier = state.earlierComments.filter(item => item.path === state.selectedFile || !item.path);
    if (earlier.length) {
      const thread = el("div", "inline-thread");
      for (const comment of earlier) {
        appendComment(thread, comment, false, file, true);
      }
      container.append(thread);
    }
  }

  const canExpand = !state.onlySince && (file?.after != null || file?.before != null);
  const items = buildExpandedDiff(
    patch,
    canExpand ? file?.before : null,
    canExpand ? file?.after : null,
    expandedContextGaps,
  );

  for (const item of items) {
    if (item.kind === "gap") {
      const gap = item.gap;
      const step = Math.min(20, gap.count);
      const expander = withText(
        "button",
        "context-expander",
        `↕ Show ${step} more line${step === 1 ? "" : "s"} (${gap.count} hidden)`,
      );
      expander.type = "button";
      expander.onclick = () => {
        expandedContextGaps.set(gap.id, (expandedContextGaps.get(gap.id) ?? 0) + 20);
        renderDiff();
      };
      container.append(expander);
      continue;
    }

    const row = item.row;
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
      withText("span", "gutter-plus", "+"),
      withText("span", "line", row.oldLine ? String(row.oldLine) : ""),
      withText("span", "line", row.newLine ? String(row.newLine) : ""),
      withText("span", "diff-marker", row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " "),
    );
    appendHighlightedCode(node, row.text, state.selectedFile ?? "", item.segments);
    activate(node, event => {
      if (state.onlySince && row.kind === "removed") {
        showError("Comments on earlier-round lines must be added in the full diff.");
        return;
      }
      targetComment(state.selectedFile, target.line, target.side, Boolean(event?.shiftKey));
    });
    container.append(node);

    const matched = comments.filter(comment => matchesUnifiedComment(row, comment));
    const showComposerHere = isDraftAnchoredAtRow(row);
    if (matched.length || showComposerHere) {
      const thread = el("div", "inline-thread");
      for (const comment of matched) {
        appendComment(thread, comment, true, file, false);
      }
      if (showComposerHere) {
        renderCommentForm(thread, true);
      }
      container.append(thread);
    }
  }
  root.append(container);
}

function commentable(row?: DiffRow): boolean {
  return isCommentableDiffRow(row);
}

function renderSideBySide(root: HTMLElement, patch: string, comments: Comment[], file?: RoundFile): void {
  const container = el("div", "side-by-side");
  const labels = el("div", "side-labels");
  labels.append(
    withText("span", "side-label", state.onlySince ? `Round ${state.interdiff?.earlier ?? 1}` : "Base"),
    withText("span", "side-label", state.onlySince ? `Round ${state.selectedRound ?? 1}` : "Current"),
  );
  container.append(labels);
  if (state.onlySince) {
    const earlier = state.earlierComments.filter(item => item.path === state.selectedFile || !item.path);
    if (earlier.length) {
      const thread = el("div", "inline-thread");
      for (const comment of earlier) {
        appendComment(thread, comment, false, file, true);
      }
      container.append(thread);
    }
  }

  for (const row of toSideBySide(parsePatch(patch))) {
    if (row.kind === "hunk") {
      container.append(withText("div", "side-hunk", row.left?.text ?? ""));
      continue;
    }
    let leftSegments: InlineSegment[] | undefined;
    let rightSegments: InlineSegment[] | undefined;
    if (row.left?.kind === "removed" && row.right?.kind === "added") {
      const diff = computeIntralineDiff(row.left.text, row.right.text);
      leftSegments = diff.oldSegments;
      rightSegments = diff.newSegments;
    }
    const pair = el("div", "side-pair");
    pair.append(
      renderSideCell(row.left, "left", comments, file, leftSegments),
      renderSideCell(row.right, "right", comments, file, rightSegments),
    );
    container.append(pair);
  }
  root.append(container);
}

function renderSideCell(
  row: DiffRow | undefined,
  column: SideColumn,
  comments: Comment[],
  file?: RoundFile,
  segments?: InlineSegment[],
): HTMLElement {
  const cell = el("div", `side-cell${row ? ` ${row.kind}` : " placeholder"}`);
  if (!row || !commentable(row)) return cell;
  const target = sideCellTarget(row, column);
  const inRange = isLineInDraftRange(state.selectedFile, target.line, target.side);
  const button = withText("button", `side-line${inRange ? " in-range" : ""}`, "");
  button.type = "button";
  if (button.style && inRange) {
    button.style.background = "var(--accent-soft)";
    button.style.boxShadow = "inset 3px 0 0 var(--accent)";
  }
  button.title = sideCellTooltip(row, column);
  const lineNumber = column === "left" ? row.oldLine : row.newLine;
  const marker = column === "left" ? (row.kind === "removed" ? "-" : " ") : row.kind === "added" ? "+" : " ";
  button.append(
    withText("span", "gutter-plus", "+"),
    withText("span", "line", lineNumber ? String(lineNumber) : ""),
    withText("span", "diff-marker", marker),
  );
  appendHighlightedCode(button, row.text, state.selectedFile ?? "", segments);
  activate(button, event => {
    if (state.onlySince && column === "left") {
      showError("Comments on earlier-round lines must be added in the full diff.");
      return;
    }
    targetComment(state.selectedFile, target.line, target.side, Boolean(event?.shiftKey));
  });
  cell.append(button);

  const matched = comments.filter(item => matchesSideComment(row, column, item));
  const showComposerHere = isDraftAnchoredAtRow(row, column === "left" ? "old" : "new");
  if (matched.length || showComposerHere) {
    const thread = el("div", "inline-thread");
    for (const comment of matched) {
      appendComment(thread, comment, true, file, false);
    }
    if (showComposerHere) {
      renderCommentForm(thread, true);
    }
    cell.append(thread);
  }
  return cell;
}

function appendCommentProse(container: HTMLElement, value: string): void {
  const inlineCode = /`([^`\n]+)`/g;
  let last = 0;
  for (const match of value.matchAll(inlineCode)) {
    const start = match.index ?? 0;
    if (start > last) container.append(text(value.slice(last, start)));
    container.append(withText("code", "inline-code", match[1]));
    last = start + match[0].length;
  }
  if (last < value.length) container.append(text(value.slice(last)));
}

function appendComment(
  root: HTMLElement,
  comment: Comment,
  allowDelete: boolean,
  file?: RoundFile,
  isEarlier = false,
): void {
  const card = el("article", `comment${isEarlier ? " earlier-comment" : ""}`);
  const label = el("div", "comment-label");
  const anchorText = isEarlier
    ? `Round ${state.interdiff?.earlier ?? 1} · ${formatCommentRange(comment.path, comment.line, comment.endLine, comment.side)}`
    : formatCommentRange(comment.path, comment.line, comment.endLine, comment.side);
  label.append(withText("span", "comment-anchor-pill", anchorText));
  if (allowDelete && !state.round?.info.verdict) {
    const remove = withText("button", "comment-delete", "Delete");
    remove.type = "button";
    remove.disabled = writing;
    remove.onclick = () => {
      void deleteComment(comment);
    };
    label.append(remove);
  }
  card.append(label);

  const parts = parseCommentBody(comment.body);
  for (const part of parts) {
    if (part.kind === "text") {
      const bodyEl = el("div", "comment-body");
      appendCommentProse(bodyEl, part.text);
      card.append(bodyEl);
    } else {
      const suggestionCard = el("div", "suggestion-card");
      suggestionCard.append(withText("div", "suggestion-header", "Suggested change"));
      const pre = el("pre", "suggestion-diff");
      const origText = extractSourceLines(file, comment.line, comment.endLine, comment.side);
      if (origText) {
        for (const origLine of origText.split("\n")) {
          pre.append(withText("span", "suggestion-line removed", `- ${origLine}`));
        }
      }
      for (const nextLine of part.code.split("\n")) {
        pre.append(withText("span", "suggestion-line added", `+ ${nextLine}`));
      }
      suggestionCard.append(pre);
      card.append(suggestionCard);
    }
  }
  root.append(card);
}

// ── Modals: ⌘K Command Palette, Review a Folder, Shortcuts ───────────
interface PaletteEntry {
  kind: string;
  label: string;
  meta?: string;
  run: () => void;
}

function buildPaletteEntries(): PaletteEntry[] {
  const entries: PaletteEntry[] = [];
  for (const file of visibleFiles()) {
    entries.push({
      kind: "File",
      label: file.path,
      meta: "kind" in file ? file.kind : file.change,
      run: () => {
        if (protectDraft()) return;
        state.selectedFile = file.path;
        state.modal = "none";
        renderModal();
        renderDetails();
        renderDiff();
      },
    });
  }
  for (const review of state.reviews) {
    entries.push({
      kind: "Session",
      label: review.title,
      meta: statusLabel(review.status),
      run: () => {
        state.modal = "none";
        renderModal();
        void selectReviewFromSidebar(review.id);
      },
    });
  }
  entries.push(
    {
      kind: "Action",
      label: state.theme === "dark" ? "Switch to Warm Stone Light theme" : "Switch to Obsidian Dark theme",
      meta: "Theme",
      run: () => {
        state.modal = "none";
        renderModal();
        toggleTheme();
      },
    },
    {
      kind: "Action",
      label: state.diffMode === "unified" ? "Switch diff to Split (side-by-side)" : "Switch diff to Unified",
      meta: "u",
      run: () => {
        state.modal = "none";
        renderModal();
        state.diffMode = state.diffMode === "unified" ? "side-by-side" : "unified";
        safeStorageSet("review-desk-diff-mode", state.diffMode);
        renderDiff();
      },
    },
    {
      kind: "Action",
      label: "Copy structured feedback prompt",
      meta: "c",
      run: () => {
        state.modal = "none";
        renderModal();
        void copyFeedbackPrompt();
      },
    },
    {
      kind: "Action",
      label: "Review a local folder (instant snapshot)",
      meta: "Local",
      run: () => {
        openCaptureModal();
      },
    },
    {
      kind: "Action",
      label: "Try sample review (tutorial)",
      meta: "Demo",
      run: () => {
        state.modal = "none";
        renderModal();
        if (!protectDraft()) void startTutorial();
      },
    },
    {
      kind: "Action",
      label: "Set up project for coding agent",
      meta: "Setup",
      run: () => {
        state.modal = "none";
        renderModal();
        if (protectDraft()) return;
        state.page = "setup";
        renderSetup();
      },
    },
    {
      kind: "Action",
      label: state.railCollapsed ? "Show sidebar" : "Hide sidebar (focus mode)",
      meta: "[",
      run: () => {
        state.modal = "none";
        renderModal();
        state.railCollapsed = !state.railCollapsed;
        updateLayoutClasses();
      },
    },
    {
      kind: "Action",
      label: "Show keyboard shortcuts",
      meta: "?",
      run: () => {
        state.modal = "shortcuts";
        renderModal();
      },
    },
  );
  if (state.interdiff) {
    entries.push({
      kind: "Action",
      label: state.onlySince
        ? "Show full diff for this round"
        : `Show changes since round ${state.interdiff.earlier}`,
      meta: "i",
      run: () => {
        state.modal = "none";
        renderModal();
        toggleInterdiff();
      },
    });
  }
  const currentFile = activeFile();
  if (currentFile) {
    entries.push({
      kind: "Action",
      label: currentFile.viewed ? "Mark current file unviewed" : "Mark current file viewed",
      meta: "v",
      run: () => {
        state.modal = "none";
        renderModal();
        void toggleViewed(currentFile);
      },
    });
  }
  return entries;
}

function openPalette(): void {
  state.modal = "palette";
  state.paletteQuery = "";
  state.paletteIndex = 0;
  renderModal();
  byId<HTMLInputElement>("palette-input")?.focus();
}

function openCaptureModal(): void {
  state.modal = "capture";
  if (!state.capturePath && state.defaultRepo) state.capturePath = state.defaultRepo;
  if (!state.captureBase && state.defaultBase) state.captureBase = state.defaultBase;
  renderModal();
  byId<HTMLInputElement>("capture-path")?.focus();
}

function renderModal(): void {
  const backdrop = byId<HTMLElement>("modal-backdrop");
  if (!backdrop) return;
  if (state.modal === "none") {
    backdrop.hidden = true;
    clear(backdrop);
    return;
  }
  backdrop.hidden = false;
  clear(backdrop);
  const card = el("div", "modal-card");
  card.onclick = event => event.stopPropagation();

  if (state.modal === "palette") {
    const inputWrap = el("div", "palette-input-wrap");
    const input = el("input", "palette-input");
    input.id = "palette-input";
    input.placeholder = "Jump to file, switch review, or run command…";
    input.value = state.paletteQuery;
    input.setAttribute("aria-label", "Command palette search");
    const list = el("div", "palette-list");

    const renderMatches = (): PaletteEntry[] => {
      clear(list);
      const q = state.paletteQuery.trim().toLowerCase();
      const all = buildPaletteEntries().filter(
        item =>
          !q ||
          item.label.toLowerCase().includes(q) ||
          item.kind.toLowerCase().includes(q) ||
          (item.meta ?? "").toLowerCase().includes(q),
      );
      if (state.paletteIndex >= all.length) state.paletteIndex = 0;
      for (const [idx, item] of all.entries()) {
        const btn = el("button", `palette-item${idx === state.paletteIndex ? " active" : ""}`);
        btn.type = "button";
        const left = el("div", "palette-item-left");
        left.append(withText("span", "palette-kind", item.kind), withText("span", "palette-label", item.label));
        btn.append(left);
        if (item.meta) btn.append(withText("span", "palette-meta", item.meta));
        btn.onclick = () => item.run();
        list.append(btn);
      }
      if (!all.length) list.append(withText("div", "empty", "No matching commands or files"));
      return all;
    };

    let currentMatches = renderMatches();
    input.oninput = () => {
      state.paletteQuery = input.value;
      state.paletteIndex = 0;
      currentMatches = renderMatches();
    };
    input.onkeydown = event => {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        state.paletteIndex = (state.paletteIndex + 1) % Math.max(currentMatches.length, 1);
        currentMatches = renderMatches();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        state.paletteIndex =
          (state.paletteIndex - 1 + Math.max(currentMatches.length, 1)) % Math.max(currentMatches.length, 1);
        currentMatches = renderMatches();
      } else if (event.key === "Enter" && currentMatches[state.paletteIndex]) {
        event.preventDefault();
        currentMatches[state.paletteIndex].run();
      } else if (event.key === "Escape") {
        event.preventDefault();
        state.modal = "none";
        renderModal();
      }
    };

    inputWrap.append(input, withText("kbd", "", "ESC"));
    card.append(inputWrap, list);
  } else if (state.modal === "capture") {
    const header = el("div", "modal-header");
    header.append(withText("h2", "", "Review a local folder"));
    const closeBtn = withText("button", "icon-button", "×");
    closeBtn.type = "button";
    closeBtn.onclick = () => {
      state.modal = "none";
      renderModal();
    };
    header.append(closeBtn);
    const body = el("form", "modal-body");
    body.append(
      withText(
        "p",
        "muted",
        "Capture uncommitted changes (or diff against a base branch) directly from any Git repository — no CLAUDE.md or agent setup required.",
      ),
    );
    const pathInput = el("input", "modal-input");
    pathInput.id = "capture-path";
    pathInput.placeholder = "/path/to/git/repository";
    pathInput.value = state.capturePath;
    pathInput.oninput = () => {
      state.capturePath = pathInput.value;
    };
    const baseInput = el("input", "modal-input");
    baseInput.placeholder = "Optional base commit or branch (default: HEAD)";
    baseInput.value = state.captureBase;
    baseInput.oninput = () => {
      state.captureBase = baseInput.value;
    };
    const titleInput = el("input", "modal-input");
    titleInput.placeholder = "Optional review title";
    titleInput.value = state.captureTitle;
    titleInput.oninput = () => {
      state.captureTitle = titleInput.value;
    };
    const submitRow = el("div", "welcome-actions");
    const submit = withText("button", "primary-button", "Capture working tree");
    submit.type = "submit";
    submit.disabled = writing;
    const cancel = withText("button", "secondary-button", "Cancel");
    cancel.type = "button";
    cancel.onclick = () => {
      state.modal = "none";
      renderModal();
    };
    submitRow.append(submit, cancel);
    body.append(
      withText("label", "muted", "Repository folder"),
      pathInput,
      withText("label", "muted", "Base revision (optional)"),
      baseInput,
      withText("label", "muted", "Title (optional)"),
      titleInput,
      submitRow,
    );
    body.onsubmit = event => {
      event.preventDefault();
      void captureLocalFolder(state.capturePath, state.captureBase, state.captureTitle);
    };
    card.append(header, body);
  } else if (state.modal === "shortcuts") {
    const header = el("div", "modal-header");
    header.append(withText("h2", "", "Keyboard shortcuts"));
    const closeBtn = withText("button", "icon-button", "×");
    closeBtn.type = "button";
    closeBtn.onclick = () => {
      state.modal = "none";
      renderModal();
    };
    header.append(closeBtn);
    const body = el("div", "modal-body");
    const grid = el("div", "shortcuts-grid");
    const pairs: Array<[string, string]> = [
      ["Command palette", "⌘K / Ctrl+K"],
      ["Next / prev file", "j / k or ↓ / ↑"],
      ["Next / prev hunk", "n / p"],
      ["Mark file viewed", "v"],
      ["Toggle interdiff", "i"],
      ["Unified / Split", "u"],
      ["Copy feedback prompt", "c"],
      ["Find in diff", "/ or ⌘F"],
      ["Toggle sidebar", "["],
      ["Refresh", "r"],
      ["Submit comment", "⌘Enter / Ctrl+Enter"],
      ["Keep draft & blur", "Esc"],
    ];
    for (const [desc, keys] of pairs) {
      const row = el("div", "shortcut-row");
      row.append(withText("span", "muted", desc), withText("kbd", "", keys));
      grid.append(row);
    }
    body.append(grid);
    card.append(header, body);
  }

  backdrop.append(card);
}

function manualRefresh(): void {
  if (state.page === "tutorial") {
    if (state.selectedId) void loadReview(state.selectedId, true);
    return;
  }
  if (state.page === "setup") return;
  void refresh();
}

function selectAdjacentFile(delta: number): void {
  const files = visibleFiles();
  if (!files.length) return;
  const index = files.findIndex(file => file.path === state.selectedFile);
  const next = index < 0 ? 0 : index + delta;
  if (files[next]) {
    if (protectDraft()) return;
    state.selectedFile = files[next].path;
    state.composerOpen = false;
    currentHunkIndex = -1;
    renderDetails();
    renderDiff();
  }
}

async function bootstrap(): Promise<void> {
  applyTheme();
  syncRailTabs();
  let initialReviewId = typeof window !== "undefined" ? parseReviewIdFromLocation(window.location) : undefined;
  if (!window.__TAURI__?.core && typeof fetch === "function") {
    try {
      const ctx = await invoke<UiContext>("ui_context");
      if (ctx.defaultRepo) {
        state.defaultRepo = ctx.defaultRepo;
        state.capturePath = ctx.defaultRepo;
        state.setupPath = ctx.defaultRepo;
      }
      if (ctx.defaultBase) {
        state.defaultBase = ctx.defaultBase;
        state.captureBase = ctx.defaultBase;
      }
      if (initialReviewId === undefined && ctx.initialReviewId) {
        initialReviewId = ctx.initialReviewId;
      }
    } catch {
      // Browser context lookup is best-effort.
    }
  }
  if (initialReviewId !== undefined) {
    state.selectedId = initialReviewId;
    state.railTab = "files";
  }
  await refresh();
}

// Wire static DOM controls safely (for both browser and lightweight test DOM).
const refreshEl = byId<HTMLButtonElement>("refresh");
if (refreshEl) refreshEl.onclick = manualRefresh;
const themeBtn = byId<HTMLButtonElement>("theme-toggle");
if (themeBtn) themeBtn.onclick = toggleTheme;
const railBtn = byId<HTMLButtonElement>("toggle-rail");
if (railBtn) {
  railBtn.onclick = () => {
    state.railCollapsed = !state.railCollapsed;
    updateLayoutClasses();
  };
}
const copyFeedbackBtn = byId<HTMLButtonElement>("copy-feedback");
if (copyFeedbackBtn) copyFeedbackBtn.onclick = () => { void copyFeedbackPrompt(); };
const cmdPaletteBtn = byId<HTMLButtonElement>("cmd-palette-btn");
if (cmdPaletteBtn) cmdPaletteBtn.onclick = openPalette;
const shortcutsBtn = byId<HTMLButtonElement>("shortcuts-btn");
if (shortcutsBtn) {
  shortcutsBtn.onclick = () => {
    state.modal = state.modal === "shortcuts" ? "none" : "shortcuts";
    renderModal();
  };
}
const tabFilesBtn = byId<HTMLButtonElement>("tab-files");
if (tabFilesBtn) tabFilesBtn.onclick = () => setRailTab("files");
const tabInboxBtn = byId<HTMLButtonElement>("tab-inbox");
if (tabInboxBtn) tabInboxBtn.onclick = () => setRailTab("inbox");
const tabBriefBtn = byId<HTMLButtonElement>("tab-brief");
if (tabBriefBtn) tabBriefBtn.onclick = () => setRailTab("brief");
const openCaptureBtn = byId<HTMLButtonElement>("open-capture-btn");
if (openCaptureBtn) openCaptureBtn.onclick = openCaptureModal;
const trySampleBtn = byId<HTMLButtonElement>("try-sample-btn");
if (trySampleBtn) trySampleBtn.onclick = () => { if (!protectDraft()) void startTutorial(); };
const setupProjectBtn = byId<HTMLButtonElement>("setup-project-btn");
if (setupProjectBtn) {
  setupProjectBtn.onclick = () => {
    if (protectDraft()) return;
    state.page = "setup";
    renderSetup();
  };
}
const backdropEl = byId<HTMLElement>("modal-backdrop");
if (backdropEl) {
  backdropEl.onclick = () => {
    state.modal = "none";
    renderModal();
  };
}

document.addEventListener("keydown", event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    if (state.modal === "palette") {
      state.modal = "none";
      renderModal();
    } else {
      openPalette();
    }
    return;
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f" && state.round && state.selectedFile) {
    const search = byId<HTMLInputElement>("diff-search");
    if (search) {
      event.preventDefault();
      search.focus();
      return;
    }
  }
  if (state.modal !== "none") {
    if (event.key === "Escape") {
      event.preventDefault();
      state.modal = "none";
      renderModal();
    }
    return;
  }
  if (event.target instanceof HTMLTextAreaElement) {
    if (event.key === "Escape") {
      event.preventDefault();
      (event.target as HTMLTextAreaElement).blur();
    }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void submitComment();
    }
    return;
  }
  if (
    event.target instanceof HTMLInputElement ||
    (typeof HTMLSelectElement !== "undefined" && event.target instanceof HTMLSelectElement)
  ) {
    return;
  }
  if (event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;

  if (event.key === "r") {
    event.preventDefault();
    manualRefresh();
    return;
  }
  if (event.key === "?") {
    event.preventDefault();
    state.modal = "shortcuts";
    renderModal();
    return;
  }
  if (event.key === "[") {
    event.preventDefault();
    state.railCollapsed = !state.railCollapsed;
    updateLayoutClasses();
    return;
  }
  if (state.page === "setup") return;

  if (event.key === "ArrowDown" || event.key === "j") {
    event.preventDefault();
    selectAdjacentFile(1);
  } else if (event.key === "ArrowUp" || event.key === "k") {
    event.preventDefault();
    selectAdjacentFile(-1);
  } else if (event.key === "n") {
    event.preventDefault();
    stepHunk(1);
  } else if (event.key === "p") {
    event.preventDefault();
    stepHunk(-1);
  } else if (event.key === "v") {
    const file = activeFile();
    if (file) {
      event.preventDefault();
      void toggleViewed(file);
    }
  } else if (event.key === "i" && state.interdiff) {
    event.preventDefault();
    toggleInterdiff();
  } else if (event.key === "u" && state.round) {
    event.preventDefault();
    state.diffMode = state.diffMode === "unified" ? "side-by-side" : "unified";
    safeStorageSet("review-desk-diff-mode", state.diffMode);
    renderDiff();
  } else if (event.key === "c" && state.review && state.round) {
    event.preventDefault();
    void copyFeedbackPrompt();
  } else if (event.key === "/" && state.round) {
    const search = byId<HTMLInputElement>("diff-search");
    if (search) {
      event.preventDefault();
      search.focus();
    }
  }
});

applyTheme();
void bootstrap();
setInterval(() => {
  void refresh(true);
}, 2000);
