# Release readiness — December 17, 2026

The readiness branch starts from dev and merges released main changes. Neither integration branch was changed. Local dev has a separate README commit and user changes that still need the founder's disposition.

## Current evidence

- macOS v0.8.0 was published December 11. Publication alone does not establish signing verification in this audit.
- Rust formatting, clippy and tests pass on the reconciled branch.
- Windows frontend typecheck, build and 35 tests pass.
- Diff search now highlights matching lines, supports Enter and Shift+Enter, and provides previous/next controls. Hunk navigation supports both diff layouts.
- Frontend dependency versions are locked and CI uses npm ci.
- Windows ARM64 VM acceptance of the v0.8.0 x64 installer reached the installed app. The current-user NSIS install completed without elevation, existing reviews survived the upgrade, unified and side-by-side views rendered, diff search returned matches and Enter navigation moved through matches, and Mark viewed persisted in the UI.
- The VM exposed two fixes now pushed in commit 2902a0f. A populated inbox could display a misleading Loading state during selection, and the three-column layout overflowed at the VM's effective width. The fix adds a neutral selection prompt, onboarding actions, and a responsive stacked layout. The hosted Windows installer workflow for the resulting artifact completed successfully; the local web suite is green (36 tests).
- Windows native installer and WebView2 behavior require fresh Windows verification.
- Signing, update behavior, installation, uninstall preservation and ARM64 acceptance remain open.
- Restart persistence, stale-round rejection, comments and verdict actions, uninstall data preservation, and the post-fix visual retest were not completed in this pass. The VM was left at the desktop with the latest ISO mounted, but the UTM input bridge became unavailable during the final retest.
- All 42 native Mac tests pass. Independent QA returned APPROVE.

## Remaining Windows acceptance

Run docs/windows-acceptance.md on Windows 11 x64 and ARM64. Record artifact SHA, OS build and architecture, WebView2 version, installation and uninstall outcomes, database preservation, and a complete submit/comment/request-changes/resubmit/approve loop. Exercise search and navigation in both diff modes, generated-file expansion, multi-line comments and stale-round rejection. Verify restarting and DB overrides. Certificates and hardware acceptance are human-owned.

Windows remains a development preview until these results support promotion. Search currently counts matching lines and has toolbar navigation. Mac keyboard shortcut parity and persistence across rerenders still need assessment.

## Design-partner work

Existing brief, assets and outreach pack are already prepared in the founder checkout. Start with five prospective Mac users, using the existing screener and observed-loop worksheet. The larger roadmap targets remain 10–15 recruits, 15–20 observations, 30 loops and five expressions of willingness to pay.

Founder decisions still needed include launch cohort, offer price/duration, support/refund terms and participant-data handling. No outreach or payment commitments were made. Revenue and actual usage remain unverified.
