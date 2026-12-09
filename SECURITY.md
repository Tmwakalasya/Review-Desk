# Security

Review Desk v0.6.0 records and enforces approval of an exact local review
snapshot. It is not a claim that an agent cannot bypass Review Desk or that the
local database is tamper-proof.

## Report a vulnerability

Use GitHub's **private vulnerability reporting** for this repository. Please do
not put sensitive vulnerability details in a public issue. Review Desk has no
security email address.

## Privacy boundary

The core, CLI, and Mac app are local-first. Submitted review data is written to
the local SQLite database described in [the privacy guide](docs/privacy.md).
Review Desk v0.6.0 collects no telemetry. Any automatic update check or
crash-report behavior in the shipped binary is **UNVERIFIED**; the inspected
source has no Review Desk network client or analytics/crash SDK.

