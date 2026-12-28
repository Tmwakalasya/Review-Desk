<h1 align="center">Review Desk</h1>

<p align="center">
  <strong>Local-first code review for Claude Code, Codex, Cursor, OpenCode, Gemini CLI, and any coding agent — before you push.</strong>
</p>

<p align="center">
  <a href="https://review-desk.io/#stage-panel-demo"><strong>Try the browser demo</strong></a> ·
  <a href="https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0">Download for Mac (v0.8.0)</a> ·
  <a href="https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.9.0">Windows &amp; Linux previews (v0.9.0)</a> ·
  <a href="#install">Get started</a>
</p>

<p align="center">
  <a href="https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml"><img src="https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.jpg">
  <img src="docs/assets/hero-light.jpg" alt="Review Desk showing a collapsible file tree, unified diff with word-level intraline highlights, and an inline suggested edit mini-diff.">
</picture>

**Your agent says “fixed.” What else changed?**

Review Desk saves a local snapshot each time your agent submits work. Leave
line-anchored comments and ```` ```suggestion ```` code edits, then request
changes — or hit **Copy feedback** to paste structured feedback into any agent
with zero hooks or MCP. When the agent submits Round 2, cumulative interdiff
shows only what changed since you last reviewed, with your Round 1 comments
pinned right above the fix.

Everything runs locally in one SQLite database (`reviews.db`). No account, no
cloud uploads, and no network client.

## What's new in `v0.10.0` (`main`)

- **10-second instant repo review (`review-desk review` / `open`):** Run
  `review-desk review` in any Git repository—with zero `CLAUDE.md`, hooks, or
  MCP setup—to capture uncommitted edits (or branch commits via `--base main`)
  and open them straight in your browser. Re-running reuses unchanged snapshots
  or appends a fresh round automatically.
- **1-command local browser UI (`review-desk ui`):** Launch the full Warm
  Obsidian / Warm Stone interface on macOS, Linux, Windows, WSL, or over SSH
  from a single zero-dependency Rust binary. Strictly bound to `127.0.0.1` with
  a 256-bit per-session token (`HttpOnly; SameSite=Strict` cookie),
  Host/Origin/Sec-Fetch-Site checks, and bundled offline Geist &amp; Geist Mono
  fonts.
- **Universal 5-agent setup (`review-desk init`):** Auto-detects and configures
  **Claude Code, OpenAI Codex, Cursor, OpenCode, and Gemini CLI** (`--agent
  auto|claude|codex|cursor|opencode|gemini|both|all`), updating only Review
  Desk's fenced block and keeping existing instructions and foreign MCP servers
  untouched.
- **1-click Copy feedback &amp; CLI prompt exporter (`c` / `review-desk prompt`):**
  Export every line-anchored comment and ```` ```suggestion ```` block as clean
  Markdown ready to paste into *any* coding agent—from the UI (`c`) or terminal
  (`review-desk prompt <id> --copy`)—with no hooks or MCP required.
- **Diff craft built for speed:** Word-level intraline highlights, collapsible
  directory file tree, inline ```` ```suggestion ```` mini-diffs, cumulative
  "since last reviewed" interdiff (`Since R1`), Unified/Split toggle (`u`), and
  a `⌘K` command palette.

<details>
<summary>More screenshots: Round 2 interdiff &amp; Split diff with inline composer</summary>

<p><strong>Round 2 interdiff with pinned Round 1 comments &amp; intraline highlights:</strong></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/interdiff-dark.jpg">
  <img src="docs/assets/interdiff-light.jpg" alt="Review Desk Round 2 interdiff showing Since R1 active, pinned Round 1 comments above the hunk, and word-level intraline diff highlights.">
</picture>

<p><strong>Split diff with inline comment composer and ± Suggestion button:</strong></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/side-by-side-dark.jpg">
  <img src="docs/assets/side-by-side-light.jpg" alt="Review Desk split diff comparing Base and Current with an open inline comment composer.">
</picture>

</details>

## Install

### 1. Local browser UI &amp; CLI (latest `main` — macOS, Linux, Windows, WSL, SSH)

Build and install the single Rust binary (which embeds the full local web UI
and offline Geist fonts) directly from source:

```sh
git clone https://github.com/Tmwakalasya/Review-Desk.git
cargo install --path Review-Desk --locked

# Review uncommitted changes in any Git repo immediately (or pass --base main)
cd your-project && review-desk review

# Or open the full inbox in your browser
review-desk ui
```

Working on a remote machine over SSH? Run `review-desk review --no-open --port 49210`
(or `review-desk ui --no-open --port 49210`) and forward port `49210` over SSH.

For tagged CLI binary releases, [scripts/install.sh](scripts/install.sh)
downloads SHA-256 verified `review-desk-cli-*.tar.gz` archives once a CLI
release tag is published (inspect with `sh scripts/install.sh --dry-run`).

### 2. macOS desktop app (signed &amp; notarized `v0.8.0`)

The signed, notarized macOS release is currently published in
[v0.8.0](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0)
(`review-desk-0.8.0-macos-arm64.zip`, requires **Apple silicon and macOS 15 or
later**):

```sh
brew install --cask tmwakalasya/tap/review-desk
```

Or download [`review-desk-0.8.0-macos-arm64.zip`](https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.8.0/review-desk-0.8.0-macos-arm64.zip)
directly, unzip, and move **Review Desk.app** to **Applications**.

> [!NOTE]
> `v0.9.0` does not yet have a signed macOS archive attached. To run `main`
> (`review-desk ui`, 5-agent `init`, cumulative interdiff, and the Warm
> Obsidian/Warm Stone redesign) on macOS today, install the CLI above or
> [build the Mac app from source](#contributing-and-checks) (`make app`).

### 3. Windows &amp; Linux desktop previews (`v0.9.0`)

Unsigned Tauri 2 desktop preview installers are attached to
[v0.9.0](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.9.0):

- **Windows 10/11 x64:** [`Review.Desk_0.9.0_x64-setup.exe`](https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.9.0/Review.Desk_0.9.0_x64-setup.exe) (see [docs/windows.md](docs/windows.md))
- **Ubuntu 24.04 x64:** [`Review.Desk_0.9.0_amd64.deb`](https://github.com/Tmwakalasya/Review-Desk/releases/download/v0.9.0/Review.Desk_0.9.0_amd64.deb) (see [docs/linux.md](docs/linux.md))

They share the Rust core, local SQLite database, and bundled `review-desk` CLI
with the macOS app; graphical acceptance on Windows and Linux is still being
validated.

## Reviewing in the UI

| When you want to… | In Review Desk |
| --- | --- |
| Review uncommitted changes right away | Run `review-desk review` (alias `open`; add `--base main` for branch commits) in any Git repo, or click **Review a local folder** in `review-desk ui`. |
| Leave a precise comment or code edit | Click any line (Shift-click for a range) and optionally click **± Suggestion** for an inline ```` ```suggestion ```` mini-diff. |
| Paste feedback into *any* agent | Click **Copy feedback** (`c`) or run `review-desk prompt <id> --copy` to copy line-anchored Markdown + suggestions. |
| Check what changed in Round 2 | Toggle **Since R1** (`i`) to isolate only changes since your last reviewed round with Round 1 comments pinned in place. |
| Switch diff layout or search | Press `u` for Unified / Split, `/` for diff search, `v` to mark viewed, or `⌘K` for the command palette. |
| Finish the review | Switch back to **Full** diff and click **Approve** — decisions stay strictly human-only and commit/push remain yours. |

> [!IMPORTANT]
> **Check the full diff before approving.** On `main` / `v0.9.0`, the local
> browser UI, macOS app, and Windows/Linux desktop frontend disable **Approve**
> while the round-to-round interdiff is active — switch back to **Full** diff
> to inspect the entire submission before approving. This guard does not verify
> that every line was read and does not apply to CLI approval.
>
> In the signed `v0.8.0` Mac download, **Approve** remains enabled while the
> round comparison is showing; turn off **Only changes since round N** first so
> earlier-round changes are not hidden.

<details>
<summary>Keyboard shortcuts</summary>

| Browser UI / Tauri | macOS native app | Action |
| --- | --- | --- |
| `⌘K` / `Ctrl+K` | — | Command palette |
| `j` / `k` or `↓` / `↑` | `⌘]` / `⌘[` | Next / previous file |
| `n` / `p` | `⌥⌘↓` / `⌥⌘↑` | Next / previous hunk |
| `v` | `⇧⌘V` | Mark file viewed |
| `i` | `⇧⌘I` | Toggle interdiff vs. full diff |
| `u` | — | Toggle Unified / Split diff |
| `c` | — | Copy feedback prompt |
| `/` or `⌘F` | `⌘F` | Find in diff |
| `[` | — | Toggle sidebar |
| `⌘↩` / `Ctrl+↩` | `⌘↩` | Submit comment |
| `Esc` | — | Keep draft &amp; close |

</details>

## Connect your coding agents (`review-desk init`)

From any Git repository root, preview and apply instructions + optional
repo-allowlisted MCP configuration:

```sh
# Auto-detect Claude Code, Codex, Cursor, OpenCode, and Gemini CLI (dry run)
review-desk init --mcp --preview

# Apply setup (preserves existing instructions and foreign MCP servers)
review-desk init --mcp
```

`review-desk init` inspects your repo and home config for markers and writes
only Review Desk's fenced section and MCP entries:

| Agent | Instructions | Optional MCP (`--mcp`) |
| --- | --- | --- |
| **Claude Code** | `CLAUDE.md` (imports `AGENTS.md`) | `.mcp.json` |
| **OpenAI Codex** | `AGENTS.md` | `~/.codex/config.toml` |
| **Cursor** | `.cursor/rules/review-desk.mdc` | `.cursor/mcp.json` |
| **OpenCode** | `AGENTS.md` | `opencode.json` |
| **Gemini CLI** | `GEMINI.md` | `.gemini/settings.json` |

Target specific agents with `--agent auto|claude|codex|cursor|opencode|gemini|both|all`,
use `--preview --json` for machine-readable plans, or run `review-desk init --remove-mcp`
to remove only Review Desk's MCP entries. Run `review-desk guide` anytime to
print the portable agent guide.

**Sharing a repository?** App-generated instructions can include absolute app
and database paths. Check generated instruction files before committing them,
or use the CLI from the project root for portable instructions.

### Require approval before Claude Code finishes

Turn on **Require approval before Claude Code finishes** during setup or run
`review-desk init --agent claude --require-approval`. This adds two hooks to
`~/.claude/settings.json` for **all projects**. The option is unavailable on Windows.

<details>
<summary>How the hooks work and how to remove them</summary>

- **SessionStart** exports `REVIEW_DESK_SESSION` so each submission records
  which session sent it.
- **Stop** asks the submitting session to wait for feedback or address requested
  changes. Approval or closure releases the session. A later session that submits
  a new round takes over the review.

Sessions that never submit are unaffected. An unreadable database lets the
session finish. You can interrupt the agent, and Claude Code limits consecutive
Stop-hook blocks. The hooks cannot force a submission or prevent Git operations.
See the [Claude Code hook reference](https://code.claude.com/docs/en/hooks#stop).

Rerun setup to update the hooks in place. To remove them, delete the two
`review-desk … hook` entries from Claude Code’s settings. The separate CLI
option `--allow-claude` changes user-level command permissions and requires
`review-desk` on PATH.

</details>

### MCP stdio server

```sh
review-desk mcp --repo-root /absolute/path/to/repository
```

<details>
<summary>Tool boundary, idempotency, and check evidence</summary>

Repeat `--repo-root` to allow more repositories. The server exposes
`review.submit`, `review.status`, `review.feedback`, `review.resubmit`, and
`review.evidence`. Approval, verdict, and delete tools are never exposed over
MCP — decisions remain strictly human-only. Status is redacted, writes require
an idempotency key, and resubmission requires the expected round. Messages are
limited to 1 MiB with a default 30-second deadline (`--timeout-ms`).

Review Desk does not run project tests. Agent-reported checks are labeled
**unverified** and become **stale** when a newer round arrives.

</details>

### Offline GitHub Actions evidence and approval checks

Two local reviewer commands connect GitHub Actions run metadata and
commit-exact approvals to your local `reviews.db` without adding a network
client:

- `review-desk evidence import-github` imports a workflow run JSON you fetch
  externally (for example with `gh api`) and binds it to the round’s exact
  40-character commit SHA and `snapshot_digest` (stored with `verified = false`
  and marked stale after a resubmission).
- `review-desk check-approval` checks whether the latest round is explicitly
  approved for a given commit SHA (and optionally `--require-green-ci`), with
  deterministic exit codes (`0` pass, `2` mismatch/stale, `3` unapproved/closed).

See [GitHub Actions evidence &amp; approval gates](docs/github-gates.md) and the
[v0.9.0 release notes](docs/releases/v0.9.0.md) for usage and rules.

## The loop

<details>
<summary>Walk through a two-round review in the terminal</summary>

Use two terminals in the same Git repository. This example assumes review `1`
in a project with an edited `src/pagination.js`. Use the ID printed by `submit`
and a line from your own diff.

**Agent** · Submit the change and wait for feedback.

```sh
review-desk submit --title "Paginate the results" --agent codex
review-desk feedback 1 --wait 90
```

**Reviewer** · Inspect the diff in `review-desk ui` (or the CLI) and request a correction.

```sh
review-desk show 1 --diff
review-desk comment 1 --round 1 --file src/pagination.js --line 2 "Start page one at index zero."
review-desk request-changes 1 --round 1
```

**Agent** · Edit the code, then submit another round on the same review.

```sh
review-desk submit --review 1 --summary "Subtract one before calculating the offset."
```

**Reviewer** · Check what changed since Round 1 and approve the full round you read.

```sh
review-desk interdiff 1 --round 2
review-desk show 1 --diff
review-desk approve 1 --round 2
```

</details>

<details>
<summary>Feedback exit codes and stale decisions</summary>

`review-desk feedback ID --json` returns structured feedback (including any
extracted ```` ```suggestion ```` edits). Comments stay private until the
reviewer decides.

| Exit code | Meaning |
| --- | --- |
| 0 | Approved |
| 1 | Error |
| 3 | Changes requested |
| 4 | Still waiting. Repeat the wait. |
| 5 | Closed |

Once there is more than one round, include `--round` on reviewer writes. The
store rejects writes against older rounds. Decisions are final, and comments on
a decided round cannot be edited or removed.

</details>

## What a round captures

Each submission compares the working tree with the first submission’s `HEAD` or
a base you specify with `--base REV`. It includes committed changes since that
base, staged and unstaged edits, and untracked files that Git doesn’t ignore.
Review capture leaves your index and working tree alone.

**Use a separate Git worktree for each parallel task.** Two agents editing the
same folder can submit each other’s changes. Pause edits while capturing a
round because file contents can change during the read.

<details>
<summary>Capture limits</summary>

- Up to 300 files per round and 8 MiB of Git output per command.
- Stored text is limited to 512 KiB per side. Binary and oversized files can
  appear without a text diff.
- Files are compared byte for byte. Git LFS and line-ending conversions can
  produce raw differences.
- Comparisons assume a shared base. `interdiff` reports when the base moves.

</details>

## Data

Review Desk stores submitted source code, diffs, and comments in one local
SQLite database (`~/Library/Application Support/Review Desk/reviews.db` on
macOS, `~/.local/share/review-desk/reviews.db` on Linux,
`%LOCALAPPDATA%\Review Desk\reviews.db` on Windows). Run `review-desk db` to
see the active path or set `REVIEW_DESK_DB` to change it.

Use `review-desk export ID` to export a review as versioned JSON. Local metrics
are off by default. When upgrading to schema v6, Review Desk backs up the
database first; update the app and CLI together because older versions cannot
open the upgraded file. See [database recovery](docs/recovery.md) before
restoring a copy.

[Privacy and local data](docs/privacy.md) · [Threat model](docs/threat-model.md) · [Security](SECURITY.md) · [Support](docs/support.md) · [v0.10.0 release notes](docs/releases/v0.10.0.md)

## Contributing and checks

Install Git and Rust. Building the Mac app also requires macOS 15 or later and
Xcode command-line tools with Swift 6 or later. See [CONTRIBUTING.md](CONTRIBUTING.md)
for prerequisites, [docs/windows.md](docs/windows.md) for Windows, and
[docs/linux.md](docs/linux.md) for Linux.

```sh
cargo fetch --locked
make build
make check
```

On macOS, run `make check-app` for the native tests and `make app` to build
`build/Review Desk.app`. Use `make demo` to open a separate inbox with sample
reviews. To install the CLI (with embedded `review-desk ui`) on your PATH, run
`cargo install --path . --locked`.

### Read the code in this order

1. [Snapshot](src/snapshot.rs) captures both versions of each changed file.
2. [Store](src/store.rs) saves rounds, comments, and decisions in SQLite.
3. [Feedback](src/feedback.rs) formats decisions and ```` ```suggestion ```` edits for agents.
4. [Interdiff](src/interdiff.rs) computes cumulative round-to-round comparisons.
5. [Web server](src/web_server.rs) serves the loopback `review-desk ui` browser app.
6. [Init](src/init.rs) auto-detects and configures Claude Code, Codex, Cursor, OpenCode, and Gemini CLI.
7. [Review loop tests](tests/review_loop.rs) exercise the CLI end to end.

## License

The Rust core, local browser UI, CLI, desktop apps, and MCP server are free and
MIT-licensed. Commercial plans for team workflows, hosting, and support are
separate from the current release.

[MIT](LICENSE) · Built by [Tuntufye Mwakalasya](https://github.com/Tmwakalasya).
