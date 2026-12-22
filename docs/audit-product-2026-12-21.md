# Shared-core and product readiness audit — 2026-12-21

Scope: prepared dev commit `892925e`; shared Rust core and tests. Native Mac UI, web UI, Tauri and packaging are separate workstreams. This report is not release approval. No main/release merge is authorized.

## Verified baseline

`make check` passed on the local macOS host: formatting, clippy with warnings denied, and all Rust tests. This does not establish Windows or Linux installed-app acceptance.

- `tests/migrations.rs`: fresh and upgraded schemas agree, v1/v5 history survives upgrade to v6, failed migrations roll back, newer schemas are refused, and incomplete backup files prevent migration. Backups use SQLite `VACUUM INTO`, not a raw copy of a live database.
- `tests/setup.rs`: preview makes no writes; repeated setup is stable; stale previews and foreign MCP entries are preserved; Unicode paths, symlink boundaries and multi-repository Codex configuration have coverage. Writes are atomic per file, not across the whole setup operation; errors explicitly acknowledge partial setup.
- `tests/capture.rs` and `tests/review_loop.rs`: unborn and detached HEAD, explicit comparison base, staged/unstaged edits, renames, binary files, CRLF and unresolved conflicts have coverage. Repository diff helpers are not executed. Historical review data remains usable without its original repository.
- `tests/export_retention.rs`: JSON export includes captured text, comments and evidence, refuses overwriting an existing file; deletion removes a review and its dependent rows. Export is a disclosure of captured source, not merely a summary.
- `src/store.rs`: platform-specific default database paths and a five-second SQLite busy timeout exist. Unix file permissions have tests; Windows ACL behavior needs native verification.
- `src/snapshot.rs`: 300 changed files maximum and 512 KiB per captured text version; `src/git.rs` has a 256 KiB new-file preview limit and 8 MiB Git output cap. Limits are deliberate safety boundaries, not demonstrated responsiveness targets.

No runtime patch was made: the following issues need focused reproductions or product decisions rather than an untested change during audit.

## Prioritized backlog and acceptance criteria

### P1 — Consistent, recoverable export

Code inspection: `Store::export_review` loads the review and each round through separate reads without an enclosing read transaction. A concurrent writer can change data between reads. This is a concurrency risk, not a reproduced corruption incident. `main::export_review` writes directly to a newly created destination; write failure can leave a partial JSON file, and success is printed without a durability sync.

Acceptance: a deterministic two-connection test proves export represents one database snapshot while another connection changes comments or rounds. Injected output failure must not leave a final file that appears complete; success follows completed writes and the chosen durability guarantee. Preserve no-overwrite semantics and private permissions. Do not describe JSON export as a restorable backup until a supported restore/import contract exists.

### P1 — Recovery and retention contract

Verified: migration backups persist next to the database, and deletion checks logical row removal. Deleting a review does not remove prior migration backups or exported copies. The current checks do not establish physical erasure from storage, filesystem snapshots or backups.

Acceptance: user-facing deletion language distinguishes active-database removal from external copies. Provide a documented, tested recovery procedure using a preserved backup, including app shutdown, database sidecars, version compatibility and verification before replacement. Exercise locked/read-only database, full disk and interrupted migration failures with actionable recovery text and no loss of existing reviews. Never automatically remove user exports.

### P1 — Installed onboarding and agent handoff parity

Passing Rust setup tests are insufficient proof that a desktop launch and shell-launched agent share the same database and executable on all operating systems.

Acceptance on each supported platform: fresh install without a developer checkout; preview and apply setup; submit from the configured agent; see the same inbox in the app; comment, revise and approve; restart both; remove only the managed MCP entry. Include spaces and Unicode in user/repository paths, moved installation, missing Git, and existing agent configuration. Record executable path, database path, OS/architecture and artifact commit for every result.

### P2 — Large review usefulness and error recovery

Acceptance: boundary fixtures at 300/301 files and at each byte cap yield clear, consistent explanations in every UI. Omitted content must be visible before approval. Measure capture time, memory, selection latency and cancellation on representative repositories; choose published targets only after measurement. Offer concrete guidance for submitting a smaller change with an explicit comparison base. Raising limits without profiling is not a fix.

### P2 — Git workflow discoverability

Existing coverage supports multiple useful local workflows, but source inspection cannot demonstrate that users choose the correct base or understand what was captured.

Acceptance: installed-app scenarios for a committed feature branch, dirty working tree, detached HEAD, worktree, merge conflict and unavailable original repository. Show the comparison base and explain refresh/revision behavior before approval. Verify missing base objects and Git failures preserve prior review history and user drafts. Keep explicit local review approval distinct from remote PR approval or merge permission.

## Platform release gates

All three platforms require an install-to-review-to-revision-to-export-to-delete acceptance record from the actual distributed artifact, database upgrade with a preserved old fixture, restart persistence, keyboard navigation and accessible errors. CI compilation alone cannot satisfy these gates.

- macOS: supported OS/architectures, signing and notarization, first-launch quarantine behavior, bundled CLI and agent setup, upgrades preserving history.
- Windows: supported x64/ARM64 claims backed by corresponding installed tests, signing/SmartScreen disposition, paths and native shell quoting, installer upgrades, database file access, and uninstall retention behavior.
- Linux: explicitly named supported distributions/architectures and package formats, desktop runtime dependencies, launch and CLI discovery, XDG data location, permissions, upgrade/uninstall retention behavior.

Do not advertise full three-platform support until these records exist. Unsupported combinations should be labeled clearly. This audit did not run platform installers or verify signing, native accessibility or Linux desktop integration.

## Unresolved user-value opportunities — research, not validated demand

The strongest existing value is persistent human review of agent changes with revision history and feedback. The unanswered question is whether this saves enough reviewer effort beyond a normal diff/PR workflow to justify another inbox.

Proposed research: observe several target users completing the same real review with their current tool and Review Desk. Record setup completion, time to first useful comment, missed changes, successful agent revision and repeat use. Ask where review happens (local before commit versus remote PR) and who consumes exports. These observations should decide whether team handoff, remote integrations or richer exports deserve investment; they are not authorization to build collaboration infrastructure or contact customers.

Near-term product acceptance: a new user can explain what is being reviewed, what remains unread, why approval is blocked, and how their feedback returns to the agent without reading implementation documentation. A successful tutorial is useful evidence of mechanics, not evidence of willingness to adopt or pay.
