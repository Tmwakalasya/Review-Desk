# Review Desk threat model

Status: reviewed for v0.10.0 on `main` (and the signed v0.8.0 Mac release),
including stable snapshot capture, pre-approval snapshot digest binding,
full-diff approval guard, opt-in `127.0.0.1` local browser UI (`review-desk ui` /
`review`), offline GitHub Actions evidence import, exact-SHA approval
verification, MCP stdio integration, universal 5-agent setup, and local opt-in
metrics.

## Security claim and scope

Review Desk records and enforces human approval of an exact local review
snapshot. The claim is deliberately limited: it does not say that an agent
cannot bypass Review Desk, that a repository is trustworthy, or that the local
database is tamper-proof.

In scope are the Rust core and CLI, the opt-in local browser HTTP server
(`review-desk ui` / `review`), the Mac app's Rust bridge, the Tauri 2
Windows and Linux desktop previews, the MCP stdio server, local SQLite storage,
Git working-tree capture, offline GitHub Actions evidence import
(`evidence import-github`) and exact-SHA approval verification
(`check-approval`), project setup, and the optional Claude Code hooks. Live
GitHub tokens, GitHub Check Run posting, webhook/OIDC attestation, hosted
services, and any local command runner are out of scope for v0.10.0; they are
treated as future integration boundaries.

## Assets and trust boundaries

| Asset | Boundary | Security property |
| --- | --- | --- |
| Captured paths, patches, and source text | Repository to Review Desk | Capture the intended repository snapshot without executing repository content or reading symlink targets. |
| Verdict and round identity | Reviewer/app to SQLite | A verdict applies to the round and snapshot the reviewer selected. |
| Review database and reports | Local user account to filesystem | Confidentiality and integrity are best-effort local filesystem properties, not cryptographic guarantees. |
| Agent instructions and hooks | Review Desk setup to agent runtime | Setup changes only previewed, user-owned files and never provides an agent approval operation. |
| MCP stdio server | Coding agent to Review Desk | Exposes only the agent read/write tool allowlist (`review.submit`, `review.status`, `review.feedback`, `review.resubmit`, `review.evidence`) scoped to an explicit `--repo-root` allowlist; `review.status` returns redacted metadata only (private comments remain hidden until decision), and no approval or verdict mutation tool is exposed. |
| Local browser UI (`review-desk ui` / `review`) | Browser to loopback HTTP server | Opt-in only when explicitly invoked; binds strictly to `127.0.0.1`, authenticates via 256-bit OS-CSPRNG per-session token (`HttpOnly; SameSite=Strict` cookie or `X-Review-Desk-Token`), validates `Host`, `Origin`, and `Sec-Fetch-Site` against DNS rebinding and CSRF, serves embedded offline assets/fonts only, and routes all mutations through the same bridge invariants. |
| Offline imported CI evidence & future remote tokens | External provider to Review Desk | Local `evidence import-github` JSON is bound to an exact 40-char commit SHA and `snapshot_digest` and stored as `verified = false` (not cryptographically attested). Live GitHub tokens and remote API calls are not trusted or consumed by this release. |

The reviewer and the local user account are trusted to make decisions. A
malicious repository, coding agent, Git configuration, Git helper, untrusted
local process, or compromised dependency is not trusted.

## Threats and disposition

Severity is the impact if the stated attacker succeeds in the current release.
“Closed” means a control and regression coverage exist; it does not mean the
product is generally tamper-proof.

| ID | Threat | Severity | Control / evidence | Status |
| --- | --- | --- | --- | --- |
| T01 | Repository content contains prompt-injection text telling the reviewer or agent to approve, ignore files, or disclose data. | High | Repository text is displayed as review data only. No content is interpreted as Review Desk instructions; agent approval is not exposed by the CLI, MCP server, or bridge. `tests/capture.rs` also verifies rendered source remains inert. | Closed |
| T02 | A symlink or path causes Review Desk to read outside the repository or overwrite an outside file during setup. | High | Capture uses `symlink_metadata` and records symlink targets without reading them. Setup rejects instruction-file and `.mcp.json` symlinks outside the repository and writes through the resolved in-repository target. Paths passed to Git are after `--`; setup commands quote shell metacharacters. Symlink and setup tests cover repository-controlled path traversal. | Closed for repository-controlled traversal; same-user swap race is residual |
| T03 | A repository path, filename, Git attribute, diff driver, or text converter executes attacker-controlled code. | High | Capture uses `--no-ext-diff` and `--no-textconv`; Git operations are passed as argument arrays and repository paths are not shell snippets. `tests/capture.rs::never_executes_repository_diff_helpers` is a regression test. | Closed |
| T04 | A file changes while capture is running, producing a patch or digest for content the reviewer did not see. | High | The captured text and patch share one read; Git status, untracked paths, HEAD, and regular-file identity are rechecked after capture. A mid-capture mutation regression test exists in `src/snapshot.rs`. | Closed |
| T05 | Unreviewed working-tree edits are approved against an outdated round, or a newer round races a reviewer decision. | High | Approval records a versioned snapshot digest and checks the current working-tree digest before approving, blocking approval when unreviewed working-tree drift has occurred. In v0.9.0, the desktop UI also disables Approve while the round comparison view is open (requiring the full diff), and `check-approval` fails closed on SHA/digest mismatches, dirty working trees, or superseded rounds. Approved decisions remain final historical records after commit, and all reviewer writes must name the latest round. Store, CLI, and hook tests cover pre-approval digest binding, stale rounds, and round ownership. | Closed |
| T06 | An agent alters a verdict, reads private undecided comments, deletes audit history, or marks its own evidence trusted through an agent-facing path. | High | There is no agent approval command, MCP tool, bridge operation, or evidence-trust operation. `review.status` returns redacted status metadata only (private comments remain hidden until decision). All verdict writes require the explicit round and are performed through the local store; the local database remains a user-account trust boundary. | Closed for agent paths; local tampering is residual risk |
| T07 | An agent or local process edits SQLite, WAL, backup, or permissions to forge a review or damage an upgrade. | Medium | Unix databases and sidecars are restricted to mode 0600; database upgrades make and validate a backup, enable foreign keys, and run integrity checks. This is not protection from a process already able to act as the same user. | Residual medium |
| T08 | Agent setup injects a command, changes unrelated settings, or installs a hook or MCP config that cannot be removed safely. | Medium | Setup previews exact before/after content, rejects changed previews, uses atomic writes, preserves unrelated JSON/TOML, validates session IDs, and owns only marked instruction blocks, Review Desk MCP entries (removable via `--remove-mcp`), and Review Desk hook entries. Hooks fail open and user interruption remains possible. | Closed; fail-open behavior is intentional |
| T09 | A report, comment, filename, or source file leaks through telemetry or an unintended network path. | Medium | The inspected v0.10.0 source (and signed v0.10.0 Mac release) has no outbound Review Desk network client, telemetry upload path, analytics, or crash SDK; the opt-in local browser UI (`review-desk ui` / `review`) binds strictly to `127.0.0.1` with 256-bit token auth, `Host`/`Origin`/`Sec-Fetch-Site` checks, and offline bundled assets/fonts; `evidence import-github` reads a local file only, and optional local metrics are off by default and store allowlisted metadata only in SQLite. Reports and exports are explicitly local files. Browser navigation to GitHub is user-invoked and outside the core data path. | Closed for inspected source; shipped-host behavior remains UNVERIFIED |
| T10 | A GitHub token or imported/remote check is accepted with excess authority or mistaken identity. | High | v0.10.0 has no GitHub token handling, outbound network client, or remote Check Run posting. Offline `evidence import-github` and `check-approval` enforce exact 40-char commit SHA and `snapshot_digest` matching, reject incomplete runs as success, mark prior-round evidence stale, store imported records as `verified = false`, and are never exposed over MCP or the desktop bridge. Future live GitHub integrations must define least privilege, token redaction, and cryptographic attestation before implementation. | Closed for offline import/check; live tokens out of scope |
| T11 | A dependency, vendored syntax highlighter, build tool, or release artifact is compromised. | High | Rust dependency versions are pinned in `Cargo.toml`/`Cargo.lock`; CI selects an explicit Rust toolchain for its checks; the v0.10.0 Mac artifact is signed and notarized while Windows/Linux preview installers are currently unsigned; `scripts/install.sh` verifies SHA-256 checksums against `SHA256SUMS.txt`; syntax highlighting runs as data-to-token conversion and Swift verifies source reconstruction. No dependency is granted repository write or network authority by Review Desk. | Residual medium; supply-chain & preview-signing risk remains |
| T12 | Resource exhaustion uses huge files, too many files, pathological diffs, oversized comments, or oversized MCP messages to deny review. | Low | Capture caps files at 300 and bounds working-tree file reads and stored content at 512 KiB per side, Git output at 8 MiB, diff work at two seconds, comments at 20,000 characters, local HTTP headers/bodies at 32 KiB / 4 MiB with 15-second I/O timeouts, and MCP JSON-RPC messages at 1 MiB with a 30-second default request timeout. | Closed |
| T13 | A local command runner executes malicious repository code, writes outside the repository, reaches the network, or runs indefinitely. | High | Review Desk v0.10.0 does not execute repository commands; any optional local command runner remains out of scope for v0.10.0. Capture remains read-only with Git external diff and textconv helpers disabled. | Out of scope / deferred from v0.10.0 |

## Residual risk and decisions

No high or critical threat is open for the implemented v0.10.0 local review
loop under its documented local-user trust boundary. A same-user concurrent
process can still race setup between validation and replacement, and a process
with the user's filesystem privileges can modify the database, repository, or
agent configuration. Review Desk must not describe this as tamper-proof. The
path-traversal control is therefore closed for repository-controlled inputs,
not for a hostile same-user process.

Hooks intentionally fail open when their input or database cannot be read, so a
broken hook cannot trap a user in an agent session. This preserves user
control, but it is not an enforcement guarantee against interruption, disabled
hooks, or an agent that chooses not to submit.

Before adding GitHub, remote checks, local execution, or hosted functionality,
update this model with the new trust boundaries and tests. In particular, no
future integration may add an agent approval operation or treat agent-reported
data as verified human evidence.

## Verification checklist

This threat model is supported by the existing automated checks:

- `cargo test` — capture races, symlink handling (including `.mcp.json`), unsafe
  Git helpers, setup quoting/permissions, database permissions/migrations,
  pre-approval digest binding, MCP allowlist/redaction/size caps, and hook
  behavior.
- `cargo fmt --check` and `cargo clippy --all-targets --all-features -- -D warnings`
  — source hygiene and denied-warning checks.
- Manual source review — bridge and MCP requests reject unknown fields; no agent
  approval/evidence-trust operation or Review Desk network client exists.

This document is a release threat-model record, not a penetration-test report
or a claim of formal verification.
