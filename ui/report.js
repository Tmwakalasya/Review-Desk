(() => {
  'use strict';
  const data = JSON.parse(document.getElementById('review-data').textContent);
  const q = id => document.getElementById(id);
  const state = { selected: 0, tab: 'changes', filter: '', theme: 'studio', decisions: {}, notes: {} };
  const storageKey = 'review-desk:' + data.id;
  let draftDirty = false;

  function storageWarning() {
    q('storage-warning').hidden = false;
    q('storage-warning').textContent = 'Browser storage is unavailable. Your decisions and notes will last only until you close or reload this page.';
  }
  try {
    const saved = JSON.parse(localStorage.getItem(storageKey) || 'null');
    if (saved && typeof saved === 'object') {
      if (saved.theme === 'midnight') state.theme = saved.theme;
      for (const file of data.files) {
        if (['reviewed', 'changes'].includes(saved.decisions?.[file.path])) state.decisions[file.path] = saved.decisions[file.path];
        if (typeof saved.notes?.[file.path] === 'string') state.notes[file.path] = saved.notes[file.path].slice(0, 8000);
      }
    }
  } catch { storageWarning(); }

  function save() {
    try { localStorage.setItem(storageKey, JSON.stringify({theme:state.theme, decisions:state.decisions, notes:state.notes})); }
    catch { storageWarning(); }
  }
  function node(tag, className, text) {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text !== undefined) element.textContent = text;
    return element;
  }
  function fileState(file) { return state.decisions[file.path] || 'pending'; }
  function statusLabel(file) {
    if (file.conflict) return 'Conflict';
    if (file.untracked) return 'New file';
    return [file.staged ? 'Staged' : '', file.unstaged ? 'Unstaged' : ''].filter(Boolean).join(' + ');
  }
  function canLeaveDraft() {
    return !draftDirty || window.confirm('Leave this file and discard the unsaved review note?');
  }
  function renderList() {
    const list = q('file-list'); list.replaceChildren();
    data.files.forEach((file, index) => {
      if (!file.path.toLowerCase().includes(state.filter.toLowerCase())) return;
      const button = node('button', 'file-button'); button.type = 'button';
      button.setAttribute('aria-current', String(index === state.selected));
      button.setAttribute('aria-label', file.path + ', ' + statusLabel(file) + ', ' + fileState(file));
      const symbol = node('span', 'status-symbol', file.conflict ? '!' : file.untracked ? '+' : file.previous_path ? 'R' : file.status.includes('D') ? '−' : 'M');
      const label = node('span', 'file-label', file.path);
      label.appendChild(node('span', 'file-secondary', statusLabel(file)));
      button.append(symbol, label, node('span', 'file-decision', fileState(file) === 'reviewed' ? '✓' : fileState(file) === 'changes' ? '↩' : ''));
      button.addEventListener('click', () => {
        if (index === state.selected || !canLeaveDraft()) return;
        state.selected = index; state.tab = 'changes'; draftDirty = false; renderFile(); renderList();
      });
      list.appendChild(button);
    });
    if (!list.children.length) list.appendChild(node('p', 'filter-empty', data.files.length ? 'No matching files.' : 'No local changes.'));
    const reviewed = data.files.filter(file => fileState(file) === 'reviewed').length;
    q('review-progress').textContent = `${reviewed} of ${data.files.length} files reviewed`;
    q('progress-fill').style.width = (data.files.length ? reviewed / data.files.length * 100 : 0) + '%';
  }
  function renderPatch(section) {
    const wrapper = node('section', 'patch-section');
    wrapper.appendChild(node('div', 'patch-title', section.title));
    if (section.kind === 'notice') { wrapper.appendChild(node('div', 'patch-notice', section.text)); return wrapper; }
    if (!section.text) { wrapper.appendChild(node('div', 'patch-notice', 'Empty file.')); return wrapper; }
    const lines = section.text.split('\n');
    if (lines.at(-1) === '') lines.pop();
    const container = node('div', 'patch-lines');
    let oldLine = 0, newLine = 0, inHunk = section.kind === 'new';
    function appendLines(start, end) {
      for (let i = start; i < end; i++) {
        const text = lines[i]; let kind = '', oldNumber = '', newNumber = '';
        if (section.kind === 'new') { kind = 'added'; newNumber = String(i + 1); }
        else {
          const hunk = text.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
          if (hunk) { oldLine = Number(hunk[1]); newLine = Number(hunk[2]); inHunk = true; kind = 'hunk'; }
          else if (text.startsWith('diff --git ') || text.startsWith('@@@')) { inHunk = false; kind = 'metadata'; }
          else if (inHunk && text.startsWith('+')) { kind = 'added'; newNumber = String(newLine++); }
          else if (inHunk && text.startsWith('-')) { kind = 'removed'; oldNumber = String(oldLine++); }
          else if (inHunk && text.startsWith(' ')) { oldNumber = String(oldLine++); newNumber = String(newLine++); }
          else kind = 'metadata';
        }
        const row = node('div', 'diff-line ' + kind);
        row.append(node('span', 'line-number', oldNumber), node('span', 'line-number', newNumber), node('code', '', text));
        container.appendChild(row);
      }
    }
    appendLines(0, Math.min(1500, lines.length)); wrapper.appendChild(container);
    if (lines.length > 1500) {
      const more = node('button', 'more-lines', `Show remaining ${lines.length - 1500} lines`); more.type = 'button';
      more.addEventListener('click', () => { appendLines(1500, lines.length); more.remove(); }, {once:true});
      wrapper.appendChild(more);
    }
    if (section.kind === 'new' && !section.text.endsWith('\n')) wrapper.appendChild(node('div', 'no-newline', 'No newline at end of file.'));
    return wrapper;
  }
  function renderTabs() {
    document.querySelectorAll('[data-tab]').forEach(button => button.setAttribute('aria-pressed', String(button.dataset.tab === state.tab)));
    for (const tab of ['changes', 'notes', 'checks']) q(tab + '-panel').hidden = state.tab !== tab;
  }
  function renderDecision() {
    const file = data.files[state.selected]; if (!file) return;
    const status = fileState(file);
    q('decision-status').textContent = status === 'reviewed' ? 'Reviewed in this capture' : status === 'changes' ? 'Changes requested · feedback saved locally' : 'Not yet reviewed';
    q('mark-reviewed').textContent = status === 'reviewed' ? 'Mark as unreviewed' : 'Mark file reviewed ✓';
    q('note-indicator').textContent = state.notes[file.path] ? '•' : '';
    q('next-file').disabled = data.files.length < 2;
  }
  function renderFile() {
    const file = data.files[state.selected];
    q('clean-state').hidden = Boolean(file); q('file-review').hidden = !file;
    if (!file) return;
    q('file-path').textContent = file.path;
    q('previous-path').textContent = file.previous_path ? `Renamed from ${file.previous_path}` : '';
    const badges = q('file-badges'); badges.replaceChildren();
    if (file.conflict) badges.appendChild(node('span', 'badge conflict', 'Unresolved conflict'));
    else for (const label of statusLabel(file).split(' + ')) badges.appendChild(node('span', 'badge', label));
    const changes = q('changes-panel'); changes.replaceChildren();
    for (const section of file.sections) changes.appendChild(renderPatch(section));
    q('review-note').value = state.notes[file.path] || '';
    q('review-note').setCustomValidity('');
    renderTabs(); renderDecision();
  }
  function applyTheme() {
    document.documentElement.dataset.theme = state.theme;
    document.querySelectorAll('button[data-theme]').forEach(button => button.setAttribute('aria-pressed', String(button.dataset.theme === state.theme)));
  }

  document.title = data.repository + ' · Review Desk';
  q('repo-name').textContent = data.repository;
  q('repo-monogram').textContent = Array.from(data.repository)[0]?.toUpperCase() || 'R';
  q('repo-path').textContent = data.root;
  q('branch-name').textContent = data.branch || 'Detached HEAD';
  q('file-count').textContent = String(data.files.length);
  q('capture-summary').textContent = `${data.files.length} changed ${data.files.length === 1 ? 'file' : 'files'} in ${data.repository}. Review at your own pace.`;
  q('capture-time').textContent = new Date(data.captured_at * 1000).toLocaleString();
  q('base-revision').textContent = data.head ? 'HEAD ' + data.head.slice(0, 9) : 'No commits yet';
  q('file-filter').addEventListener('input', event => { state.filter = event.target.value; renderList(); });
  document.querySelectorAll('[data-tab]').forEach(button => button.addEventListener('click', () => { state.tab = button.dataset.tab; renderTabs(); }));
  document.querySelectorAll('button[data-theme]').forEach(button => button.addEventListener('click', () => { state.theme = button.dataset.theme; applyTheme(); save(); }));
  q('request-changes').addEventListener('click', () => { state.tab = 'notes'; renderTabs(); q('review-note').focus(); });
  q('review-note').addEventListener('input', event => { draftDirty = true; event.target.setCustomValidity(''); });
  q('save-note').addEventListener('click', () => {
    const field = q('review-note'); field.setCustomValidity(field.value.trim() ? '' : 'Write feedback before saving.');
    if (!field.reportValidity()) return;
    const file = data.files[state.selected]; state.notes[file.path] = field.value.trim(); state.decisions[file.path] = 'changes';
    draftDirty = false; save(); renderDecision(); renderList();
  });
  q('mark-reviewed').addEventListener('click', () => {
    const file = data.files[state.selected]; state.decisions[file.path] = fileState(file) === 'reviewed' ? 'pending' : 'reviewed';
    save(); renderDecision(); renderList();
  });
  q('next-file').addEventListener('click', () => {
    if (!canLeaveDraft()) return;
    state.selected = (state.selected + 1) % data.files.length; state.tab = 'changes'; draftDirty = false; renderFile(); renderList();
  });
  window.addEventListener('beforeunload', event => { if (draftDirty) { event.preventDefault(); event.returnValue = ''; } });
  applyTheme(); renderList(); renderFile();
})();
