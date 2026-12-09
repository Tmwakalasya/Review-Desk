# Review Desk threat model

Status: reviewed 2026-12-09 for the v0.6.0 Mac release, the RD-N01/RD-N02
implementation on which it depends, and the optional RD-N17 runner.

## Security claim and scope

Review Desk records and enforces human approval of an exact local review
snapshot. The claim is deliberately limited: it does not say that an agent
cannot bypass Review Desk, that a repository is trustworthy, or that the local
database is tamper-proof.

In scope are the Rust core and CLI, the Mac app's Rust bridge, local SQLite
storage, Git working-tree capture, project setup, and the optional Claude Code
hooks. GitHub tokens, GitHub Actions, MCP, hosted services, and Windows are not
implemented in v0.6.0; they are treated as future integration boundaries.

## Assets and trust boundaries

| Asset | Boundary | Security property |
| --- | --- | --- |
| Captured paths, patches, and source text | Repository to Review Desk | Capture the intended repository snapshot without executing repository content or reading symlink targets. |
| Verdict and round identity | Reviewer/app to SQLite | A verdict applies to the round and snapshot the reviewer selected. |
| Review database and reports | Local user account to filesystem | Confidentiality and integrity are best-effort local filesystem properties, not cryptographic guarantees. |
| Agent instructions and hooks | Review Desk setup to agent runtime | Setup changes only previewed, user-owned files and never provides an agent approval operation. |
| Optional local runner | Reviewer consent to an OS sandbox | A command may inspect or modify only the selected repository, within best-effort OS limits. |
| Future tokens and remote checks | External provider to Review Desk | Not trusted or consumed by this release. |

The reviewer and the local user account are trusted to make decisions. A
malicious repository, coding agent, Git configuration, Git helper, untrusted
local process, or compromised dependency is not trusted.

## Threats and disposition

Severity is the impact if the stated attacker succeeds in the current release.
“Closed” means a control and regression coverage exist; it does not mean the
product is generally tamper-proof.

| ID | Threat | Severity | Control / evidence | Status |
| --- | --- | --- | --- | --- |
| T01 | Repository content contains prompt-injection text telling the reviewer or agent to approve, ignore files, or disclose data. | High | Repository text is displayed as review data only. No content is interpreted as Review Desk instructions; agent approval is not exposed by the CLI or bridge. `tests/capture.rs` also verifies rendered source remains inert. | Closed |
| T02 | A symlink or path causes Review Desk to read outside the repository or overwrite an outside file during setup. | High | Capture uses `symlink_metadata` and records symlink targets without reading them. Setup rejects instruction-file symlinks outside the repository and writes through the resolved in-repository target. Paths passed to Git are after `--`; setup commands quote shell metacharacters. Symlink and setup tests cover repository-controlled path traversal. | Closed for repository-controlled traversal; same-user swap race is residual |
| T03 | A repository path, filename, Git attribute, diff driver, or text converter executes attacker-controlled code. | High | Capture uses `--no-ext-diff` and `--no-textconv`; Git operations are passed as argument arrays and repository paths are not shell snippets. `tests/capture.rs::never_executes_repository_diff_helpers` is a regression test. | Closed |
| T04 | A file changes while capture is running, producing a patch or digest for content the reviewer did not see. | High | The captured text and patch share one read; Git status, untracked paths, HEAD, and regular-file identity are rechecked after capture. A mid-capture mutation regression test exists in `src/snapshot.rs`. | Closed |
| T05 | A stale approval is shown as current after the working tree changes or a new round arrives. | High | Approval stores a versioned snapshot digest, checks the current digest before approval, derives stale status in list/detail views, and requires writes to name the latest round. Hook tests cover stale approvals and round ownership. | Closed |
| T06 | An agent alters a verdict, deletes audit history, or marks its own evidence trusted through an agent-facing path. | High | There is no agent approval command, bridge operation, or evidence-trust operation. All verdict writes require the explicit round and are performed through the local store; the local database remains a user-account trust boundary. | Closed for agent paths; local tampering is residual risk |
| T07 | An agent or local process edits SQLite, WAL, backup, or permissions to forge a review or damage an upgrade. | Medium | Unix databases and sidecars are restricted to mode 0600; database upgrades make and validate a backup, enable foreign keys, and run integrity checks. This is not protection from a process already able to act as the same user. | Residual medium |
| T08 | Claude Code setup injects a command, changes unrelated settings, or installs a hook that cannot be removed safely. | Medium | Setup previews exact before/after content, rejects changed previews, uses atomic writes, preserves unrelated JSON, validates session IDs, and owns only marked instruction blocks and Review Desk hook entries. Hooks fail open and user interruption remains possible. | Closed; fail-open behavior is intentional |
| T09 | A report, comment, filename, or source file leaks through telemetry or an unintended network path. | Medium | The inspected v0.6.0 source has no Review Desk network client, telemetry, analytics, or crash SDK; reports are explicitly local files. Browser navigation to GitHub is user-invoked and outside the core data path. | Closed for inspected source; shipped-host behavior remains UNVERIFIED |
| T10 | A future GitHub token or remote check is accepted with excess authority or mistaken identity. | High | v0.6.0 has no GitHub token handling, GitHub importer, or remote approval gate. RD-N08/RD-N09 must define least privilege, exact-SHA mapping, token redaction, and stale/failed-run behavior before implementation. | Out of scope; no open release risk |
| T11 | A dependency, vendored syntax highlighter, build tool, or release artifact is compromised. | High | Rust dependency versions are pinned in `Cargo.toml`/`Cargo.lock`; CI selects an explicit Rust toolchain for its checks; the Mac artifact is signed and notarized; syntax highlighting runs as data-to-token conversion and Swift verifies source reconstruction. No dependency is granted repository write or network authority by Review Desk. | Residual medium; supply-chain process risk remains |
| T12 | Resource exhaustion uses huge files, too many files, pathological diffs, or oversized comments to deny review. | Low | Capture caps files at 300 and displayed content at 512 KiB, Git output at 8 MiB, diff work at two seconds, and comments at 20,000 characters. | Closed |
| T13 | A malicious fixture run by the optional runner writes outside the repository, reaches the network, or runs indefinitely. | High | RD-N17 requires the interactive `RUN` consent phrase, uses macOS `sandbox-exec` with default deny and no network permission, bounds each output stream, and terminates after a timeout. Malicious-fixture and timeout tests exist. | Closed for tested macOS path; residual same-user/kernel/OS-sandbox risk |

## Residual risk and decisions

No high or critical threat is open for the implemented v0.6.0 local review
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

Before adding GitHub, MCP, evidence, or hosted functionality, update this
model with the new trust boundaries and tests. In particular, no future
integration may add an agent approval operation or treat agent-reported data as
verified human or local-runner evidence.

The optional runner is not a security boundary against the reviewer’s own
account, a compromised kernel/OS, sandbox escapes, or commands that deliberately
destroy files inside the selected repository. It is macOS-only in this release;
other platforms fail closed rather than silently running unsandboxed. Runner
output is returned to the terminal only, is capped per stream, and is not
stored as evidence, uploaded, or sent to telemetry.

## Verification checklist

The RD-N03 pass is supported by the existing automated checks:

- `cargo test` — capture races, symlink handling, unsafe Git helpers, setup
  quoting/permissions, database permissions/migrations, stale approvals, and
  hook behavior.
- `cargo fmt --check` and `cargo clippy --all-targets --all-features -- -D warnings`
  — source hygiene and denied-warning checks.
- Manual source review — bridge requests use `deny_unknown_fields`; no agent
  approval/evidence-trust operation or Review Desk network client exists.

This document is a release threat-model record, not a penetration-test report
or a claim of formal verification.
