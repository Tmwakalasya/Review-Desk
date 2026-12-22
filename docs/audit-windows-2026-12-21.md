# Tauri frontend audit — 2026-12-21

Scope: shared Windows/Linux web frontend, compared with the native Mac review workflow. This is source and controller-test evidence, not installed-app acceptance or a claim of complete platform parity.

## Verified defects fixed

- An inbox request started on the desk could complete after entering setup or tutorial and replace the current screen. Refresh now checks the active page after the asynchronous list read. Regression tests cover both destinations.
- Escape in the comment textarea silently erased unsaved feedback and its anchor. Escape now releases focus and preserves the draft; explicit Clear remains available. Regression test checks body and old-side line anchor.
- Global file navigation and refresh shortcuts accepted platform modifiers; successful arrow navigation also retained default scrolling. Modified shortcuts are now left to the platform and successful file navigation prevents default scrolling.

## Existing capabilities verified by controller tests

The frontend already supports setup preview/apply, sample tutorial, review/round navigation, stale-read exclusion, write serialization, retained draft anchors, range comments on both diff sides, full and incremental review views, generated-file expansion, viewed marks, review deletion, close/review decisions, digest/evidence presentation, and diff search/hunk navigation. Unchanged polling avoids rebuilding detail panes and changed data preserves scroll positions. These overlap the native Mac workflow; controller tests do not prove visual or screen-reader parity.

## Missing features and remaining limitations

- Drafts live in memory; only the diff display preference is persisted. App termination/restart recovery is absent. Durable drafts need an explicit storage/privacy and review-identity policy.
- Keyboard shortcuts are now listed in an expandable in-app help panel. Broader focus restoration and screen-reader announcements need a dedicated accessibility pass.
- A DOM shim does not verify real focus order, native scrolling, text selection, pointer synthesis or assistive technology semantics.

## Untested installed-app behavior

Windows WebView2 and Linux WebKitGTK installation, launching, setup filesystem writes, actual bridge errors, clipboard integration, high contrast, display scaling, Narrator/Orca, and end-to-end review decisions against live repositories remain untested here. Native Mac runtime parity was not executed. Full Windows/Linux support must remain conditional on those platform acceptance runs.

## Backend/platform handoff

No backend change is required for these fixes. Packaging/Linux ownership remains outside this branch. Verify that installed builds expose all invoked commands with consistent errors and that frontend assets are included; durable draft recovery would need coordination before adding persistence.

## Validation

`npm ci`, `npm run build`, `npm test` (40 passing), and `npm run typecheck` completed in `web/`. Generated `web/dist/main.js` is updated with the source. No installed-app test was performed.

## Approval parity follow-up

Preserves PR #61 and supersedes it with an independent replacement targeting dev. Approval is disabled during incremental comparison and the decision handler independently rejects it. Visible guidance explains that approval covers the entire round, and the tutorial directs reviewers back to the full diff. Tests cover the disabled button, direct handler rejection, switching back to full diff and successful approval, and continued change requests in incremental view. This matches the Mac full-diff guard; it does not prove the reviewer read every line. PR #61 remains open pending replacement validation.
