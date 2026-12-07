(() => {
  "use strict";
  const state = { reviews: [], review: null, round: null, interdiff: null, earlierComments: [], selectedId: null, selectedRound: null, selectedFile: null, onlySince: false, loading: false };
  const $ = id => document.getElementById(id);
  const camelize = value => Array.isArray(value) ? value.map(camelize) : value && typeof value === "object" ? Object.fromEntries(Object.entries(value).map(([key, item]) => [key.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase()), camelize(item)])) : value;
  const invoke = async (command, args) => camelize(await window.__TAURI__.core.invoke(command, args));
  const node = (tag, className) => { const value = document.createElement(tag); if (className) value.className = className; return value; };
  const clear = value => value.replaceChildren();
  const addText = (value, text) => value.appendChild(document.createTextNode(text));
  const labels = { needs_review: "Needs review", changes_requested: "Waiting on agent", approved: "Approved", closed: "Closed" };
  const status = value => labels[value] || value;
  const ago = timestamp => { const age = Math.max(0, Math.floor(Date.now() / 1000) - timestamp); return age < 60 ? "just now" : age < 3600 ? `${Math.floor(age / 60)}m ago` : age < 86400 ? `${Math.floor(age / 3600)}h ago` : `${Math.floor(age / 86400)}d ago`; };
  const error = value => { const target = $("error"); target.textContent = value instanceof Error ? value.message : String(value); target.hidden = false; };
  const visible = () => state.onlySince && state.interdiff ? state.interdiff.files : state.round ? state.round.files : [];

  async function refresh() {
    if (state.loading) return;
    state.loading = true; $("error").hidden = true;
    try {
      state.reviews = await invoke("list_reviews", { all: true });
      if (state.selectedId && !state.reviews.some(value => value.id === state.selectedId)) { state.selectedId = null; state.review = null; state.round = null; }
      renderList();
      if (state.selectedId) await loadReview(state.selectedId, true); else renderDetails();
    } catch (value) { error(value); }
    state.loading = false;
  }

  async function loadReview(id, keep) {
    try {
      const previous = state.selectedRound; state.review = await invoke("load_review", { id }); state.selectedId = id;
      const number = keep && previous && state.review.rounds.some(value => value.number === previous) ? previous : state.review.rounds[state.review.rounds.length - 1]?.number;
      if (number) await loadRound(id, number, keep);
      renderList(); renderDetails();
    } catch (value) { error(value); }
  }

  async function loadRound(id, number, keep) {
    try {
      state.round = await invoke("load_round", { id, number }); state.selectedRound = number;
      state.interdiff = number > 1 ? await invoke("load_interdiff", { id, number }) : null;
      state.earlierComments = number > 1 ? (await invoke("load_round", { id, number: number - 1 })).comments : [];
      const paths = visible().map(value => value.path); if (!keep || !paths.includes(state.selectedFile)) state.selectedFile = paths[0];
      renderDetails(); renderDiff();
    } catch (value) { error(value); }
  }

  function renderList() {
    const root = $("review-list"); clear(root);
    for (const kind of ["needs_review", "changes_requested", "approved", "closed"]) {
      const reviews = state.reviews.filter(value => value.status === kind); if (!reviews.length) continue;
      const heading = node("div", "group-title"); addText(heading, `${status(kind)} · ${reviews.length}`); root.appendChild(heading);
      for (const review of reviews) {
        const button = node("button", `review-button${review.id === state.selectedId ? " selected" : ""}`); button.type = "button";
        const title = node("div", "review-title"); addText(title, review.title);
        const repo = review.repoRoot.split(/[\\/]/).pop() || review.repoRoot;
        const meta = node("div", "review-meta"); addText(meta, `${repo} · ${review.rounds > 1 ? `round ${review.rounds}` : `${review.files} files`}`);
        button.append(title, meta); button.onclick = () => void loadReview(review.id, false); root.appendChild(button);
      }
    }
    if (!root.childElementCount) { const empty = node("div", "empty"); addText(empty, "No reviews yet"); root.appendChild(empty); }
    $("subtitle").textContent = `${state.reviews.filter(value => value.status === "needs_review").length} waiting for you`;
  }

  function renderDetails() {
    const root = $("review-pane"); clear(root); const review = state.review; const round = state.round;
    if (!review || !round) { const empty = node("div", "empty"); addText(empty, state.loading ? "Loading…" : "Select a review"); root.appendChild(empty); return; }
    const header = node("header", "review-header"); const title = node("h1"); addText(title, review.title); const pill = node("span", `pill ${review.status}`); addText(pill, status(review.status)); const facts = node("p", "muted"); addText(facts, `${review.repoRoot} · ${round.info.branch || "detached HEAD"} · round ${round.info.number}`); header.append(title, pill, facts); root.appendChild(header);
    if (review.request) appendSection(root, "Request", review.request, "request");
    if (review.lookFor.length) appendSection(root, "Look for", review.lookFor.map(value => `• ${value}`).join("\n"), "look-for");
    if (round.info.summary) appendSection(root, "Agent summary", round.info.summary, "summary");
    const controls = node("div", "round-controls"); addText(controls, "Round"); const select = document.createElement("select");
    for (const info of review.rounds) { const option = document.createElement("option"); option.value = info.number; option.textContent = info.number; option.selected = info.number === round.info.number; select.appendChild(option); }
    select.onchange = () => void loadRound(review.id, Number(select.value), false); controls.appendChild(select);
    if (state.interdiff) { const label = document.createElement("label"); const checkbox = document.createElement("input"); checkbox.type = "checkbox"; checkbox.checked = state.onlySince; checkbox.onchange = () => { state.onlySince = checkbox.checked; renderDetails(); renderDiff(); }; label.append(checkbox, document.createTextNode(` Changes since round ${state.interdiff.earlier}`)); controls.appendChild(label); }
    root.appendChild(controls); const files = node("div", "file-list");
    for (const file of visible()) { const button = node("button", `file-button${file.path === state.selectedFile ? " selected" : ""}`); button.type = "button"; button.onclick = () => { state.selectedFile = file.path; renderDetails(); renderDiff(); }; const name = node("span", "file-name"); addText(name, file.path); button.appendChild(name); if (file.change) { const stat = node("span", "file-stat"); addText(stat, file.change); button.appendChild(stat); } files.appendChild(button); }
    root.appendChild(files); renderDiff();
  }

  function appendSection(root, headingText, bodyText, className) { const heading = node("h2"); addText(heading, headingText); const body = node("div", className); addText(body, bodyText); root.append(heading, body); }
  function appendComment(root, comment, round) { const card = node("article", "comment"); const label = node("div", "comment-label"); addText(label, `${round ? `Round ${round} · ` : ""}${comment.line ? `${comment.path || "General"}:${comment.line}${comment.side === "old" ? " (base)" : ""}` : comment.path || "General"}`); card.append(label, document.createTextNode(comment.body)); root.appendChild(card); }

  function renderDiff() {
    const root = $("diff-pane"); clear(root); const round = state.round; const path = state.selectedFile; if (!round || !path) { const empty = node("div", "empty"); addText(empty, "Select a file"); root.appendChild(empty); return; }
    const source = state.onlySince ? state.interdiff?.files.find(value => value.path === path) : round.files.find(value => value.path === path); if (!source) return;
    const header = node("header", "diff-header"); const title = node("h2"); addText(title, path); header.appendChild(title); if (source.previousPath) { const rename = node("div", "muted"); addText(rename, `Renamed from ${source.previousPath}`); header.appendChild(rename); } root.appendChild(header);
    if (state.onlySince) for (const comment of state.earlierComments.filter(value => value.path === path || !value.path)) appendComment(root, comment, state.interdiff?.earlier);
    for (const comment of round.comments.filter(value => value.path === path || !value.path)) appendComment(root, comment);
    if (source.notice) { const notice = node("div", "notice"); addText(notice, source.notice); root.appendChild(notice); }
    if (source.kind === "unreadable") { const notice = node("div", "notice"); addText(notice, "Changed, but binary or too large to compare."); root.appendChild(notice); }
    const patch = node("div", "patch"); if (source.patch) renderPatch(patch, source.patch, round.comments.filter(value => value.path === path)); else { const empty = node("div", "empty"); addText(empty, "No textual changes."); patch.appendChild(empty); } root.appendChild(patch);
  }

  function renderPatch(root, source, comments) {
    let oldLine = 0; let newLine = 0; let hunk = false;
    for (const raw of source.split("\n")) {
      if (raw.startsWith("@@ ")) { const match = raw.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/); if (match) { oldLine = Number(match[1]); newLine = Number(match[2]); } hunk = true; const row = node("div", "diff-row hunk"); addText(row, raw); root.appendChild(row); continue; }
      if (!hunk || raw.startsWith("diff --git ") || raw.startsWith("--- ") || raw.startsWith("+++ ")) continue;
      const marker = raw[0] || " "; if (!["+", "-", " "].includes(marker)) continue; const row = node("div", "diff-row"); const oldNumber = node("span", "line"); const newNumber = node("span", "line"); const code = document.createElement("code"); addText(code, raw.slice(1));
      let line; if (marker === "+") { row.classList.add("added"); addText(newNumber, String(newLine)); line = newLine++; } else if (marker === "-") { row.classList.add("removed"); addText(oldNumber, String(oldLine)); line = oldLine++; } else { addText(oldNumber, String(oldLine)); addText(newNumber, String(newLine)); line = newLine++; oldLine++; }
      row.append(oldNumber, newNumber, document.createTextNode(marker), code); root.appendChild(row); for (const comment of comments.filter(value => value.line === line && (value.side !== "old" || marker === "-"))) appendComment(root, comment);
    }
  }

  $("refresh").onclick = () => void refresh(); void refresh(); window.setInterval(() => void refresh(), 2000);
})();
