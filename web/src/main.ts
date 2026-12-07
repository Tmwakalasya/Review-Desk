import { camelize, parsePatch } from "./transform.js";

type Status = "needs_review" | "changes_requested" | "approved" | "closed";
type Side = "new" | "old";

interface ReviewSummary { id: number; title: string; repoRoot: string; agent?: string; status: Status; rounds: number; files: number; updatedAt: number; }
interface RoundInfo { id: number; number: number; summary?: string; base: string; head?: string; branch?: string; verdict?: string; verdictAt?: number; submittedAt: number; fileCount: number; }
interface Review { id: number; title: string; request?: string; lookFor: string[]; repoRoot: string; agent?: string; status: Status; rounds: RoundInfo[]; createdAt: number; }
interface RoundFile { path: string; previousPath?: string; change: string; patch?: string; notice?: string; before?: string; after?: string; viewed: boolean; }
interface Comment { id: number; path?: string; line?: number; side?: Side; body: string; createdAt: number; }
interface Round { info: RoundInfo; files: RoundFile[]; comments: Comment[]; }
interface InterdiffFile { path: string; kind: string; patch?: string; backToBase: boolean; }
interface Interdiff { earlier: number; baseMoved: boolean; files: InterdiffFile[]; }

declare global {
  interface Window {
    __TAURI__?: { core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> } };
  }
}

const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
  const api = window.__TAURI__?.core;
  if (!api) return Promise.reject(new Error("Review Desk is not running inside Tauri."));
  return camelize(await api.invoke<unknown>(command, args)) as T;
};

const state: { reviews: ReviewSummary[]; review?: Review; round?: Round; interdiff?: Interdiff; earlierComments: Comment[]; selectedId?: number; selectedRound?: number; selectedFile?: string; onlySince: boolean; loading: boolean } = { reviews: [], earlierComments: [], onlySince: false, loading: false };
const byId = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const text = (value: string): Text => document.createTextNode(value);
const el = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string): HTMLElementTagNameMap[K] => { const node = document.createElement(tag); if (className) node.className = className; return node; };
const clear = (node: HTMLElement): void => { node.replaceChildren(); };
const ago = (seconds: number): string => { const age = Math.max(0, Math.floor(Date.now() / 1000) - seconds); return age < 60 ? "just now" : age < 3600 ? `${Math.floor(age / 60)}m ago` : age < 86400 ? `${Math.floor(age / 3600)}h ago` : `${Math.floor(age / 86400)}d ago`; };
const statusLabel = (status: Status): string => ({ needs_review: "Needs review", changes_requested: "Waiting on agent", approved: "Approved", closed: "Closed" }[status]);

function showError(error: unknown): void { const node = byId<HTMLDivElement>("error"); node.textContent = error instanceof Error ? error.message : String(error); node.hidden = false; }
function clearError(): void { byId<HTMLDivElement>("error").hidden = true; }

async function refresh(): Promise<void> {
  if (state.loading) return;
  state.loading = true; clearError();
  try {
    const reviews = await invoke<ReviewSummary[]>("list_reviews", { all: true });
    state.reviews = reviews;
    if (state.selectedId && !reviews.some(review => review.id === state.selectedId)) { state.selectedId = undefined; state.review = undefined; state.round = undefined; }
    renderList();
    if (state.selectedId) await loadReview(state.selectedId, true); else renderDetails();
  } catch (error) { showError(error); } finally { state.loading = false; }
}

async function loadReview(id: number, keepPosition: boolean): Promise<void> {
  try {
    const review = await invoke<Review>("load_review", { id });
    const previousRound = state.selectedRound;
    state.review = review; state.selectedId = id;
    const number = keepPosition && previousRound && review.rounds.some(round => round.number === previousRound) ? previousRound : review.rounds.at(-1)?.number;
    if (number) await loadRound(id, number, keepPosition);
    renderList(); renderDetails();
  } catch (error) { showError(error); }
}

async function loadRound(id: number, number: number, keepPosition: boolean): Promise<void> {
  try {
    const round = await invoke<Round>("load_round", { id, number });
    state.round = round; state.selectedRound = number;
    state.interdiff = number > 1 ? await invoke<Interdiff>("load_interdiff", { id, number }) : undefined;
    state.earlierComments = number > 1 ? (await invoke<Round>("load_round", { id, number: number - 1 })).comments : [];
    const paths = visibleFiles().map(file => file.path);
    if (!keepPosition || !state.selectedFile || !paths.includes(state.selectedFile)) state.selectedFile = paths[0];
    renderDetails(); renderDiff();
  } catch (error) { showError(error); }
}

function visibleFiles(): Array<RoundFile | InterdiffFile> { if (state.onlySince && state.interdiff) return state.interdiff.files; return state.round?.files ?? []; }

function renderList(): void {
  const root = byId<HTMLDivElement>("review-list"); clear(root);
  const groups: Status[] = ["needs_review", "changes_requested", "approved", "closed"];
  for (const status of groups) {
    const reviews = state.reviews.filter(review => review.status === status); if (!reviews.length) continue;
    const heading = el("div", "group-title"); heading.append(text(`${statusLabel(status)} · ${reviews.length}`)); root.append(heading);
    for (const review of reviews) {
      const button = el("button", `review-button${review.id === state.selectedId ? " selected" : ""}`); button.type = "button";
      const title = el("div", "review-title"); title.append(text(review.title));
      const meta = el("div", "review-meta"); meta.append(text(`${review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot} · ${review.rounds > 1 ? `round ${review.rounds}` : `${review.files} files`}`));
      button.append(title, meta); button.onclick = () => { void loadReview(review.id, false); }; root.append(button);
    }
  }
  if (!root.childElementCount) { const empty = el("div", "empty"); empty.append(text("No reviews yet")); root.append(empty); }
  byId<HTMLSpanElement>("subtitle").textContent = `${state.reviews.filter(review => review.status === "needs_review").length} waiting for you`;
}

function renderDetails(): void {
  const root = byId<HTMLElement>("review-pane"); clear(root);
  const review = state.review; const round = state.round;
  if (!review || !round) { const empty = el("div", "empty"); empty.append(text(state.loading ? "Loading…" : "Select a review")); root.append(empty); return; }
  const header = el("header", "review-header"); const title = el("h1"); title.append(text(review.title));
  const pill = el("span", `pill ${review.status}`); pill.append(text(statusLabel(review.status)));
  const facts = el("p", "muted"); facts.append(text(`${review.repoRoot} · ${round.info.branch ?? "detached HEAD"} · round ${round.info.number}`)); header.append(title, pill, facts); root.append(header);
  if (review.request) { const heading = el("h2"); heading.append(text("Request")); const body = el("div", "request"); body.append(text(review.request)); root.append(heading, body); }
  if (review.lookFor.length) { const heading = el("h2"); heading.append(text("Look for")); const body = el("div", "look-for"); body.append(text(review.lookFor.map(item => `• ${item}`).join("\n"))); root.append(heading, body); }
  if (round.info.summary) { const heading = el("h2"); heading.append(text("Agent summary")); const body = el("div", "summary"); body.append(text(round.info.summary)); root.append(heading, body); }
  const controls = el("div", "round-controls"); controls.append(text("Round")); const select = document.createElement("select");
  for (const info of review.rounds) { const option = document.createElement("option"); option.value = String(info.number); option.textContent = String(info.number); option.selected = info.number === round.info.number; select.append(option); }
  select.onchange = () => { void loadRound(review.id, Number(select.value), false); }; controls.append(select);
  if (state.interdiff) { const label = document.createElement("label"); const checkbox = document.createElement("input"); checkbox.type = "checkbox"; checkbox.checked = state.onlySince; checkbox.onchange = () => { state.onlySince = checkbox.checked; const paths = visibleFiles().map(file => file.path); if (!paths.includes(state.selectedFile ?? "")) state.selectedFile = paths[0]; renderDetails(); renderDiff(); }; label.append(checkbox, text(` Changes since round ${state.interdiff.earlier}`)); controls.append(label); }
  root.append(controls);
  const files = el("div", "file-list"); for (const file of visibleFiles()) { const button = el("button", `file-button${file.path === state.selectedFile ? " selected" : ""}`); button.type = "button"; button.onclick = () => { state.selectedFile = file.path; renderDetails(); renderDiff(); }; const name = el("span", "file-name"); name.append(text(file.path)); button.append(name); if ("change" in file) { const stat = el("span", "file-stat"); stat.append(text(file.change)); button.append(stat); } files.append(button); }
  root.append(files); renderDiff();
}

function renderDiff(): void {
  const root = byId<HTMLElement>("diff-pane"); clear(root); const round = state.round; const path = state.selectedFile;
  if (!round || !path) { const empty = el("div", "empty"); empty.append(text("Select a file")); root.append(empty); return; }
  const source = state.onlySince ? state.interdiff?.files.find(file => file.path === path) : round.files.find(file => file.path === path); if (!source) return;
  const header = el("header", "diff-header"); const title = el("h2"); title.append(text(path)); header.append(title); if ("previousPath" in source && source.previousPath) { const rename = el("div", "muted"); rename.append(text(`Renamed from ${source.previousPath}`)); header.append(rename); } root.append(header);
  if (state.onlySince) for (const comment of state.earlierComments.filter(comment => comment.path === path || !comment.path)) appendComment(root, comment, state.interdiff?.earlier);
  for (const comment of round.comments.filter(comment => comment.path === path || !comment.path)) appendComment(root, comment);
  if ("notice" in source && source.notice) { const notice = el("div", "notice"); notice.append(text(source.notice)); root.append(notice); }
  if ("kind" in source && source.kind === "unreadable") { const notice = el("div", "notice"); notice.append(text("Changed, but binary or too large to compare.")); root.append(notice); }
  const patch = source.patch; const container = el("div", "patch"); if (patch) renderPatch(container, patch, round.comments.filter(comment => comment.path === path)); else { const empty = el("div", "empty"); empty.append(text("No textual changes.")); container.append(empty); } root.append(container);
}

function appendComment(root: HTMLElement, comment: Comment, round?: number): void { const card = el("article", "comment"); const label = el("div", "comment-label"); label.append(text(`${round ? `Round ${round} · ` : ""}${comment.line ? `${comment.path ?? "General"}:${comment.line}${comment.side === "old" ? " (base)" : ""}` : comment.path ?? "General"}`)); card.append(label, text(comment.body)); root.append(card); }

function renderPatch(root: HTMLElement, patch: string, comments: Comment[]): void {
  for (const diffRow of parsePatch(patch)) {
    if (diffRow.kind === "hunk") { const row = el("div", "diff-row hunk"); row.append(text(diffRow.text)); root.append(row); continue; }
    const row = el("div", "diff-row"); if (diffRow.kind === "added") row.classList.add("added"); if (diffRow.kind === "removed") row.classList.add("removed");
    const oldNumber = el("span", "line"); const newNumber = el("span", "line"); const code = el("code"); code.append(text(diffRow.text));
    if (diffRow.oldLine) oldNumber.append(text(String(diffRow.oldLine))); if (diffRow.newLine) newNumber.append(text(String(diffRow.newLine)));
    const marker = diffRow.kind === "added" ? "+" : diffRow.kind === "removed" ? "-" : " "; row.append(oldNumber, newNumber, text(marker), code); root.append(row);
    const line = diffRow.kind === "removed" ? diffRow.oldLine : diffRow.newLine; for (const comment of comments.filter(item => item.line === line && (item.side !== "old" || diffRow.kind === "removed"))) appendComment(root, comment);
  }
}

byId<HTMLButtonElement>("refresh").onclick = () => { void refresh(); };
void refresh(); setInterval(() => { void refresh(); }, 2000);
