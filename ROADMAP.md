# Review Desk roadmap

Updated January 2, 2027. See [docs/releases/v0.10.0.md](docs/releases/v0.10.0.md) for `v0.10.0`, [docs/releases/v0.9.0.md](docs/releases/v0.9.0.md) for `v0.9.0`, and [docs/readiness-2026-12-17.md](docs/readiness-2026-12-17.md) for baseline readiness gates.

## On `dev`, not yet on `main`

- Post-v0.10.0 docs/Windows quick-command/CLI resolution polish, idle UI polling gated on store revision, a 25% smaller CLI release binary, and removal of unreferenced site assets.
- Live snapshot checks reuse the stored round digest when the working tree still matches, so opening a review or marking files viewed does not recapture every file.
- Windows/Linux Tauri desktop release builds use the same size-oriented profile as the CLI (`opt-level = "s"`, `strip`, LTO).

## Shipped in v0.10.0 (`main`)

- Zero-config instant review (`review-desk review` / `open`) and cross-platform clipboard feedback prompt exporter (`review-desk prompt <id> --copy`).
- Zero-install local browser UI (`review-desk ui`) embedded in the single stdlib Rust binary, bound strictly to `127.0.0.1` with 256-bit OS-CSPRNG session token, `HttpOnly; SameSite=Strict` cookie auth, and `Host`/`Origin`/`Sec-Fetch-Site` guards.
- Factory Sessions-inspired Warm Obsidian / Warm Stone UI overhaul with offline bundled Geist & Geist Mono fonts across the local browser UI, Tauri 2 desktop app, and native macOS SwiftUI app—including word-level intraline diffs, collapsible file tree, inline `± Suggestion` mini-diffs, durable drafts, Session Round Timeline, and `⌘K` Command Palette.
- Cumulative "since last reviewed" interdiff baseline resolution and actionable `--base <rev>` / pre-approval omitted-diff clarity on capture caps.
- Universal 5-agent auto-detection in `review-desk init` (Claude Code, Codex, Cursor, OpenCode, Gemini CLI), SHA-256 verified POSIX installer (`scripts/install.sh`), and automated multi-arch GitHub Release CLI binaries (`cli-release.yml`).

## Shipped in v0.9.0

- Reconciled `dev` and `main` with full-diff approval guard on macOS and the Tauri 2 desktop frontend, atomic single-snapshot JSON exports, and draft persistence across navigation.
- Shipped offline GitHub Actions evidence import (`review-desk evidence import-github`, RD-N08) and exact-SHA approval verification (`review-desk check-approval`, RD-N09) with no built-in network client (see [docs/github-gates.md](docs/github-gates.md)).
- Automated release attachment of unsigned Windows 10/11 x64 NSIS `.exe` and Ubuntu 24.04 x64 `.deb` preview installers on published GitHub Releases.

## Open work & remaining gates

- **macOS `v0.10.0` & Windows/Linux acceptance** — `v0.10.0` is published with all 9 release assets (`review-desk-0.10.0-macos-arm64.zip`, 5 multi-arch CLI archives + `SHA256SUMS.txt`, and unsigned Windows `.exe` / Ubuntu `.deb` previews), and the Homebrew cask (`tmwakalasya/tap/review-desk`) is updated to `0.10.0`.
- **RD-N14** — Windows parity audit and fixes authorized by the founder. Frontend checks and Tauri CI compile pass; native Windows hardware acceptance and complete Mac feature parity remain open.
- **RD-N15** — Validate Windows installer, uninstall/data preservation, and updates on x64 and ARM64. Code signing, SmartScreen reputation, and WinGet/public distribution require human ownership.
- **Linux desktop acceptance** — Clean Ubuntu 24.04 x64 graphical Wayland and X11 acceptance remains open (CI validates build and `.deb` installation only; see [docs/linux.md](docs/linux.md)).
- **RD-N23 (#74)** — `review-desk ui` covers localhost (`127.0.0.1`) token auth and CSRF/DNS-rebinding guards; opt-in LAN/Tailscale pairing and revocation remain open.
- **Live GitHub integration** — Posting Check Runs back to GitHub and webhook/OIDC attestation remain demand-gated future work after beta validation.
- **RD-N12** — Existing research assets are prepared. Paid-tier market research and the PT-01..PT-08 agent workstreams are documented internally, outside this repository. Founder selects the cohort and final offer terms before outreach. Validate 30 real loops and five expressions of willingness to pay before self-serve billing.

## Invariants

- Maintain snapshot integrity, human-only verdicts, and honest release/signing claims.
- Keep core, CLI, local review, and MCP free and MIT-licensed.
- Later team/cloud work remains demand-gated.

Feature implementation does not establish customer validation or Windows/Linux graphical release readiness.
