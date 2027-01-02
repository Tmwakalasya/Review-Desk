(() => {
  const colorSchemeMeta = document.querySelector('meta[name="color-scheme"]');
  const themeColorMeta = document.querySelector('meta[name="theme-color"]');

  function storedScheme() {
    try {
      const value = localStorage.getItem('rd-theme');
      return value === 'light' || value === 'dark' ? value : null;
    } catch {
      return null;
    }
  }

  function applyColorScheme(value) {
    const resolved = value === 'light' ? 'light' : 'dark';
    document.documentElement.dataset.theme = resolved;
    if (colorSchemeMeta) {
      colorSchemeMeta.content = resolved;
    }
    if (themeColorMeta) {
      themeColorMeta.content = resolved === 'light' ? '#fdfcfb' : '#060505';
    }
  }

  // Warm Obsidian dark default with instant Warm Stone light toggle
  applyColorScheme(storedScheme() || document.documentElement.dataset.theme || colorSchemeMeta?.content || 'dark');

  document.querySelectorAll('[data-theme-toggle]').forEach((button) => {
    button.addEventListener('click', () => {
      const rendered = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
      const target = rendered === 'dark' ? 'light' : 'dark';

      try {
        localStorage.setItem('rd-theme', target);
      } catch {}
      applyColorScheme(target);
    });
  });

  // Sync theme override across tabs
  window.addEventListener('storage', (event) => {
    if (event.key === 'rd-theme') {
      applyColorScheme(storedScheme() || 'dark');
    }
  });

  // Header hairline border on scroll via IntersectionObserver (no scroll listener)
  const header = document.querySelector('[data-header]');
  const sentinel = document.querySelector('.scroll-sentinel');
  if (header && sentinel && 'IntersectionObserver' in window) {
    const observer = new IntersectionObserver(
      (entries) => {
        header.dataset.scrolled = String(!entries[0].isIntersecting);
      },
      { threshold: 0 }
    );
    observer.observe(sentinel);
  }

  // Hero quick-copy command button
  document.querySelectorAll('[data-copy-inline]').forEach((button) => {
    let timer = null;
    button.addEventListener('click', async () => {
      const value = button.dataset.copyInline || '';
      if (!value) return;
      try {
        await navigator.clipboard.writeText(value);
        button.textContent = 'Copied';
      } catch {
        button.textContent = 'Copy';
      }
      clearTimeout(timer);
      timer = setTimeout(() => {
        button.textContent = 'Copy';
      }, 1600);
    });
  });

  // OS-aware primary download CTAs pointing to live v0.10.0 release assets:
  // macOS is signed & notarized; Windows and Linux are unsigned Tauri 2 previews.
  const CLI_INSTALL_CMD = 'curl -fsSL https://raw.githubusercontent.com/Tmwakalasya/Review-Desk/main/scripts/install.sh | sh';
  const PLATFORM_DOWNLOADS = {
    macos: {
      href: 'https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.10.0/review-desk-0.10.0-macos-arm64.zip',
      compactLabel: 'Download for Mac',
      fullLabel: 'Download for Mac (v0.10.0)',
      quickCmd: 'brew install --cask tmwakalasya/tap/review-desk',
      tabId: 'tab-macos',
    },
    windows: {
      href: 'https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.10.0/Review.Desk_0.10.0_x64-setup.exe',
      compactLabel: 'Download for Windows',
      fullLabel: 'Download Windows preview (v0.10.0)',
      quickCmd: `wsl -e sh -c "${CLI_INSTALL_CMD}"`,
      tabId: 'tab-windows',
    },
    linux: {
      href: 'https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.10.0/Review.Desk_0.10.0_amd64.deb',
      compactLabel: 'Download for Linux',
      fullLabel: 'Download Linux .deb (v0.10.0)',
      quickCmd: CLI_INSTALL_CMD,
      tabId: 'tab-linux',
    },
  };

  function detectVisitorPlatform() {
    const raw =
      (navigator.userAgentData && typeof navigator.userAgentData.platform === 'string'
        ? navigator.userAgentData.platform
        : '') ||
      navigator.platform ||
      navigator.userAgent ||
      '';
    const ua = navigator.userAgent || '';
    if (/win/i.test(raw) || /windows/i.test(ua)) return 'windows';
    if ((/linux/i.test(raw) || /linux/i.test(ua)) && !/android/i.test(ua)) return 'linux';
    return 'macos';
  }

  const detectedPlatform = detectVisitorPlatform();
  const activeDownload = PLATFORM_DOWNLOADS[detectedPlatform] || PLATFORM_DOWNLOADS.macos;
  document.querySelectorAll('[data-os-download]').forEach((link) => {
    link.setAttribute('href', activeDownload.href);
    const label = link.querySelector('[data-os-label]');
    if (label) {
      label.textContent =
        link.dataset.osDownload === 'compact'
          ? activeDownload.compactLabel
          : activeDownload.fullLabel;
    }
  });
  if (activeDownload.quickCmd) {
    document.querySelectorAll('[data-os-cmd]').forEach((el) => {
      el.textContent = activeDownload.quickCmd;
    });
    document.querySelectorAll('[data-os-copy]').forEach((btn) => {
      btn.dataset.copyInline = activeDownload.quickCmd;
    });
  }

  // Respect reduced motion
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

  // Hero stage pill switcher (Interactive Demo vs Live UI screenshots)
  const heroStage = document.querySelector('[data-hero-stage]');
  if (heroStage) {
    const stageTabs = Array.from(heroStage.querySelectorAll('[data-stage-tab]'));
    const stagePanels = Array.from(heroStage.querySelectorAll('[role="tabpanel"]'));
    const stageTitle = heroStage.querySelector('[data-stage-title]');

    function selectStageTab(nextTab, { focus = false } = {}) {
      const nextIndex = stageTabs.indexOf(nextTab);
      if (nextIndex === -1) return;

      stageTabs.forEach((tab, index) => {
        const selected = index === nextIndex;
        tab.setAttribute('aria-selected', String(selected));
        tab.tabIndex = selected ? 0 : -1;
      });

      stagePanels.forEach((panel, index) => {
        panel.hidden = index !== nextIndex;
      });

      if (stageTitle) {
        stageTitle.textContent =
          nextTab.dataset.stageTab === 'app'
            ? 'Review Desk — review-desk ui (Local Browser & Desktop)'
            : 'Review Desk — Paginate a list';
      }

      if (focus) {
        nextTab.focus();
      }
    }

    stageTabs.forEach((tab, index) => {
      tab.addEventListener('click', () => selectStageTab(tab));
      tab.addEventListener('keydown', (event) => {
        let nextIndex = null;
        if (event.key === 'ArrowRight') nextIndex = (index + 1) % stageTabs.length;
        else if (event.key === 'ArrowLeft') nextIndex = (index - 1 + stageTabs.length) % stageTabs.length;
        else if (event.key === 'Home') nextIndex = 0;
        else if (event.key === 'End') nextIndex = stageTabs.length - 1;

        if (nextIndex !== null) {
          event.preventDefault();
          selectStageTab(stageTabs[nextIndex], { focus: true });
        }
      });
    });
  }

  // Interactive 2-Round Interdiff Live Playground (with intraline word-diff highlight in Round 2!)
  const demoRoot = document.querySelector('[data-demo-root]');
  if (demoRoot) {
    const DEFAULT_COMMENT = 'Page 1 should start at item 0 — use (page - 1) * pageSize.';

    const ROUND1_LINES = [
      {
        num: 1,
        tokens: [
          ['tok-kw', 'export function'],
          [null, ' '],
          ['tok-fn', 'paginate'],
          [null, '(items, page = '],
          ['tok-num', '1'],
          [null, ', pageSize = '],
          ['tok-num', '20'],
          [null, ') {'],
        ],
      },
      {
        num: 2,
        isBug: true,
        tokens: [
          [null, '  '],
          ['tok-kw', 'const'],
          [null, ' start = page * pageSize;'],
        ],
      },
      {
        num: 3,
        tokens: [
          [null, '  '],
          ['tok-kw', 'const'],
          [null, ' end = start + pageSize;'],
        ],
      },
      {
        num: 4,
        tokens: [
          [null, '  '],
          ['tok-kw', 'const'],
          [null, ' slice = items.'],
          ['tok-fn', 'slice'],
          [null, '(start, end);'],
        ],
      },
      {
        num: 5,
        tokens: [
          [null, '  '],
          ['tok-kw', 'return'],
          [null, ' { items: slice, page, hasMore: end < items.length };'],
        ],
      },
      {
        num: 6,
        tokens: [[null, '}']],
      },
    ];

    // Intraline word-diff tokens for Round 2 interdiff (`page` -> `(page - 1)`)
    const INTERDIFF_OLD_LINE_2_TOKENS = [
      [null, '  '],
      ['tok-kw', 'const'],
      [null, ' start = '],
      ['intraline-del', 'page'],
      [null, ' * pageSize;'],
    ];

    const INTERDIFF_NEW_LINE_2_TOKENS = [
      [null, '  '],
      ['tok-kw', 'const'],
      [null, ' start = '],
      ['intraline-add', '(page - 1)'],
      [null, ' * pageSize;'],
    ];

    const FIXED_LINE_2_TOKENS = [
      [null, '  '],
      ['tok-kw', 'const'],
      [null, ' start = (page - '],
      ['tok-num', '1'],
      [null, ') * pageSize;'],
    ];

    const ROUND2_FULL_LINES = ROUND1_LINES.map((line) =>
      line.num === 2 ? { num: 2, tokens: FIXED_LINE_2_TOKENS } : line
    );

    const els = {
      inboxCount: demoRoot.querySelector('[data-demo-inbox-count]'),
      groupLabel: demoRoot.querySelector('[data-demo-group-label]'),
      sidebarRound: demoRoot.querySelector('[data-demo-sidebar-round]'),
      crumbs: Array.from(demoRoot.querySelectorAll('[data-step-crumb]')),
      statusPill: demoRoot.querySelector('[data-demo-status]'),
      statusText: demoRoot.querySelector('[data-demo-status-text]'),
      roundBadge: demoRoot.querySelector('[data-demo-round-badge]'),
      diffstat: demoRoot.querySelector('[data-demo-diffstat]'),
      quickCommentBtn: demoRoot.querySelector('[data-demo-quick-comment]'),
      requestChangesBtn: demoRoot.querySelector('[data-demo-request-changes]'),
      approveBtn: demoRoot.querySelector('[data-demo-approve]'),
      hint: demoRoot.querySelector('[data-demo-hint]'),
      interdiffWrap: demoRoot.querySelector('[data-demo-interdiff-wrap]'),
      interdiffToggle: demoRoot.querySelector('[data-demo-interdiff-toggle]'),
      diffHost: demoRoot.querySelector('[data-demo-diff]'),
      toast: demoRoot.querySelector('[data-demo-toast]'),
      toastLines: demoRoot.querySelector('[data-demo-toast-lines]'),
      skipWaitBtn: demoRoot.querySelector('[data-demo-skip-wait]'),
      approvedBanner: demoRoot.querySelector('[data-demo-approved-banner]'),
      replayBtn: demoRoot.querySelector('[data-demo-replay]'),
      live: demoRoot.querySelector('[data-demo-live]'),
    };

    const state = {
      step: 'round1', // 'round1' | 'waiting' | 'round2' | 'approved'
      composerLine: null,
      comment: null, // { line: number, text: string }
      interdiffOnly: true,
      waitTimers: [],
    };

    function announce(message) {
      if (!els.live) return;
      els.live.textContent = '';
      requestAnimationFrame(() => {
        els.live.textContent = message;
      });
    }

    function clearWaitTimers() {
      state.waitTimers.forEach((id) => clearTimeout(id));
      state.waitTimers = [];
    }

    function buildCodeElement(tokens) {
      const code = document.createElement('code');
      code.className = 'diff-code';
      tokens.forEach(([cls, text]) => {
        if (cls) {
          const span = document.createElement('span');
          span.className = cls;
          span.textContent = text;
          code.appendChild(span);
        } else {
          code.appendChild(document.createTextNode(text));
        }
      });
      return code;
    }

    function setDiffstat(added, removed) {
      if (!els.diffstat) return;
      els.diffstat.textContent = '';
      const addSpan = document.createElement('span');
      addSpan.className = 'ds-add';
      addSpan.textContent = `+${added}`;
      const delSpan = document.createElement('span');
      delSpan.className = 'ds-del';
      delSpan.textContent = `−${removed}`;
      els.diffstat.append(addSpan, document.createTextNode(' '), delSpan);
      els.diffstat.setAttribute('aria-label', `${added} lines added, ${removed} removed`);
    }

    function createDiffRow({ num, sign, kind, tokens, clickable, showBugCue }) {
      const row = document.createElement('div');
      row.className = `diff-line is-${kind}`;
      if (clickable) row.classList.add('is-clickable');
      if (showBugCue) row.classList.add('is-bug-hint');
      if (num != null) row.dataset.line = String(num);

      if (clickable) {
        const gutterBtn = document.createElement('button');
        gutterBtn.type = 'button';
        gutterBtn.className = 'diff-gutter-btn';
        gutterBtn.dataset.commentLine = String(num);
        gutterBtn.setAttribute('aria-label', `Add comment on line ${num}`);

        const ln = document.createElement('span');
        ln.className = 'ln';
        ln.textContent = String(num);
        const plus = document.createElement('span');
        plus.className = 'gutter-plus';
        plus.setAttribute('aria-hidden', 'true');
        plus.textContent = '+';
        gutterBtn.append(ln, plus);

        gutterBtn.addEventListener('click', (event) => {
          event.stopPropagation();
          openComposer(num);
        });
        row.appendChild(gutterBtn);

        row.addEventListener('click', () => {
          const selection = window.getSelection?.();
          if (selection && selection.toString().length > 0) return;
          openComposer(num);
        });
      } else {
        const gutter = document.createElement('span');
        gutter.className = 'diff-gutter-static';
        gutter.textContent = num != null ? String(num) : '';
        row.appendChild(gutter);
      }

      const signEl = document.createElement('span');
      signEl.className = 'diff-sign';
      signEl.setAttribute('aria-hidden', 'true');
      signEl.textContent = sign;
      row.appendChild(signEl);

      row.appendChild(buildCodeElement(tokens));

      if (showBugCue) {
        const cue = document.createElement('span');
        cue.className = 'bug-cue';
        cue.textContent = 'Click to comment';
        row.appendChild(cue);
      }

      return row;
    }

    function createComposer(lineNum) {
      const form = document.createElement('form');
      form.className = 'demo-composer';
      form.dataset.demoComposerForm = String(lineNum);

      const head = document.createElement('div');
      head.className = 'composer-head';

      const title = document.createElement('span');
      title.className = 'composer-title';
      title.textContent = `Comment on src/pagination.js:${lineNum}`;

      const badge = document.createElement('span');
      badge.className = 'privacy-badge';
      badge.textContent = 'Private until you decide';

      head.append(title, badge);

      const label = document.createElement('label');
      label.className = 'sr-only';
      label.setAttribute('for', 'demo-comment-input');
      label.textContent = `Review comment for line ${lineNum}`;

      const textarea = document.createElement('textarea');
      textarea.id = 'demo-comment-input';
      textarea.className = 'composer-input';
      textarea.rows = 2;
      textarea.placeholder = `Describe what should change on line ${lineNum}...`;

      if (state.comment && state.comment.line === lineNum) {
        textarea.value = state.comment.text;
      } else if (lineNum === 2) {
        textarea.value = DEFAULT_COMMENT;
      } else {
        textarea.value = '';
      }

      const foot = document.createElement('div');
      foot.className = 'composer-foot';

      const shortcutHint = document.createElement('span');
      shortcutHint.className = 'composer-hint';
      shortcutHint.textContent = 'Edit or submit as-is · ⌘↩ to add';

      const actions = document.createElement('div');
      actions.className = 'composer-actions';

      const cancelBtn = document.createElement('button');
      cancelBtn.type = 'button';
      cancelBtn.className = 'btn-micro';
      cancelBtn.textContent = 'Cancel';
      cancelBtn.addEventListener('click', () => {
        state.composerLine = null;
        render();
        const gutter = els.diffHost?.querySelector(`[data-comment-line="${lineNum}"]`);
        gutter?.focus();
      });

      const submitBtn = document.createElement('button');
      submitBtn.type = 'submit';
      submitBtn.className = 'btn-demo btn-demo-primary-sm';
      submitBtn.textContent = state.comment ? 'Save comment' : 'Add comment';

      actions.append(cancelBtn, submitBtn);
      foot.append(shortcutHint, actions);
      form.append(head, label, textarea, foot);

      form.addEventListener('submit', (event) => {
        event.preventDefault();
        const text = textarea.value.trim();
        if (!text) {
          textarea.focus();
          return;
        }
        state.comment = { line: lineNum, text };
        state.composerLine = null;
        render();
        announce(`Added private comment on line ${lineNum}. Request changes is now enabled.`);
        els.requestChangesBtn?.focus();
      });

      textarea.addEventListener('keydown', (event) => {
        if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
          event.preventDefault();
          form.requestSubmit();
        } else if (event.key === 'Escape') {
          event.preventDefault();
          cancelBtn.click();
        }
      });

      return { form, textarea };
    }

    function createCommentCard(comment, mode) {
      const card = document.createElement('div');
      card.className = `demo-comment-card is-${mode}`;

      const head = document.createElement('div');
      head.className = 'comment-card-head';

      const meta = document.createElement('div');
      meta.className = 'comment-card-meta';

      const author = document.createElement('span');
      author.className = 'comment-author';
      author.textContent =
        mode === 'round2' ? `Round 1 · You · Line ${comment.line}` : `You · Line ${comment.line}`;

      const pill = document.createElement('span');
      pill.className = mode === 'round2' ? 'comment-pill is-addressed' : 'privacy-badge';
      pill.textContent =
        mode === 'round1'
          ? 'Private until you decide'
          : mode === 'waiting'
            ? 'Delivered to agent'
            : 'Addressed in round 2';

      meta.append(author, pill);
      head.appendChild(meta);

      if (mode === 'round1') {
        const controls = document.createElement('div');
        controls.className = 'comment-card-controls';

        const editBtn = document.createElement('button');
        editBtn.type = 'button';
        editBtn.className = 'comment-link-btn';
        editBtn.textContent = 'Edit';
        editBtn.addEventListener('click', () => openComposer(comment.line));

        const removeBtn = document.createElement('button');
        removeBtn.type = 'button';
        removeBtn.className = 'comment-link-btn';
        removeBtn.textContent = 'Remove';
        removeBtn.addEventListener('click', () => {
          state.comment = null;
          render();
          announce('Removed inline comment.');
        });

        controls.append(editBtn, removeBtn);
        head.appendChild(controls);
      }

      const body = document.createElement('p');
      body.className = 'comment-card-body';
      body.textContent = comment.text;

      card.append(head, body);
      return card;
    }

    function openComposer(lineNum) {
      if (state.step !== 'round1') return;
      state.composerLine = lineNum;
      render();
      const input = els.diffHost?.querySelector('#demo-comment-input');
      if (input) {
        input.focus();
        input.setSelectionRange(input.value.length, input.value.length);
      }
    }

    function renderDiff() {
      if (!els.diffHost) return;
      els.diffHost.textContent = '';

      if (state.step === 'round1' || state.step === 'waiting') {
        const clickable = state.step === 'round1';
        ROUND1_LINES.forEach((line) => {
          const showBugCue =
            clickable && line.isBug && !state.comment && state.composerLine !== line.num;
          els.diffHost.appendChild(
            createDiffRow({
              num: line.num,
              sign: '+',
              kind: 'add',
              tokens: line.tokens,
              clickable,
              showBugCue,
            })
          );

          if (clickable && state.composerLine === line.num) {
            const { form } = createComposer(line.num);
            els.diffHost.appendChild(form);
          } else if (state.comment && state.comment.line === line.num) {
            els.diffHost.appendChild(
              createCommentCard(state.comment, state.step === 'waiting' ? 'waiting' : 'round1')
            );
          }
        });
        return;
      }

      // Round 2 or Approved
      if (state.interdiffOnly) {
        els.diffHost.appendChild(
          createDiffRow({
            num: 1,
            sign: ' ',
            kind: 'ctx',
            tokens: ROUND1_LINES[0].tokens,
            clickable: false,
            showBugCue: false,
          })
        );

        if (state.comment) {
          els.diffHost.appendChild(createCommentCard(state.comment, 'round2'));
        }

        // Removed line from Round 1 with intraline word highlight on `page`
        els.diffHost.appendChild(
          createDiffRow({
            num: 2,
            sign: '−',
            kind: 'del',
            tokens: INTERDIFF_OLD_LINE_2_TOKENS,
            clickable: false,
            showBugCue: false,
          })
        );

        // Replacement line in Round 2 with intraline word highlight on `(page - 1)`
        els.diffHost.appendChild(
          createDiffRow({
            num: 2,
            sign: '+',
            kind: 'add',
            tokens: INTERDIFF_NEW_LINE_2_TOKENS,
            clickable: false,
            showBugCue: false,
          })
        );

        els.diffHost.appendChild(
          createDiffRow({
            num: 3,
            sign: ' ',
            kind: 'ctx',
            tokens: ROUND1_LINES[2].tokens,
            clickable: false,
            showBugCue: false,
          })
        );

        const collapsedBar = document.createElement('div');
        collapsedBar.className = 'diff-collapsed-note';

        const noteText = document.createElement('span');
        noteText.textContent = 'Showing 1 changed line since round 1 · 4 unchanged lines hidden';

        const showFullBtn = document.createElement('button');
        showFullBtn.type = 'button';
        showFullBtn.className = 'comment-link-btn';
        showFullBtn.textContent = 'Compare with full diff';
        showFullBtn.addEventListener('click', () => {
          state.interdiffOnly = false;
          render();
          announce('Showing full Round 2 diff (6 lines).');
        });

        collapsedBar.append(noteText, showFullBtn);
        els.diffHost.appendChild(collapsedBar);
      } else {
        ROUND2_FULL_LINES.forEach((line) => {
          els.diffHost.appendChild(
            createDiffRow({
              num: line.num,
              sign: '+',
              kind: 'add',
              tokens: line.tokens,
              clickable: false,
              showBugCue: false,
            })
          );

          if (state.comment && state.comment.line === line.num) {
            els.diffHost.appendChild(createCommentCard(state.comment, 'round2'));
          }
        });
      }
    }

    function render() {
      demoRoot.dataset.demoStep = state.step;

      let currentCrumb = 1;
      if (state.step === 'round1' && state.comment) currentCrumb = 2;
      else if (state.step === 'waiting') currentCrumb = 2;
      else if (state.step === 'round2') currentCrumb = 3;
      else if (state.step === 'approved') currentCrumb = 4;

      els.crumbs.forEach((crumb) => {
        const idx = Number(crumb.dataset.stepCrumb);
        crumb.classList.toggle(
          'is-done',
          idx < currentCrumb || (state.step === 'approved' && idx === 4)
        );
        crumb.classList.toggle(
          'is-current',
          idx === currentCrumb && state.step !== 'approved'
        );
      });

      if (els.inboxCount) {
        els.inboxCount.textContent = state.step === 'round1' || state.step === 'round2' ? '1' : '0';
      }
      if (els.groupLabel) {
        els.groupLabel.textContent =
          state.step === 'waiting'
            ? 'Waiting on agent'
            : state.step === 'approved'
              ? 'Approved'
              : 'Needs your review';
      }
      if (els.sidebarRound) {
        els.sidebarRound.textContent =
          state.step === 'round2' || state.step === 'approved' ? 'Round 2' : 'Round 1';
      }

      if (els.statusPill && els.statusText) {
        els.statusPill.className = 'demo-status-pill';
        if (state.step === 'waiting') {
          els.statusPill.classList.add('is-waiting');
          els.statusText.textContent = 'Waiting on agent';
        } else if (state.step === 'approved') {
          els.statusPill.classList.add('is-approved');
          els.statusText.textContent = 'Approved';
        } else {
          els.statusPill.classList.add('is-needs-review');
          els.statusText.textContent = 'Needs review';
        }
      }

      if (els.roundBadge) {
        els.roundBadge.textContent =
          state.step === 'round2' || state.step === 'approved' ? 'Round 2' : 'Round 1';
      }
      if (state.step === 'round2' || state.step === 'approved') {
        if (state.interdiffOnly) setDiffstat(1, 1);
        else setDiffstat(6, 0);
      } else {
        setDiffstat(6, 0);
      }

      if (els.quickCommentBtn) {
        els.quickCommentBtn.hidden =
          state.step !== 'round1' || Boolean(state.comment) || state.composerLine === 2;
      }

      if (els.requestChangesBtn) {
        const canRequest = state.step === 'round1' && Boolean(state.comment);
        els.requestChangesBtn.disabled = !canRequest;
        els.requestChangesBtn.classList.toggle('is-cta', canRequest);
      }

      if (els.approveBtn) {
        const canApprove = state.step === 'round2';
        els.approveBtn.disabled = !canApprove;
        els.approveBtn.classList.toggle('is-cta', canApprove);
      }

      const showInterdiff = state.step === 'round2' || state.step === 'approved';
      if (els.interdiffWrap) {
        els.interdiffWrap.hidden = !showInterdiff;
      }
      if (els.interdiffToggle) {
        els.interdiffToggle.setAttribute('aria-checked', String(state.interdiffOnly));
      }

      if (els.hint) {
        if (state.step === 'round1') {
          els.hint.textContent = state.comment
            ? 'Comment saved privately. Click Request changes to send feedback to the agent.'
            : 'Click line 2 (or any line) to catch the off-by-one bug.';
        } else if (state.step === 'waiting') {
          els.hint.textContent = 'Agent is reading your feedback and submitting Round 2...';
        } else if (state.step === 'round2') {
          els.hint.textContent = state.interdiffOnly
            ? 'Round 2 interdiff: intraline highlight on page → (page - 1), anchored under your comment.'
            : 'Full Round 2 diff: toggle Only changes since round 1 to isolate the fix.';
        } else {
          els.hint.textContent = 'Round 2 approved and locked to snapshot digest 8f3a9c12e4b1.';
        }
      }

      if (els.toast) {
        els.toast.hidden = state.step !== 'waiting';
      }
      if (els.approvedBanner) {
        els.approvedBanner.hidden = state.step !== 'approved';
      }

      renderDiff();
    }

    function appendToastLine(prefix, text, tone) {
      if (!els.toastLines) return;
      const line = document.createElement('div');
      line.className = `toast-line is-${tone}`;

      const pre = document.createElement('span');
      pre.className = 'toast-prefix';
      pre.textContent = prefix;

      const body = document.createElement('code');
      body.textContent = text;

      line.append(pre, body);
      els.toastLines.appendChild(line);
    }

    function transitionToRound2() {
      clearWaitTimers();
      state.step = 'round2';
      state.interdiffOnly = true;
      render();
      announce(
        'Round 2 ready. Showing only changes since round 1 with intraline word highlight and your comment anchored above the fix.'
      );
      els.approveBtn?.focus();
    }

    function triggerRequestChanges() {
      if (state.step !== 'round1' || !state.comment) return;
      clearWaitTimers();
      state.composerLine = null;
      state.step = 'waiting';
      render();

      if (els.toastLines) {
        els.toastLines.textContent = '';
      }
      announce('Changes requested. Agent is reading feedback and preparing Round 2.');

      const commentLine = state.comment.line;

      if (reducedMotion.matches) {
        appendToastLine('$', 'review-desk feedback 1 --json   # exit 3 · 1 comment', 'cmd');
        appendToastLine('●', `Claude Code fixing src/pagination.js:${commentLine}`, 'agent');
        appendToastLine(
          '$',
          'review-desk submit --review 1 --summary "Use (page - 1) * pageSize"',
          'ok'
        );
        state.waitTimers.push(setTimeout(transitionToRound2, 450));
        return;
      }

      appendToastLine('$', 'review-desk feedback 1 --json   # exit 3 · 1 comment', 'cmd');
      state.waitTimers.push(
        setTimeout(() => {
          appendToastLine('●', `Claude Code fixing src/pagination.js:${commentLine}...`, 'agent');
        }, 520)
      );
      state.waitTimers.push(
        setTimeout(() => {
          appendToastLine(
            '$',
            'review-desk submit --review 1 --summary "Use (page - 1) * pageSize"',
            'ok'
          );
        }, 1100)
      );
      state.waitTimers.push(setTimeout(transitionToRound2, 1750));
    }

    function triggerApprove() {
      if (state.step !== 'round2') return;
      clearWaitTimers();
      state.step = 'approved';
      render();
      announce('Review #1 approved with digest 8f3a9c12e4b1. Agent can finish.');
      els.replayBtn?.focus();
    }

    function replayDemo() {
      clearWaitTimers();
      state.step = 'round1';
      state.composerLine = null;
      state.comment = null;
      state.interdiffOnly = true;
      render();
      announce('Demo reset to Round 1.');
      els.quickCommentBtn?.focus();
    }

    els.quickCommentBtn?.addEventListener('click', () => openComposer(2));
    els.requestChangesBtn?.addEventListener('click', triggerRequestChanges);
    els.approveBtn?.addEventListener('click', triggerApprove);
    els.skipWaitBtn?.addEventListener('click', transitionToRound2);
    els.replayBtn?.addEventListener('click', replayDemo);

    els.interdiffToggle?.addEventListener('click', () => {
      state.interdiffOnly = !state.interdiffOnly;
      render();
      announce(
        state.interdiffOnly
          ? 'Showing only changes since round 1.'
          : 'Showing full Round 2 diff.'
      );
    });

    demoRoot.addEventListener('keydown', (event) => {
      if (event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLInputElement) {
        return;
      }
      if ((event.metaKey || event.ctrlKey) && event.shiftKey) {
        const key = event.key.toLowerCase();
        if (key === 'r' && state.step === 'round1' && state.comment) {
          event.preventDefault();
          triggerRequestChanges();
        } else if (key === 'a' && state.step === 'round2') {
          event.preventDefault();
          triggerApprove();
        } else if (key === 'i' && (state.step === 'round2' || state.step === 'approved')) {
          event.preventDefault();
          state.interdiffOnly = !state.interdiffOnly;
          render();
          announce(
            state.interdiffOnly
              ? 'Showing only changes since round 1.'
              : 'Showing full Round 2 diff.'
          );
        }
      }
    });

    render();
  }

  // Accessible code tabs with roving arrow keys, hidden="until-found", and Copy
  document.querySelectorAll('[data-tabs]').forEach((container) => {
    const tabs = Array.from(container.querySelectorAll('[role="tab"]'));
    const panels = Array.from(container.querySelectorAll('[role="tabpanel"]'));
    const copyButton = container.querySelector('[data-copy-active]');
    const statusRegion = container.parentElement?.querySelector('[data-copy-status]');

    function selectTab(nextTab, { focus = false, scroll = true } = {}) {
      const nextIndex = tabs.indexOf(nextTab);
      if (nextIndex === -1) return;

      tabs.forEach((tab, index) => {
        const selected = index === nextIndex;
        tab.setAttribute('aria-selected', String(selected));
        tab.tabIndex = selected ? 0 : -1;
      });

      panels.forEach((panel, index) => {
        const selected = index === nextIndex;
        if (selected) {
          panel.removeAttribute('hidden');
        } else {
          panel.setAttribute('hidden', 'until-found');
        }
      });

      if (focus) {
        nextTab.focus();
      }
      const tablist = nextTab.parentElement;
      if (scroll && tablist && tablist.scrollWidth > tablist.clientWidth) {
        nextTab.scrollIntoView({ block: 'nearest', inline: 'nearest', container: 'nearest' });
      }
    }

    const platformTab = activeDownload.tabId
      ? tabs.find((tab) => tab.id === activeDownload.tabId)
      : null;
    if (platformTab && detectedPlatform !== 'macos') {
      selectTab(platformTab, { focus: false, scroll: false });
    }

    tabs.forEach((tab, index) => {
      tab.addEventListener('click', () => selectTab(tab));
      tab.addEventListener('keydown', (event) => {
        let nextIndex = null;
        if (event.key === 'ArrowRight') nextIndex = (index + 1) % tabs.length;
        else if (event.key === 'ArrowLeft') nextIndex = (index - 1 + tabs.length) % tabs.length;
        else if (event.key === 'Home') nextIndex = 0;
        else if (event.key === 'End') nextIndex = tabs.length - 1;

        if (nextIndex !== null) {
          event.preventDefault();
          selectTab(tabs[nextIndex], { focus: true });
        }
      });
    });

    panels.forEach((panel, index) => {
      panel.addEventListener('beforematch', () => {
        if (tabs[index]) selectTab(tabs[index]);
      });
    });

    if (copyButton) {
      let resetTimer = null;
      copyButton.addEventListener('click', async () => {
        const activePanel = panels.find((panel) => !panel.hasAttribute('hidden'));
        const source = activePanel?.querySelector('[data-copy-source]');
        if (!source) return;

        const rawText = source.innerText.trim().replace(/^\$\s+/gm, '');

        try {
          await navigator.clipboard.writeText(rawText);
          copyButton.textContent = 'Copied';
          if (statusRegion) statusRegion.textContent = 'Copied snippet to clipboard.';
        } catch {
          copyButton.textContent = 'Select text';
          if (statusRegion) statusRegion.textContent = 'Clipboard unavailable; select text to copy.';
        }

        clearTimeout(resetTimer);
        resetTimer = setTimeout(() => {
          copyButton.textContent = 'Copy';
          if (statusRegion) statusRegion.textContent = '';
        }, 1800);
      });
    }
  });
})();
