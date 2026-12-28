# Privacy and local data

This page describes the Review Desk v0.10.0 implementation (including the
signed v0.10.0 macOS release, unsigned Windows/Linux previews, and multi-arch
CLI binaries) and release metadata. Review Desk is local-first:
reviews are stored in a local SQLite database and the review loop does not
require an account or Review Desk server.

## What is stored locally

On macOS, the default database is exactly:

```text
~/Library/Application Support/Review Desk/reviews.db
```

On Windows, the default database is `%LOCALAPPDATA%\Review Desk\reviews.db`, and
on Linux it is `~/.local/share/review-desk/reviews.db`. The CLI and desktop apps
share that file. `REVIEW_DESK_DB` overrides the default with
another database path, and `review-desk db` prints the path currently selected.
The database contains review metadata, comments, patches, and the captured text
for submitted changes; it can therefore contain source code.

## Export and retention

Review Desk does not automatically expire or upload review data. Reviews remain
in the selected database until a human explicitly deletes them. The database
path is printed by `review-desk db`; `REVIEW_DESK_DB` selects a different path.

Export one review as versioned, machine-readable JSON:

```sh
review-desk export REVIEW_ID --output /path/to/review.json
```

The export includes review metadata, every round, captured file text and
patches, comments, and evidence. It is sensitive and is created without
overwriting an existing file. Without `--output`, JSON is written to stdout.

Deletion of stored review data is intentionally not exposed through the agent-reachable CLI or MCP server. In the macOS, Windows, and Linux desktop apps, a human reviewer can permanently delete an individual review through the confirmed **Delete Review…** action (which cascades rounds, captured files, comments, and evidence in SQLite); for full database removal, use the host operating system with the backup/WAL caveats below.

This is logical database deletion, not a forensic secure-erase guarantee.
SQLite upgrade backups (`reviews.db.v*.backup`), WAL/journal sidecars,
filesystem snapshots, and exported files may retain copies and must be handled
separately by the user or operating system.

The `report` command writes a standalone HTML report. With `--output FILE`, it
writes the report to that exact new file. Without `--output`, it writes to the
operating system temporary directory as `review-desk-<review-id>.html` (the
exact temporary-directory prefix is OS-controlled). Reports contain the
captured review content.

Project setup can also write or update the Review Desk instruction block in the
repository's `AGENTS.md` and/or `CLAUDE.md`. With `--mcp`, it can also update
the repository's `.mcp.json` (Claude Code) and the Review Desk block in
`~/.codex/config.toml` (Codex); `--remove-mcp` removes only Review Desk's
entry/block. With the relevant opt-in flags it
can update Claude Code's settings file: `$CLAUDE_CONFIG_DIR/settings.json`, or
`~/.claude/settings.json` when that variable is not set. Those files are not
Review Desk's database and are not removed by deleting the app.

If `--require-approval` is enabled, the optional Claude Code SessionStart hook
appends `export REVIEW_DESK_SESSION=...` to the `CLAUDE_ENV_FILE` path supplied
by Claude Code. The location and retention of that environment file are owned
by Claude Code and are **UNVERIFIED** here. The app's screenshot mode also
writes a PNG only when the user supplies an explicit `--snapshot FILE` path.

The app stores display and notification preferences in macOS `UserDefaults`.
The OS-managed on-disk location of those preferences is **UNVERIFIED** here.

## Uninstall and deletion

The signed v0.10.0 macOS release is a zip (or Homebrew cask) containing an app
and CLI; the repository has no dedicated macOS uninstaller. Moving
`Review Desk.app` to the Trash (or uninstalling via Homebrew) removes the app
bundle only. On Windows and Linux, uninstalling the v0.10.0 unsigned preview
installer/package removes the installed binaries only. Uninstalling on any
platform does not remove the default database, a database selected with
`REVIEW_DESK_DB`, reports, a CLI copied to `~/.local/bin`, repository instruction
files, or Claude Code settings. Whether macOS removes notification permission
records when the app is removed is **UNVERIFIED**.

Before removing a database, quit the desktop app (closing its window is not
quitting), stop MCP servers, agent hooks and CLI processes using it, and verify
the exact path with `review-desk db` in the intended environment. Preserve a
recovery copy if needed; see [database recovery](recovery.md) for SQLite sidecars
and verification. Once all users of the database have stopped, remove the
selected database and its matching `-wal`, `-shm`, and `-journal` files together.
Do not remove sidecars from a database you intend to keep: they can contain
committed data needed for recovery.

Migration backups (`<database>.vN.backup`) persist without automatic expiry;
an existing valid backup is reused rather than refreshed. Removing the active
database or a review does not remove those backups. Inventory and separately
delete unwanted backups, JSON exports, HTML reports, recovery copies, and copies
in filesystem backup/sync services. This does not guarantee forensic erasure.
Delete generated reports from the temporary directory or their explicit output
paths. Custom databases selected with `REVIEW_DESK_DB` require the same separate
cleanup.

Do not delete a repository's
`AGENTS.md`, `CLAUDE.md`, or Claude settings wholesale: remove only the
Review Desk instruction block or the Review Desk permission/hooks, preserving
the rest of those user-owned files. The release does not provide an automatic
cleanup or CLI delete command; use `review-desk export` for JSON export.

## Network, telemetry, and diagnostics

**Metrics are off by default.** If the user explicitly runs
`review-desk metrics enable`, Review Desk stores a local-only ledger of fixed
metadata events: activation, review-loop actions, and command failures. Each
event contains only its allowlisted name, timestamp, app version, and broad
platform. It never stores source, diffs, comments, filenames, repository
names, secrets, review IDs, or other content, and this release has no network
client or upload path.

Use `review-desk metrics status` to inspect the setting and count,
`review-desk metrics disable` to stop new events, or
`review-desk metrics delete` to delete all local metrics and disable collection.
Metrics are automatically pruned after 90 days. Disabling does not delete
existing metrics; use the explicit delete command for that.

The inspected v0.10.0 source contains no Review Desk network client, automatic
upload path, or update-check implementation (the optional local browser UI binds
strictly to `127.0.0.1` and serves bundled offline assets with no outbound
requests). `review-desk evidence import-github` reads only a local JSON file
fetched externally by the user and makes no network requests.
The shipped binaries' behavior is **UNVERIFIED** beyond that source review for:

- automatic update checks;
- crash-report submission by macOS or another host component; and
- network behavior introduced by future builds or local security software.

The app has a user-invoked “Report a problem” link that opens this URL in the
default browser:
`https://github.com/Tmwakalasya/Review-Desk/issues/new`. Review Desk does not
attach source, diffs, comments, filenames, repository names, or diagnostics to
that link. The browser and GitHub handle any request after the user clicks it;
their collection is outside Review Desk's implementation.

