# Review Desk roadmap

Updated December 25, 2026. See [docs/releases/v0.9.0.md](docs/releases/v0.9.0.md) for what shipped in `v0.9.0` and [docs/readiness-2026-12-17.md](docs/readiness-2026-12-17.md) for baseline readiness gates.

## Shipped in v0.9.0 (`main`)

- Reconciled `dev` and `main` with full-diff approval guard on macOS and the Tauri 2 desktop frontend, atomic single-snapshot JSON exports, and draft persistence across navigation.
- Shipped offline GitHub Actions evidence import (`review-desk evidence import-github`, RD-N08) and exact-SHA approval verification (`review-desk check-approval`, RD-N09) with no built-in network client (see [docs/github-gates.md](docs/github-gates.md)).
- Automated release attachment of unsigned Windows 10/11 x64 NSIS `.exe` and Ubuntu 24.04 x64 `.deb` preview installers on published GitHub Releases.

## Open work & remaining gates

- **Signed macOS `v0.9.0` distribution** — Building and attaching a signed, notarized `v0.9.0` macOS archive remains a manual Developer ID release step; `v0.8.0` remains the current signed macOS download and Homebrew cask release.
- **RD-N14** — Windows parity audit and fixes authorized by the founder. Frontend checks and Tauri CI compile pass; native Windows hardware acceptance and complete Mac feature parity remain open.
- **RD-N15** — Validate Windows installer, uninstall/data preservation, and updates on x64 and ARM64. Code signing, SmartScreen reputation, and WinGet/public distribution require human ownership.
- **Linux desktop acceptance** — Clean Ubuntu 24.04 x64 graphical Wayland and X11 acceptance remains open (CI validates build and `.deb` installation only; see [docs/linux.md](docs/linux.md)).
- **Live GitHub integration** — Posting Check Runs back to GitHub and webhook/OIDC attestation remain demand-gated future work after beta validation.
- **RD-N12** — Existing research assets are prepared. Paid-tier market research and the PT-01..PT-08 agent workstreams are documented internally, outside this repository. Founder selects the cohort and final offer terms before outreach. Validate 30 real loops and five expressions of willingness to pay before self-serve billing.

## Invariants

- Maintain snapshot integrity, human-only verdicts, and honest release/signing claims.
- Keep core, CLI, local review, and MCP free and MIT-licensed.
- Later team/cloud work remains demand-gated.

Feature implementation does not establish customer validation or Windows/Linux graphical release readiness.
