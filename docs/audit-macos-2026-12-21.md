# macOS review correctness audit — 2026-12-21

Scope: native macOS comparison, navigation, draft protection, and decision flow in AppModel, ReviewPane, DiffPane, ReviewDeskApp and the existing app tests. This is a focused source audit, not complete platform acceptance.

## High: approval from an incomplete consecutive-round view

Evidence: README documents that unchanged earlier-round changes disappear from the consecutive comparison. AppModel.reload defaults later submissions to that view; canApprove previously checked only decision eligibility and tutorial state. Both the button and keyboard command could approve while earlier changes were absent.

Change: canApprove now requires the full diff. The existing model decision guard enforces the same rule for direct calls, while the button and shortcut consume that eligibility. The comparison panel explains why earlier changes may be missing; the disabled approval button explains how to proceed. Consecutive comparisons remain available for triage.

Regression coverage: a real tutorial database advances to round two, attempts approval in the consecutive comparison, reloads to verify no verdict was persisted, then switches to full view and successfully approves.

## Remaining user-value gaps and acceptance limits

- Switching to the full diff is not proof that every file was read. Viewed markers remain voluntary; this change makes the approval scope explicit rather than certifying human review.
- Consecutive comparisons still omit unchanged earlier changes. A cumulative comparison against the last reviewed or approved snapshot requires a shared-core baseline contract and coordination with Rust; no shared-core files were changed here.
- Existing draft protection pins a comment to its original round and sends the shown round on writes. Existing refresh tests cover external revisions, failed reads and draft preservation. This audit did not independently prove every concurrency schedule.
- Native accessibility, VoiceOver, large repositories, signed installation and interactive keyboard acceptance need a separate installed-app pass. No claim of Windows or Linux acceptance is made by this macOS-only audit.

## Validation

`make check-app` passed: release Rust bridge/CLI build and all 43 native Swift tests, zero failures. Tutorial guidance and existing approval-transition tests now include the full-diff step. `git diff --check` passed.
