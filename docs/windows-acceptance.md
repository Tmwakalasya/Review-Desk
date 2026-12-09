# Windows acceptance checklist

- [ ] WebView2 Runtime is available.
- [ ] Frontend typecheck, build, and tests pass.
- [ ] Rust tests and the Tauri backend check pass.
- [ ] The NSIS installer installs for the current user without elevation.
- [ ] A local Git submission appears in the inbox.
- [ ] Unified and side-by-side modes preserve files, rounds, drafts, comments,
      and old/new line coordinates.
- [ ] Comment, viewed, request-changes, approve, and delete-comment operations
      retain the selected round and reject stale rounds.
- [ ] Restarting uses `%LOCALAPPDATA%\Review Desk\reviews.db`.
- [ ] `REVIEW_DESK_DB` selects the same database for CLI and desktop app.
- [ ] Uninstall leaves the user database intact.
- [ ] The unsigned-installer warning is understood before distribution.

Record Windows version, architecture, WebView2 version, installer filename, and
reproduction steps for failures. Signing, auto-update, and WinGet are outside
this milestone.
