<p align="center">
  <img src="docs/assets/icon-180.png" width="88" height="88" alt="">
</p>

<h1 align="center">Review Desk</h1>

<p align="center">
  <strong>Review code from Claude Code, Codex, and other coding agents before you push.</strong>
</p>

<p align="center">
  <a href="https://tmwakalasya.github.io/Review-Desk/#stage-panel-demo"><strong>Try the browser demo</strong></a> ·
  <a href="https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0">Download for Mac (v0.8.0)</a> ·
  <a href="https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.9.0">Windows &amp; Linux previews (v0.9.0)</a> ·
  <a href="#install">Get started</a>
</p>

<p align="center">
  <a href="https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml"><img src="https://github.com/Tmwakalasya/Review-Desk/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.jpg">
  <img src="docs/assets/hero-light.jpg" alt="Review Desk on macOS showing the review inbox, a request to preserve message drafts, and the reviewer’s original comment beside the revised code.">
</picture>

**Your agent says “fixed.” What else changed?**

Review Desk saves a local snapshot each time your agent submits work. Leave a
comment on a line and request changes. The agent gets your feedback with the
surrounding code. When it submits again, you can read the two rounds side by
side with your original comment in context.

You can review uncommitted work without pushing a branch or opening a pull request.
The desktop apps, CLI, and MCP server share a local SQLite database. No account required.

## Install

macOS 15+ on Apple silicon is signed and notarized (currently published in
[v0.8.0](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0)).
Windows 10/11 x64 and Ubuntu 24.04 x64 have unsigned preview installers attached
to [v0.9.0](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.9.0);
the [Windows guide](docs/windows.md) and [Linux guide](docs/linux.md)
cover prerequisites, source builds, and current acceptance status.

For macOS, the [v0.8.0 Mac release](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.8.0)
(`review-desk-0.8.0-macos-arm64.zip`) requires **Apple silicon and macOS 15 or later**:

1. Unzip the download, move **Review Desk.app** to **Applications**, and open it.
2. Choose **Try a sample review**. Find the pagination bug, request a fix, and
   check the next round. The tutorial uses a separate database and a simulated agent.
3. Choose **Set up my project**, select a Git folder and your agent, then
   preview the instruction changes before applying them.
4. Start a fresh agent session in that folder. Paste the handoff prompt and give
   the agent a small task. Its first submission appears in your inbox.

Prefer Homebrew? The [tap](https://github.com/Tmwakalasya/homebrew-tap) installs
the signed `v0.8.0` Mac app and puts the CLI on your PATH. To run `v0.9.0` on
macOS before the next signed Mac archive is attached, [build from source](#contributing-and-checks).

```sh
brew install --cask tmwakalasya/tap/review-desk
```

The Windows (`Review.Desk_0.9.0_x64-setup.exe`) and Linux
(`Review.Desk_0.9.0_amd64.deb`) desktop apps on
[v0.9.0](https://github.com/Tmwakalasya/Review-Desk/releases/tag/v0.9.0) are
unsigned previews built with Tauri 2. They share the Rust core, local database,
and bundled `review-desk` CLI with the macOS app; graphical acceptance on those
platforms is still being validated. You can also
[build from source](#contributing-and-checks).

## The Mac app

| When you want to… | In Review Desk |
| --- | --- |
| Leave a precise comment | Click **+** beside a line. Shift-click a second line to select a range. |
| See more context | Choose **Show more lines** or switch between **Unified** and **Side by side**. |
| Ask for a revision | Choose **Request changes** to send your comments together. |
| Check the fix | Compare consecutive rounds, then switch to the full diff to check the entire submission. |
| Finish the review | **Approve** accepts the snapshot you reviewed. You decide when to commit and push. |

> [!IMPORTANT]
> **Check the full diff before approving.** On `v0.9.0` (`main`), both the Mac
> app and the Windows/Linux desktop frontend disable **Approve** while the
> round-to-round comparison is active — turn off **Only changes since round N**
> to inspect the full submission before approving. This guard does not verify
> that every line was read and does not apply to CLI approval.
>
> In the signed `v0.8.0` Mac download, **Approve** remains enabled while the
> round comparison is showing; if your agent submitted multiple rounds while
> you were away, turn off **Only changes since round N** first so earlier-round
> changes are not hidden.

<details>
<summary>Keyboard shortcuts and diff controls</summary>

| Shortcut | Action |
| --- | --- |
| ⌘] / ⌘[ | Next / previous file |
| ⌥⌘↓ / ⌥⌘↑ | Next / previous hunk |
| ⌘F | Find in diff |
| ⇧⌘V | Mark file viewed |
| ⇧⌘I | Toggle between the round comparison and the full diff |
| ⇧⌘C | Comment on file |
| ⌘↩ | Add the comment you are writing |
| ⇧⌘R | Request changes |
| ⇧⌘A | Approve |

Expand collapsed lockfiles and generated files on demand. **Show more lines**
reveals up to 20 unchanged lines at a time from the stored snapshot. Narrow panes
use a unified diff. **Settings → Appearance** controls the theme and local
[syntax highlighting](app/Sources/ReviewDesk/Resources/Syntax/README.txt).

![A line comment in the Mac app before requesting changes](docs/review-comment.png)

</details>

<details>
<summary>Notifications and Dock badge</summary>

Enable alerts in **Settings → Notifications**. Click an alert to open the new
review or revision. The Dock badge counts reviews waiting for your decision.
Closing the window keeps the app running. Quitting stops notifications until
you reopen the app. The tutorial stays out of your inbox and notifications.

</details>

## Guided setup

Reopen **Review → Set Up Project** at any time. The Mac app uses its bundled
CLI, so your agent can submit without a PATH change. Repeat setup if you move
the app. The preview preserves existing instructions and must be refreshed
if the files change before you apply it.

**Sharing a repository?** App-generated instructions can include absolute app
and database paths. Check `AGENTS.md` and `CLAUDE.md` before committing them.
For portable instructions, use the CLI from the project root.

```sh
review-desk init --agent both --preview --json
review-desk init --agent both
```

Choose `--agent claude` or `--agent codex` for a single agent. The CLI also
provides `review-desk guide` for manual setup. With either portable or copied
instructions, check that `review-desk --version` works in the agent’s shell
and `review-desk db` points to the same inbox as the app.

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

Use `review-desk init --agent both --mcp --preview --json` to inspect the
configuration, then repeat without `--preview --json` to apply it. Claude Code
uses the project’s `.mcp.json`. Codex uses `~/.codex/config.toml`. Both include
an explicit repository path. Use `--remove-mcp` to remove Review Desk’s entries.

<details>
<summary>Server command, tool permissions, and check evidence</summary>

```sh
review-desk mcp --repo-root /absolute/path/to/repository
```

Repeat `--repo-root` to allow more repositories. The server exposes
`review.submit`, `review.status`, `review.feedback`, `review.resubmit`, and
`review.evidence`. Approval stays with the reviewer. Status is redacted,
writes require an idempotency key, and resubmission requires the expected round.
Messages are limited to 1 MiB with a default 30-second deadline (`--timeout-ms`).

Review Desk does not run project tests. Agent-reported checks are labeled
**unverified** and become **stale** when a newer round arrives.

</details>

### Offline GitHub Actions evidence and approval checks

Added in `v0.9.0` (on `main`), two local reviewer commands connect GitHub
Actions run metadata and commit-exact approvals to your local `reviews.db`
without adding a network client:

- `review-desk evidence import-github` imports a workflow run JSON you fetch
  externally (for example with `gh api`) and binds it to the round’s exact
  40-character commit SHA and `snapshot_digest` (stored with `verified = false`
  and marked stale after a resubmission).
- `review-desk check-approval` checks whether the latest round is explicitly
  approved for a given commit SHA (and optionally `--require-green-ci`), with
  deterministic exit codes (`0` pass, `2` mismatch/stale, `3` unapproved/closed).

See [GitHub Actions evidence & approval gates](docs/github-gates.md) and the
[v0.9.0 release notes](docs/releases/v0.9.0.md) for usage and rules.

## The loop

<details>
<summary>Walk through a two-round review in the terminal</summary>

Use two terminals in the same Git repository. This example assumes review `1` in a project with an edited `src/pagination.js`. Use the ID printed by
`submit` and a line from your own diff.

**Agent** · Submit the change and wait for feedback.

```sh
review-desk submit --title "Paginate the results" --agent codex
review-desk feedback 1 --wait 90
```

**Reviewer** · Inspect the diff and request a correction.

```sh
review-desk show 1 --diff
review-desk comment 1 --round 1 --file src/pagination.js --line 2 "Start page one at index zero."
review-desk request-changes 1 --round 1
```

**Agent** · Edit the code, then submit another round on the same review.

```sh
review-desk submit --review 1 --summary "Subtract one before calculating the offset."
```

**Reviewer** · Check what changed and approve the round you read.

```sh
review-desk interdiff 1 --round 2
review-desk show 1 --diff
review-desk approve 1 --round 2
```

</details>

<details>
<summary>Feedback exit codes and stale decisions</summary>

`review-desk feedback ID --json` returns structured feedback. Comments stay
private until the reviewer decides.

| Exit code | Meaning |
| --- | --- |
| 0 | Approved |
| 1 | Error |
| 3 | Changes requested |
| 4 | Still waiting. Repeat the wait. |
| 5 | Closed |

Once there is more than one round, include `--round` on reviewer writes.
The store rejects writes against older rounds. Decisions are final, and
comments on a decided round cannot be edited or removed.

</details>

## What a round captures

Each submission compares the working tree with the first submission’s
`HEAD` or a base you specify with `--base REV`. It includes committed changes
since that base, staged and unstaged edits, and untracked files that Git
doesn’t ignore. Review capture leaves your index and working tree alone.

**Use a separate Git worktree for each parallel task.** Two agents editing
the same folder can submit each other’s changes. Pause edits while capturing
a round because file contents can change during the read.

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

Review Desk stores submitted source code, diffs, and comments in
`~/Library/Application Support/Review Desk/reviews.db` on macOS. Run
`review-desk db` to see the active path or set `REVIEW_DESK_DB` to change it.

Use `review-desk export ID` to export a review as JSON. To delete one, right-click
it in the Mac inbox and choose **Delete Review…**. Local metrics are off by default.

When upgrading to schema v6, Review Desk backs up the database first.
Update the app and CLI together because older versions cannot open the upgraded file.
Migration backups persist; deleting a review does not erase backups, JSON exports,
or HTML reports. See [database recovery](docs/recovery.md) before restoring a copy.

[Privacy and local data](docs/privacy.md) · [Threat model](docs/threat-model.md) · [Security](SECURITY.md) · [Support](docs/support.md) · [v0.9.0 release notes](docs/releases/v0.9.0.md)

## Contributing and checks

Install Git and Rust. Building the Mac app also requires macOS 15 or later
and Xcode command-line tools with Swift 6 or later. See [CONTRIBUTING.md](CONTRIBUTING.md)
for prerequisites and the [Windows build guide](docs/windows.md) for the preview.

```sh
cargo fetch --locked
make build
make check
```

On macOS, run `make check-app` for the native tests and `make app` to build
`build/Review Desk.app`. Use `make demo` to open a separate inbox with sample
reviews. To install the CLI on your PATH, run `cargo install --path . --locked`.

### Read the code in this order

1. [Snapshot](src/snapshot.rs) captures both versions of each changed file.
2. [Store](src/store.rs) saves rounds, comments, and decisions in SQLite.
3. [Feedback](src/feedback.rs) returns the reviewer’s decision to the agent.
4. [Interdiff](src/interdiff.rs) compares two submitted rounds.
5. [Review loop tests](tests/review_loop.rs) exercise the CLI end to end.

The [CLI](src/main.rs) calls the Rust core directly. The [SwiftUI app](app/Sources/ReviewDesk)
uses a [JSON bridge](src/bridge.rs) to call the same core.

## License

The Rust core, local review workflow, desktop apps, and MCP server are free and
MIT-licensed. Commercial plans for team workflows, hosting, and support are
separate from the current release.

[MIT](LICENSE) · Built by [Tuntufye Mwakalasya](https://github.com/Tmwakalasya).
