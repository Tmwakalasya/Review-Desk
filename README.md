# Review Desk

Review the work coding agents hand you, and send feedback back to them.
**Website:** https://tmwakalasya.github.io/Review-Desk/ · Built by
[Tuntufye Mwakalasya](https://github.com/Tmwakalasya)

An agent finishes a task and submits it for review. You read the diff, comment
on lines, and approve or request changes. The agent reads your feedback as
Markdown, fixes it, and submits the next round. You then see only what changed
since you last looked.

There are two ways in, both on the same Rust core and database: a native Mac
app for reviewing, and the `review-desk` command that agents use.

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

## Install

**Download:** the [latest release](https://github.com/Tmwakalasya/Review-Desk/releases/latest)
has the app and the `review-desk` command for Apple silicon Macs (macOS 15+).
The app is signed with Developer ID and notarized by Apple. Move it to Applications and open it;
follow `INSTALL.txt` in the download to put the CLI on your PATH.

**Build from source:** requires macOS 15+, Rust, Cargo, Git, and the Xcode
command-line tools.

```sh
cargo install --path .        # puts review-desk on your PATH for agents
make app                      # builds build/Review Desk.app
make demo                     # opens the app on sample reviews
review-desk guide             # what to tell an agent
```

## The Mac app

Three columns: the inbox (grouped by who has to act next), the review (request,
what to look for, the agent's summary, rounds, files), and the diff.

- Hover a line and click **+** to comment on it; comments appear under the line.
- From round 2 on, **Only changes since round N** shows just the agent's new
  work, with your earlier comments placed next to the code they were about.
- **Request changes** sends your comments to the agent; **Approve** accepts the
  round. Agents that are waiting pick the decision up within seconds.
- The app checks the database every two seconds, so new submissions appear on
  their own.

| Shortcut | Action |
| --- | --- |
| ⌘] / ⌘[ | Next / previous file |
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

To have an agent use it, add the output of `review-desk guide` to its
instructions (for example a project's `CLAUDE.md` or `AGENTS.md`).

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

The repository is only read. Review Desk never commits, stages, resets, or runs
project code, and it disables Git's external diff, textconv, and fsmonitor
helpers. Pause agents while submitting: added and removed files and a moving HEAD
are detected, but content-only edits during a capture can still race.

## Data

One SQLite file shared by the CLI, agents, and the Mac app:
`~/Library/Application Support/Review Desk/reviews.db`, or `REVIEW_DESK_DB`.
`review-desk db` prints the path. It contains source code from submitted changes.

## Checks

```sh
make build
make check    # rustfmt, Clippy with warnings denied, integration tests
```

Tests create and remove disposable Git repositories and databases.
Dependencies: `rusqlite` (bundled SQLite), `similar` (diffs between rounds),
`serde` and `serde_json`.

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
- Diffs are unified only; no side-by-side view or expandable context yet, though
  each round stores the full text needed for both.
- No MCP server yet; agents use the CLI.
- No checks are run or recorded.
- Up to 300 files per round; Git output is capped at 8 MiB per command.
- Comparing rounds assumes a shared base; if `--base` moves, `interdiff` says so.
