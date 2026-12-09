# Contributing to Review Desk

Open an issue to discuss larger changes, or send a focused pull request for a
bug fix. Describe the behavior that changes and how you checked it. Screenshots
help when changing the Mac app.

## Set up

The Rust core and CLI need Git and Rust. CI uses Rust **1.93.1**, including
`rustfmt` and `clippy`. The native app additionally needs **macOS 15 or later**
and Xcode command-line tools with Swift 6 or later.

```sh
git clone https://github.com/Tmwakalasya/Review-Desk.git
cd Review-Desk
cargo fetch --locked
make check
```

`cargo fetch` downloads the versions in `Cargo.lock`. The checks run offline
afterward. If you intentionally add or update a dependency, explain why and
include the updated lockfile.

On a Mac:

```sh
make check-app  # Rust bridge plus native app tests
make app        # build/Review Desk.app; local signing, no Apple account needed
make demo       # opens a separate app on sample reviews
```

On Windows, install Git, Rust 1.93.1 with the MSVC target, Visual Studio Build
Tools with a Windows SDK, Node.js, and WebView2. Run the commands in
[docs/windows.md](docs/windows.md) and the
[Windows acceptance checklist](docs/windows-acceptance.md).

Keep development data separate from your normal inbox:

```sh
trial_dir=$(mktemp -d /tmp/review-desk-dev.XXXXXX)
export REVIEW_DESK_DB="$trial_dir/reviews.db"
open -n "build/Review Desk.app" --args --db "$REVIEW_DESK_DB"
```

Run the CLI from a disposable Git project when testing submissions. The app's
built-in tutorial also uses its own temporary database. Tests create and remove
their own temporary projects and databases.

## Before opening a pull request

- Run `make check`. On macOS, also run `make check-app` and `make app` for changes
  to the app, bridge, or shared data types. State which checks you could not run.
- Add regression coverage at the behavior boundary. Keep existing tests intact;
  if the expected behavior changes, explain the new contract.
- Keep the UI's Studio/Midnight colors and native controls. Include screenshots
  for visible changes, including an error or empty state when relevant.
- Match documentation to what ships. If you change the agent guide in
  `src/lib.rs`, update the copy in `docs/index.html` too.

CI runs Rust formatting, Clippy, and tests on Linux, macOS, and Windows. The
macOS job also runs native tests and builds the app; the Windows job validates
the Tauri desktop build. Pull requests use read-only permissions
and do not receive signing or release credentials. First-time contributions
may need a maintainer to approve the GitHub Actions run.

## Invariants to preserve

- Capturing a review must not commit, stage, reset, run repository hooks, or run
  project code. External diff, textconv, and fsmonitor helpers stay disabled.
  Project setup is the explicit exception: it previews and updates agent
  instruction files only after the user applies the preview.
- Every reviewer write names the round on screen; a stale write must fail.
- Decisions are final, and feedback hides comments until the reviewer decides.
- Preserve existing databases. Schema changes need an upgrade path and tests
  for old databases, failed upgrades, and unsupported newer versions.
- Tutorial and test data must never reach the normal inbox or system alerts.

The short reading path is in the [README](README.md#read-the-code-in-this-order).
Release signing and notarization are maintainer tasks; contributors only need
the local build and checks above.
