import { camelize, isCommentableDiffRow, parsePatch, toSideBySide } from "./transform.js";
const invoke = async (command, args) => { const api = window.__TAURI__?.core; if (!api)
    throw new Error("Review Desk is not running inside Tauri."); return camelize(await api.invoke(command, args)); };
const byId = (id) => document.getElementById(id);
const text = (value) => document.createTextNode(value);
const el = (tag, className) => { const node = document.createElement(tag); if (className)
    node.className = className; return node; };
const withText = (tag, className, value) => { const node = el(tag, className); node.append(text(value)); return node; };
const clear = (node) => node.replaceChildren();
const statusLabel = (status) => ({ needs_review: "Needs review", changes_requested: "Waiting on agent", approved: "Approved", closed: "Closed" }[status]);
const savedMode = localStorage.getItem("review-desk-diff-mode");
const state = { reviews: [], earlierComments: [], onlySince: false, diffMode: savedMode === "side-by-side" ? "side-by-side" : "unified", loading: false, draft: { body: "" } };
function showError(error) { const node = byId("error"); node.textContent = error instanceof Error ? error.message : String(error); node.hidden = false; }
function clearError() { byId("error").hidden = true; }
function saveDraft() { const input = document.querySelector("#comment-body"); if (input)
    state.draft.body = input.value; }
function targetLabel() { const target = state.draft; return target.path ? `${target.path}${target.line ? `:${target.line} (${target.side === "old" ? "base" : "current"})` : ""}` : "general review comment"; }
async function refresh() {
    if (state.loading)
        return;
    saveDraft();
    state.loading = true;
    clearError();
    try {
        const reviews = await invoke("list_reviews", { all: true });
        state.reviews = reviews;
        if (state.selectedId && !reviews.some(review => review.id === state.selectedId)) {
            state.selectedId = undefined;
            state.review = undefined;
            state.round = undefined;
        }
        renderList();
        if (state.selectedId)
            await loadReview(state.selectedId, true);
        else
            renderDetails();
    }
    catch (error) {
        showError(error);
    }
    finally {
        state.loading = false;
    }
}
async function loadReview(id, keepPosition) { try {
    const review = await invoke("load_review", { id });
    const previous = state.selectedRound;
    state.review = review;
    state.selectedId = id;
    const number = keepPosition && previous && review.rounds.some(round => round.number === previous) ? previous : review.rounds.at(-1)?.number;
    if (number)
        await loadRound(id, number, keepPosition);
    renderList();
    renderDetails();
}
catch (error) {
    showError(error);
} }
async function loadRound(id, number, keepPosition) { try {
    saveDraft();
    const round = await invoke("load_round", { id, number });
    state.round = round;
    state.selectedRound = number;
    state.interdiff = number > 1 ? await invoke("load_interdiff", { id, number }) : undefined;
    state.earlierComments = number > 1 ? (await invoke("load_round", { id, number: number - 1 })).comments : [];
    const paths = visibleFiles().map(file => file.path);
    if (!keepPosition || !state.selectedFile || !paths.includes(state.selectedFile))
        state.selectedFile = paths[0];
    renderDetails();
    renderDiff();
}
catch (error) {
    showError(error);
} }
function visibleFiles() { return state.onlySince && state.interdiff ? state.interdiff.files : state.round?.files ?? []; }
function activeFile() { return state.round?.files.find(file => file.path === state.selectedFile); }
function renderList() { const root = byId("review-list"); clear(root); const groups = ["needs_review", "changes_requested", "approved", "closed"]; for (const status of groups) {
    const reviews = state.reviews.filter(review => review.status === status);
    if (!reviews.length)
        continue;
    root.append(withText("div", "group-title", `${statusLabel(status)} · ${reviews.length}`));
    for (const review of reviews) {
        const button = withText("button", `review-button${review.id === state.selectedId ? " selected" : ""}`, "");
        button.type = "button";
        button.replaceChildren(withText("div", "review-title", review.title), withText("div", "review-meta", `${review.repoRoot.split(/[\\/]/).at(-1) ?? review.repoRoot} · ${review.rounds} round${review.rounds === 1 ? "" : "s"}`));
        button.onclick = () => { void loadReview(review.id, false); };
        root.append(button);
    }
} if (!root.childElementCount)
    root.append(withText("div", "empty", "No reviews yet")); byId("subtitle").textContent = `${state.reviews.filter(review => review.status === "needs_review").length} waiting for you`; }
function renderDetails() {
    const root = byId("review-pane");
    clear(root);
    const review = state.review;
    const round = state.round;
    if (!review || !round) {
        root.append(withText("div", "empty", state.loading ? "Loading…" : "Select a review"));
        return;
    }
    const header = el("header", "review-header");
    header.append(withText("h1", "", review.title), withText("span", `pill ${review.status}`, statusLabel(review.status)), withText("p", "muted", `${review.repoRoot} · ${round.info.branch ?? "detached HEAD"} · round ${round.info.number}`));
    if (review.rounds.at(-1)?.number !== round.info.number)
        header.append(withText("div", "notice", `A newer round is available (round ${review.rounds.at(-1)?.number}). Select it when ready.`));
    root.append(header);
    if (review.request)
        root.append(withText("div", "request", review.request));
    if (review.lookFor.length)
        root.append(withText("div", "look-for", review.lookFor.map(item => `• ${item}`).join("\n")));
    if (round.info.summary)
        root.append(withText("div", "summary", round.info.summary));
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
        checkbox.onchange = () => { state.onlySince = checkbox.checked; renderDetails(); renderDiff(); };
        label.append(checkbox, text(` Changes since round ${state.interdiff.earlier}`));
        controls.append(label);
    }
    root.append(controls);
    const actions = el("div", "review-actions");
    const approve = withText("button", "approve-button", "Approve");
    approve.type = "button";
    approve.disabled = !!round.info.verdict;
    approve.onclick = () => { void submitVerdict("approved"); };
    const request = withText("button", "request-button", "Request changes");
    request.type = "button";
    request.disabled = !!round.info.verdict;
    request.onclick = () => { void submitVerdict("changes_requested"); };
    actions.append(approve, request);
    root.append(actions);
    const files = el("div", "file-list");
    for (const file of round.files) {
        const button = withText("button", `file-button${file.path === state.selectedFile ? " selected" : ""}`, "");
        button.type = "button";
        button.setAttribute("aria-label", `${file.viewed ? "Viewed" : "Unviewed"} ${file.path}`);
        button.onclick = () => { saveDraft(); state.selectedFile = file.path; state.draft.path = file.path; state.draft.line = undefined; state.draft.side = undefined; renderDetails(); renderDiff(); };
        button.append(withText("span", `view-dot${file.viewed ? " viewed" : ""}`, file.viewed ? "✓" : "•"), withText("span", "file-name", file.path), withText("span", "file-stat", file.change));
        files.append(button);
    }
    root.append(files);
    for (const comment of round.comments.filter(item => !item.line))
        appendComment(root, comment, true);
    renderCommentForm(root);
}
function renderCommentForm(root) { const form = el("form", "comment-form"); form.append(withText("label", "muted", `Comment on ${targetLabel()}`)); const input = document.createElement("textarea"); input.id = "comment-body"; input.rows = 4; input.placeholder = "Leave a comment…"; input.value = state.draft.body; input.setAttribute("aria-label", "Comment text"); input.oninput = () => { state.draft.body = input.value; }; form.append(input); const submit = withText("button", "primary-button", "Add comment"); submit.type = "submit"; const general = withText("button", "secondary-button", "General comment"); general.type = "button"; general.onclick = () => { state.draft.path = undefined; state.draft.line = undefined; state.draft.side = undefined; renderDetails(); renderDiff(); }; const clearButton = withText("button", "secondary-button", "Clear"); clearButton.type = "button"; clearButton.onclick = () => { state.draft = { body: "" }; renderDetails(); renderDiff(); }; form.append(submit, general, clearButton); form.onsubmit = event => { event.preventDefault(); void submitComment(); }; root.append(form); }
async function submitComment() { const review = state.review; const round = state.round; const body = state.draft.body.trim(); if (!review || !round || !body)
    return; try {
    await invoke("add_comment", { id: review.id, round: round.info.number, path: state.draft.path, line: state.draft.line, side: state.draft.side, body });
    state.draft = { body: "" };
    await loadRound(review.id, round.info.number, true);
}
catch (error) {
    showError(error);
} }
async function submitVerdict(verdict) { const review = state.review; const round = state.round; if (!review || !round)
    return; try {
    await invoke("set_verdict", { id: review.id, round: round.info.number, verdict, note: verdict === "changes_requested" ? state.draft.body : undefined });
    state.draft = { body: "" };
    await loadReview(review.id, true);
}
catch (error) {
    showError(error);
} }
async function deleteComment(comment) { const review = state.review; const round = state.round; if (!review || !round)
    return; try {
    await invoke("delete_comment", { id: review.id, round: round.info.number, comment: comment.id });
    await loadRound(review.id, round.info.number, true);
}
catch (error) {
    showError(error);
} }
async function toggleViewed(file) { const review = state.review; const round = state.round; if (!review || !round)
    return; try {
    await invoke("set_viewed", { id: review.id, round: round.info.number, path: file.path, viewed: !file.viewed });
    await loadRound(review.id, round.info.number, true);
}
catch (error) {
    showError(error);
} }
function renderDiff() { const root = byId("diff-pane"); clear(root); const round = state.round; const path = state.selectedFile; if (!round || !path) {
    root.append(withText("div", "empty", "Select a file"));
    return;
} const source = state.onlySince ? state.interdiff?.files.find(file => file.path === path) : round.files.find(file => file.path === path); if (!source)
    return; const header = el("header", "diff-header"); header.append(withText("h2", "", path)); const modes = el("div", "diff-modes"); for (const mode of ["unified", "side-by-side"]) {
    const button = withText("button", `secondary-button${state.diffMode === mode ? " selected" : ""}`, mode === "unified" ? "Unified" : "Side by side");
    button.type = "button";
    button.setAttribute("aria-pressed", String(state.diffMode === mode));
    button.onclick = () => { state.diffMode = mode; localStorage.setItem("review-desk-diff-mode", mode); renderDiff(); };
    modes.append(button);
} header.append(modes); const copy = withText("button", "secondary-button", "Copy path"); copy.type = "button"; copy.onclick = () => { void navigator.clipboard?.writeText(path); }; header.append(copy); const file = activeFile(); if (file) {
    const viewed = withText("button", "secondary-button", file.viewed ? "Mark unviewed" : "Mark viewed");
    viewed.type = "button";
    viewed.onclick = () => { void toggleViewed(file); };
    header.append(viewed);
} root.append(header); if ("notice" in source && source.notice) {
    root.append(withText("div", "notice", source.notice));
    return;
} if ("kind" in source && source.kind === "unreadable") {
    root.append(withText("div", "notice", "Changed, but binary or too large to compare."));
    return;
} if (source.patch) {
    const comments = round.comments.filter(comment => comment.path === path);
    if (state.diffMode === "side-by-side")
        renderSideBySide(root, source.patch, comments);
    else
        renderPatch(root, source.patch, comments);
}
else
    root.append(withText("div", "empty", "No textual changes.")); }
function renderPatch(root, patch, comments) { const container = el("div", "patch"); if (state.onlySince)
    for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path))
        appendComment(container, comment, false); for (const row of parsePatch(patch)) {
    if (row.kind === "hunk") {
        container.append(withText("div", "diff-row hunk", row.text));
        continue;
    }
    const node = withText("button", `diff-row ${row.kind}`, "");
    node.type = "button";
    node.title = `${row.kind === "removed" ? "Base" : "Current"} line ${row.oldLine ?? row.newLine}`;
    node.append(withText("span", "line", row.oldLine ? String(row.oldLine) : ""), withText("span", "line", row.newLine ? String(row.newLine) : ""), text(row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " "), withText("code", "", row.text));
    node.onclick = () => { state.draft.path = state.selectedFile; state.draft.line = row.kind === "removed" ? row.oldLine : row.newLine; state.draft.side = row.kind === "removed" ? "old" : "new"; renderDetails(); renderDiff(); byId("comment-body")?.focus(); };
    container.append(node);
    for (const comment of comments.filter(item => item.line === (row.kind === "removed" ? row.oldLine : row.newLine) && (item.side !== "old" || row.kind === "removed")))
        appendComment(container, comment, true);
} root.append(container); }
function commentable(row) { return isCommentableDiffRow(row); }
function renderSideBySide(root, patch, comments) { const container = el("div", "side-by-side"); if (state.onlySince)
    for (const comment of state.earlierComments.filter(item => item.path === state.selectedFile || !item.path))
        appendComment(container, comment, false); for (const row of toSideBySide(parsePatch(patch))) {
    if (row.kind === "hunk") {
        container.append(withText("div", "side-hunk", row.left?.text ?? ""));
        continue;
    }
    const pair = el("div", "side-pair");
    pair.append(renderSideCell(row.left, comments), renderSideCell(row.right, comments));
    container.append(pair);
} root.append(container); }
function renderSideCell(row, comments) { const cell = el("div", `side-cell${row ? ` ${row.kind}` : " placeholder"}`); if (!row || !commentable(row))
    return cell; const button = withText("button", "side-line", ""); button.type = "button"; button.title = `${row.kind === "removed" ? "Base" : "Current"} line ${row.oldLine ?? row.newLine}`; button.append(withText("span", "line", row.oldLine ? String(row.oldLine) : ""), withText("span", "line", row.newLine ? String(row.newLine) : ""), text(row.kind === "added" ? "+" : row.kind === "removed" ? "-" : " "), withText("code", "", row.text)); button.onclick = () => { state.draft.path = state.selectedFile; state.draft.line = row.kind === "removed" ? row.oldLine : row.newLine; state.draft.side = row.kind === "removed" ? "old" : "new"; renderDetails(); renderDiff(); byId("comment-body")?.focus(); }; cell.append(button); for (const comment of comments.filter(item => item.line === (row.kind === "removed" ? row.oldLine : row.newLine) && item.side === (row.kind === "removed" ? "old" : "new")))
    appendComment(cell, comment, true); return cell; }
function appendComment(root, comment, allowDelete) { const card = el("article", "comment"); const label = el("div", "comment-label"); label.append(text(`${comment.path ?? "General"}${comment.line ? `:${comment.line} (${comment.side === "old" ? "base" : "current"})` : ""}`)); if (allowDelete && !state.round?.info.verdict) {
    const remove = withText("button", "comment-delete", "Delete");
    remove.type = "button";
    remove.onclick = () => { void deleteComment(comment); };
    label.append(remove);
} card.append(label, text(comment.body)); root.append(card); }
byId("refresh").onclick = () => { void refresh(); };
document.addEventListener("keydown", event => { if (event.target instanceof HTMLTextAreaElement) {
    if (event.key === "Escape") {
        state.draft = { body: "" };
        renderDetails();
        renderDiff();
    }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        void submitComment();
    }
    return;
} if (event.target instanceof HTMLInputElement)
    return; if (event.key === "r") {
    event.preventDefault();
    void refresh();
} if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    const files = state.round?.files ?? [];
    const index = files.findIndex(file => file.path === state.selectedFile);
    const next = event.key === "ArrowDown" ? index + 1 : index - 1;
    if (files[next]) {
        state.selectedFile = files[next].path;
        renderDetails();
        renderDiff();
    }
} });
void refresh();
setInterval(() => { void refresh(); }, 2000);
