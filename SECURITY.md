# Security

Review Desk v0.7.0 records and enforces approval of an exact local review
snapshot. It is not a claim that an agent cannot bypass Review Desk or that the
local database is tamper-proof.

## Report a vulnerability

Use GitHub's **private vulnerability reporting** for this repository. Please do
not put sensitive vulnerability details in a public issue. Review Desk has no
security email address.

## Threat model

The release threat-model pass, including residual risks and verification
evidence, is in [docs/threat-model.md](docs/threat-model.md). It covers the
local review loop, malicious repository content, prompt injection, symlinks,
TOCTOU, database tampering, digest-bound approvals, agent setup, MCP stdio
boundaries, future GitHub-token boundaries, and supply-chain risk.

## Privacy boundary

The core, CLI, and Mac app are local-first. Submitted review data is written to
the local SQLite database described in [the privacy guide](docs/privacy.md).
Review Desk v0.7.0 has no network client or telemetry upload path; optional
metadata-only metrics are off by default and stored locally in SQLite when
explicitly enabled. Any automatic update check or
crash-report behavior in the shipped binary is **UNVERIFIED**; the inspected
source has no Review Desk network client or analytics/crash SDK.

