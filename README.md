<img src="docs/assets/icon-180.png" width="90" height="90" alt="Review Desk logo">

# Review Desk

[![CI](https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml/badge.svg)](https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml)

## Human approval for coding-agent work

Review Desk is a local-first approval checkpoint between coding agents and
your codebase. It captures the exact working-tree changes, lets a human review
and annotate them, and sends structured feedback back to the agent.

It is built for individuals and teams using coding agents who need a clear
answer to: what changed, what evidence supports it, and who approved it?

**Website:** https://tmwakalasya.github.io/Review-Desk/ · Built by
[Tuntufye Mwakalasya](https://github.com/Tmwakalasya)

### Product status

- **macOS:** v0.8.0 release candidate; signed and notarized release pending publication
- **Windows:** development preview; not yet a supported release
- **Core, CLI, local review loop, and MCP:** free and MIT-licensed
- **Commercial direction:** evidence, enforcement, team workflows, hosting, and support

Review Desk is being developed as product infrastructure for agent-assisted
software teams, not as a hosted replacement for GitHub or your existing code
review system.

An agent finishes a task and submits it for review. You read the diff, comment
on lines, and approve or request changes. The agent reads your feedback as
Markdown, fixes it, and submits the next round. You then see only what changed
since you last looked.

There are three ways in, all on the same Rust core and database: the native Mac
app, a Windows development preview, and the `review-desk` command that agents
use. Windows build and acceptance instructions are in
[docs/windows.md](docs/windows.md).

![Round 2 of a review: only what changed since round 1, with the earlier comment beside the fix](docs/review-round-2.png)

## Why not just have the agent open a pull request?

- **Nothing is pushed.** Review Desk reads your local working copy. The agent
  never needs push access, and half-finished work never reaches your team's
  review queue.
- **The agent waits for you.** It blocks on `review-desk feedback` until you
  decide, then gets every comment with the code it's about.
- **Round 2 is just the fix.** Rounds are compared with each other, with no
  force-push noise, and your earlier comments sit next to the lines they were
  about.

When you're happy, commit and open the pull request as usual. Review Desk is the
loop between you and the agent; the pull request is for your team.

## Open core and commercial direction

The core review loop remains free and MIT-licensed, including the Rust core,
CLI, local desktop workflow, and MCP interface. Future commercial offerings
are planned around the operational needs of teams: review evidence and audit
records, enforcement controls, team workflows, hosted options, and support.

Pricing and hosted services are not part of this release.

## Install

**Download:** the [v0.8.0 release](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0)
has the signed app and `review-desk` command for Apple silicon Macs (macOS 15+).
Windows installers are not yet published.
The app is signed with Developer ID and notarized by Apple.

1. Unzip the download, move **Review Desk.app** to **Applications**, and open it.
2. Choose **Try a sample review** to learn the comment → revision → approval loop.
3. Choose **Set up my project**, select a Git folder and your coding agent, then
   preview and apply the instruction changes.
4. Paste the handoff prompt into a fresh agent session in that project and give
   it a task. Its submission will appear in your inbox.
5. Enable **Review Desk → Settings → Notifications → Notify me when a review is ready** if you
   want macOS alerts. The Dock badge counts reviews awaiting your decision.

The app includes the CLI and configures its path for your agent. Manual PATH
setup is optional; `INSTALL.txt` also covers terminal-only use.

**Build from source:** macOS requires macOS 15+, Rust, Cargo, Git, and the Xcode
command-line tools. Windows requirements are in [docs/windows.md](docs/windows.md).

```sh
cargo fetch --locked          # downloads the pinned Rust dependencies
make app                      # builds build/Review Desk.app
make demo                     # opens the app on sample reviews
cargo install --path . --locked # optional: put review-desk on PATH
```

## Guided setup

The v0.8.0 app includes a first-run welcome screen and a guided project setup.

- **Try a sample review** walks through reading a diff, adding a comment,
  requesting changes, comparing a simulated second round, and approving it.
  It uses the real review controls with a separate temporary database; no agent
  or account is needed. Exiting the tutorial removes its sample data.
- **Set up my project** lets you choose a Git folder and Claude Code, Codex, or
  both. Preview the exact instruction-file changes before applying them.
  Existing instructions are preserved, and changed previews must be reviewed
  again. The app uses its bundled CLI by absolute path, so no PATH setup is
  required. Commands also name the app’s database so agent submissions return
  to the same inbox. Move the app to its permanent location before setup; repeat setup
  if you move it later.
- Setup confirms the CLI and instruction files, then waits for a new review or
  round from that project to verify the connection. Start a new agent session
  after setup so it reads the updated instructions. Agent permissions remain
  unchanged; the agent may ask before running the bundled command.
- Skip the welcome screen or replay it through **Review → Getting Started**.
  Existing users with reviews go directly to their inbox.

For terminal users, setup is also available as an idempotent command:

```sh
review-desk init --agent both --preview --json  # inspect without writing
review-desk init --agent both                  # apply to the current Git repo
```

Use `--repo PATH` for another repository, or `--agent claude` / `--agent codex`
for just one agent. `--command /absolute/path/to/review-desk` embeds a specific
CLI path. App-generated instructions contain local app and database paths; use
the CLI with its default command for portable instructions in a shared project.
Setup changes only `CLAUDE.md` and/or `AGENTS.md` by default.
Pass `--mcp` to preview and install the agent connection as well: Claude Code
uses the project `.mcp.json`, while Codex uses the Review Desk block in
`~/.codex/config.toml`. Both entries include the exact CLI command and an
explicit repository allowlist. Run `--remove-mcp` to remove only Review Desk's
entry/block while preserving unrelated settings; preview it first with
`--preview --json`.
`--require-approval` adds the approval hooks described below to Claude Code's
user settings.
`--allow-claude` explicitly adds the `review-desk` permission to Claude Code's
user settings; it requires the normal command on PATH. The app never changes
those global permissions. An I/O failure between files can leave part of setup
applied; the error says so, and rerunning safely completes the remaining files.

### Require approval before Claude Code finishes

Optional approval hooks. In setup, turn on **Require approval before Claude Code finishes**, or
run `review-desk init --agent claude --require-approval`. This adds two hooks
to Claude Code's user settings (`~/.claude/settings.json`), so they apply to
every project:

- **SessionStart** runs `review-desk hook session-start`, which exports the
  session's ID as `REVIEW_DESK_SESSION`. `review-desk submit` records it on
  each round.
- **Stop** runs `review-desk hook stop`. While the latest round of an open
  review was submitted by this session, the hook sends the session back when
  it tries to finish: it is told to wait with `review-desk feedback ID --wait
  90`, or to address the requested changes and submit again. Once the review
  is approved or closed, it finishes normally.

The hook asks the agent to keep going; it can't force it. If the agent stops
anyway, for example because you told it to stop after submitting, Claude Code
ends the turn after 9 consecutive Stop-hook blocks (its
`CLAUDE_CODE_STOP_HOOK_BLOCK_CAP` setting raises that limit).

Sessions that never submitted a review are never held, and a later session
that submits the next round takes the review over. The hooks fail open: if
the database can't be read, the session finishes. Press Esc in Claude Code to
interrupt at any time; Claude Code doesn't run Stop hooks on an interrupt.
While a review waits for you, the agent runs waits of up to 90 seconds; each
wait checks the database every two seconds and returns as soon as you decide.
Running setup again updates the hooks in place (for example after moving the
app). To remove them, delete the two `review-desk ... hook` entries from the
settings file. Not available on Windows yet.

Other agents can record session ownership by setting `REVIEW_DESK_SESSION`
before `review-desk submit`; automatic Stop-hook enforcement is Claude Code only.
The gate checks submitted reviews, so it does not force an agent to submit work
or prevent you from interrupting it. See the
[Claude Code hook reference](https://code.claude.com/docs/en/hooks#stop).

### MCP stdio server

The agent-facing MCP server exposes `review.submit`, `review.status`,
`review.feedback`, `review.resubmit`, and `review.evidence`. It never exposes approval, verdict, or
audit-history mutation tools. Start it with an explicit repository allowlist:

```sh
review-desk mcp --repo-root /absolute/path/to/repository
```

Multiple `--repo-root` values are allowed. The server rejects repositories
outside that list, rejects unknown tool arguments, limits each JSON-RPC message
to 1 MiB, and applies a 30-second request deadline (override with
`--timeout-ms`). `review.status` returns redacted status metadata only and never
exposes undecided private comments. Write tools require an idempotency key;
resubmission also requires the expected current round, so a delayed agent write
is rejected after another round arrives. Run `review-desk init --mcp` (with
`--preview --json` first to inspect) to generate the exact Claude Code and Codex
MCP configuration for a repository.

`review.evidence` records the snapshot digest, provider, check, result, start and
finish times, provenance, and optional run ID. Agent-reported evidence is always
shown as unverified; evidence from an earlier round is shown as stale after a
resubmission. The Mac app and `review-desk show` display these records.

### Optional dependency checks

For a manifest or lockfile change, open **Evidence** in the Mac app or run
`review-desk evidence show ID`. Deadcheck runs as a separate Go executable.
Network access is off by default. Choosing **Allow once and scan** or running
`review-desk evidence run ID --allow-network` permits registry and OSV lookups
that can disclose private package names and versions, including the base revision.
A project can forbid lookups. Only explicit project rules make incomplete
coverage or new critical advisories block human approval in Review Desk.
Agent-reported checks cannot satisfy these rules.

See [setup, privacy controls, limits and screenshots](docs/deadcheck/implementation.md)
and the [example project rules](docs/deadcheck/project-policy.example.toml).

**Upgrading from earlier versions:** the first database open upgrades it to
schema v7 to record session ownership, snapshot digests, check evidence, local
opt-in metrics, multi-line comment ranges and dependency evidence. Review Desk keeps a versioned
backup alongside the database before upgrading; existing reviews, rounds,
comments, and captured files are preserved. Older app/CLI versions cannot open
a v7 database, so update both together. Project setup uses the CLI bundled
inside the app.

Run `make check` for Rust checks and `make check-app` for native onboarding tests.
Both use the local Rust dependencies. `make app` builds the complete app bundle.
For a fresh local trial without touching your regular reviews:

```sh
trial_dir=$(mktemp -d /tmp/review-desk-trial.XXXXXX)
open -n "build/Review Desk.app" --args --db "$trial_dir/reviews.db"
```

### Notifications and Dock badge

Open **Review Desk → Settings → Notifications**, or use **Settings…** in the
inbox and select **Notifications**, to enable macOS notifications. New reviews
and revisions produce an alert with the agent, project, and title; clicking it
opens the review. The initial inbox load is quiet,
so reopening the app does not replay old submissions. Notification delivery also
depends on your macOS notification settings and Focus mode.

The Dock badge counts reviews awaiting a decision. Approving, requesting changes,
or closing a review removes it from the count; reading it does not. The badge can
be turned off independently in Settings. Tutorial reviews never trigger alerts
or count toward the badge.

Closing the window leaves the app running and checking for submissions. Click
its Dock icon to reopen it. **Quit (⌘Q)** stops notifications until the app is
opened again; this version does not launch automatically at login.

## The Mac app

**New in 0.5.0:** syntax highlighting and **Settings → Appearance** with System, Studio
(light), and Midnight (dark). The choice persists, and highlighting can be
turned off independently. Common source languages are detected by filename;
unknown languages, files over 256 KiB, and lines over 10,000 UTF-16 code units
stay plain text. Highlighting uses the full stored before/after versions, including
when comparing review rounds. It runs locally using bundled highlight.js 11.12.0
([license and source](app/Sources/ReviewDesk/Resources/Syntax/README.txt)).

Use **Unified / Side by side** controls above each diff, with
the layout choice remembered. Narrow panes show a unified diff until there is
room for both versions. **Show more lines** reveals up to 20 unchanged lines at
a time from the stored snapshot; **Collapse context** hides them again. Comments
retain their original version and line number, including on revealed context.
These controls work for both full diffs and comparisons between review rounds.

Three columns: the inbox (grouped by who has to act next), the review (request,
what to look for, the agent's summary, rounds, files), and the diff.

- Hover a line and click **+** to comment on it, or **Shift-click** another line
  to comment on a multi-line range; comments appear beneath the commented lines.
- Press **⌘F** to search within the diff, jump between hunks with **⌥⌘↓ / ⌥⌘↑**,
  and expand auto-collapsed lockfiles or generated files on demand.
- From round 2 on, **Only changes since round N** shows just the agent's new
  work, with your earlier comments placed next to the code they were about.
- **Request changes** sends your comments to the agent; **Approve** accepts the
  round. Agents that are waiting pick the decision up within seconds.
- Right-click a review in the inbox (or use **Review → Delete Review…**) to
  permanently delete a review from your local database.
- The app checks the database every two seconds, so new submissions appear on
  their own.

| Shortcut | Action |
| --- | --- |
| ⌘] / ⌘[ | Next / previous file |
| ⌥⌘↓ / ⌥⌘↑ | Next / previous hunk |
| ⌘F | Find in diff |
| ⇧⌘V | Mark file viewed |
| ⇧⌘I | Only changes since last round |
| ⇧⌘C | Comment on file |
| ⌘↩ | Add the comment you are writing |
| ⇧⌘R | Request changes |
| ⇧⌘A | Approve |

![Commenting on a line, then requesting changes](docs/review-comment.png)

## The loop

```sh
# Agent, from the repository it changed:
review-desk submit --title "Keep drafts" \
    --request "Don't lose my draft when I switch rooms" \
    --summary "Saved drafts per room; added a test" \
    --look-for "The draft comes back after switching"
review-desk feedback 1 --wait 90           # exit 4 = still waiting: run again

# You:
review-desk list
review-desk show 1 --diff
review-desk comment 1 --file src/drafts.ts --line 42 "Clear the draft after sending"
review-desk request-changes 1 "Also add a test for two rooms"

# Agent, after fixing:
review-desk submit --review 1 --summary "Cleared on send; added the test"

# You:
review-desk interdiff 1                    # only what changed since round 1
review-desk approve 1 --round 2            # say which round you read
```

Use **Review → Set Up Project** in the app, or run `review-desk init` from the
project, to install the agent instructions. `review-desk guide` is also available
when you want to configure an agent manually.

### The agent contract

`review-desk feedback` reports the outcome in its exit status, so an agent can
branch without parsing text: **0** approved, **3** changes requested, **4** still
waiting, **5** closed (1 is an error). `--json` prints the same decision as
structured data, including each comment's file, line and surrounding code.
Comments stay private until the reviewer decides.

Keep waits short and repeat them. Agent tools often stop a command after two
minutes, so the guide uses `--wait 90` and tells the agent to run it again on
exit 4.

### Why reviews can't race

An agent can submit a new round at any moment, including while you are reading
the previous one. So every reviewer write names the round it is about, like an
HTTP `If-Match` header, and the store refuses it if a newer round has arrived.
The app sends the round on screen with every comment, decision and "viewed"
mark. On the command line, `--round` is required once a review has more than one
round. (With one round there is nothing to confuse.)

A decision is final: the agent acts on it as soon as it appears. The verdict is
written with a compare-and-set (`... WHERE verdict IS NULL`), and comments and
deletions are refused on decided rounds. These rules live in the store; the
app's disabled buttons are only a convenience.

## What a round captures

Each submit records every difference between a base commit and the working
tree: committed-since-base, staged, unstaged, and untracked files (ignored files
are excluded). The base is HEAD at the first submit, or `--base REV` when the
agent committed its work. Later rounds reuse the first round's base.

For every file a round stores the patch and the full text before and after (up
to 512 KiB per side). That is what makes line comments, code excerpts in the
feedback, and round-to-round comparisons possible after the files have moved on.
The patch is built from those same two texts, so they can never disagree.
Base versions are read through one `git cat-file --batch` (plus one
`--batch-check` for sizes) and each working file is read once, so a capture
starts the same handful of Git processes however many files changed.

Review capture only reads the repository. Review Desk never commits, stages,
resets, or runs project code, and it disables Git's external diff, textconv, and fsmonitor
helpers. Pause agents while submitting: added and removed files and a moving HEAD
are detected, but content-only edits during a capture can still race.

## Data

One SQLite file shared by the CLI, agents, and the Mac app:
`~/Library/Application Support/Review Desk/reviews.db`, or `REVIEW_DESK_DB`.
`review-desk db` prints the path. It contains source code from submitted changes.

See the [privacy and local-data guide](docs/privacy.md), [security policy](SECURITY.md),
and [support guide](docs/support.md) for storage, uninstall, network, and contact details.

## Contributing and checks

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, development data, and the review
invariants. CI checks Rust on Linux, macOS, and Windows, plus native Mac app tests
and builds for the Mac app and Windows preview.

```sh
make build
make check    # rustfmt, Clippy with warnings denied, integration tests
make check-app # native app tests (macOS)
```

Tests create and remove disposable Git repositories and databases.
Rust dependencies: `rusqlite` (bundled SQLite), `similar` (diffs between rounds),
`serde` and `serde_json`. The Mac app bundles highlight.js and runs it through
the system JavaScriptCore framework.

## Read the code in this order

1. `src/snapshot.rs`: base → working tree, per file, with both versions.
2. `src/store.rs`: reviews, rounds, files, comments; status is derived from the
   latest round's verdict.
3. `src/feedback.rs`: the reviewer's decision, written for an agent.
4. `src/interdiff.rs`: what changed between two rounds.
5. `src/main.rs`: the commands.
6. `src/bridge.rs`: one C function, JSON in and out, used by the Mac app.
7. `tests/review_loop.rs`: the whole loop through the real binary.

The app lives in `app/` (Swift Package Manager, SwiftUI): `Core.swift` mirrors
the Rust types and calls the bridge, `AppModel.swift` holds state and actions,
and `Sidebar.swift`, `ReviewPane.swift`, and `DiffPane.swift` are the three
columns. `scripts/build-app.sh` assembles the bundle; `scripts/demo.sh` creates
sample data with the real CLI.

To check the UI without clicking, the app can render a state to a PNG:

```sh
"build/Review Desk.app/Contents/MacOS/ReviewDesk" --db sample.db \
    --snapshot shot.png --review 4 --appearance light
```

`src/git.rs`, `src/report.rs`, and `ui/` are the earlier standalone HTML view of a
working copy, still available as `review-desk report <repository>`.

## Current limits

- Files are compared byte for byte, without Git's clean and smudge filters, so
  files stored through Git LFS or with line-ending conversion show raw
  differences.

- The download supports Apple silicon Macs only; no Intel build yet.
- The macOS and Windows apps support unified and side-by-side diff views.
- The published macOS download is signed and notarized; Windows installer
  artifacts remain unsigned.
- The MCP stdio server supports agent submission, redacted status, feedback,
  resubmission, and check evidence, and can be configured via
  `review-desk init --mcp`.
- Review Desk does not run your project's tests; agents can report unverified
  check evidence via `review.evidence`.
- Up to 300 files per round; Git output is capped at 8 MiB per command.
- Comparing rounds assumes a shared base; if `--base` moves, `interdiff` says so.
