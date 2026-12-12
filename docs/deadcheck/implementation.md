# Dependency evidence in this build

The Rust core captures the review and dependency inputs, invokes a separate Deadcheck Go executable, verifies its report and evaluates approval rules. Both the Mac app and the CLI call the same verdict transaction.

[Before](screens/before.png) · [Offline](screens/offline.png) · [Approval blocked](screens/blocked.png) · [Fix verified](screens/passed.png)

The screenshots show a sample review in the native app. The same change from 1.0.0 to 1.0.1 appears before and after integration. In round one a local test registry reports a synthetic critical advisory, DEMO-017. Round two updates the dependency to 1.0.2. Both project rules are active in this example.

## Privacy and setup

There is no requirement to enable a scanner. By default, health lookups are off and approval is advisory. No opt-in means no scanner process, including its version probe. A dependency edit still creates local snapshot data. A source-only edit starts no scanner.

To make a **single** online scan, open Evidence and choose **Allow once and scan**, or run the following command with the review ID and round you intend to inspect.

```sh
review-desk evidence run 4 --round 2 --allow-network --json
review-desk evidence show 4 --round 2
```

When enabled, the Go process sends package names, ecosystems and versions to public registries and OSV. This can disclose private names, development packages and dependencies from the base revision. Its default destinations include registry.npmjs.org, proxy.golang.org, pypi.org and api.osv.dev. Only supported manifests and their companions are staged. Do not grant access for sensitive projects. The executable is trusted code running as your local user. The staging directory and sanitized environment are not an operating-system sandbox.

Settings → Evidence is a persistent all-project opt-in. The CLI also recognizes REVIEW_DESK_ALLOW_NETWORK=1 or 0 and an explicit --allow-network. These controls rely on the local user's authority. An agent able to run arbitrary commands as that user can supply the same flags. A repository can always forbid lookups with the following two lines in its root .review-desk.toml file.

```toml
[providers.deadcheck]
allow_network = false
```

Setting that value to true cannot supply consent. A repository binary setting is ignored. Use an absolute REVIEW_DESK_DEADCHECK_BIN path for a trusted override. The bundled app and CLI prefer the adjacent Deadcheck executable before searching absolute PATH entries and standard Go or Homebrew locations outside the submitted project.

## Optional approval rules

Add either or both settings to the project's root .review-desk.toml. The [example file](project-policy.example.toml) is inactive until you install its settings in a project. This build supports the keys shown here.

```toml
[review_policy]
require_complete_coverage = true
block_new_critical_vulnerabilities = true
```

- **Coverage** requires complete direct dependency checks, including development dependencies. Complete coverage can coexist with findings.
- **New critical vulnerabilities** additionally compares critical advisories against the same root, package and advisory ID in the pinned base. Review Desk uses CVSS 9.0 or above when available and the provider's critical classification when the numeric score is missing. The provider itself may label lower scores critical in the findings list. A matching confirmed base advisory is pre-existing. A missing baseline check blocks approval until the comparison is possible. A renamed project root can be treated as a new introduction.
- Either rule requires sufficient direct evidence. A missing, interrupted, unsupported, skipped, failed, incomplete or mismatched run cannot satisfy an enabled rule. Enforcing coverage while permanently forbidding lookups can therefore leave approval blocked. Request changes and close remain available. Without enabled rules, a valid project can be approved with offline or missing evidence.
- A skipped submission does not bypass policy. Use the Evidence view to obtain a fresh scan. A retry supersedes the earlier result as soon as it starts. Retry an interrupted run to clear pending status. The latest undecided round is checked again inside the approval transaction. Successful enforced approvals store the run ID, snapshot digest, rules and timestamp.
- Base, captured-round and current restrictions are combined conservatively. Removing a protection from the working tree does not relax a captured review. Start a fresh review after an intentional policy relaxation or a base change in an enforced review. Invalid configuration must be fixed.
- This is a Review Desk decision gate. It does not block Git operations or defend against someone with write access to the local database. It has no administrator override or exception workflow.

## Reproducibility and limits

The existing review snapshot digest stays unchanged. For dependency changes a second SHA-256 digest binds that identity to the serialized base and candidate inputs, absence markers and captured restrictions. The store checks both digests before running a provider, saving results and deciding approval. When the repository is available, approval also checks the current snapshot and compares dependency inputs, including large lockfiles omitted from the diff. Affected roots are isolated. A lock-only change uses its associated manifest from the pinned base. A rerun never substitutes later working-copy packages. Unknown, conflicted, symlinked, ignored or oversized inputs are reported as gaps. The diff viewer retains its 512 KiB text limit. Separate npm lock capture supports up to 8 MiB per lock and a 64 MiB aggregate budget for additional large locks. The base input inventory has its own 64 MiB budget.

Deadcheck health checks direct npm packages with a matching lockfile, direct Go module requirements and pinned Python requirements. Indirect advisory checks remain unsupported. Other detected formats, including Cargo, Yarn and pnpm locks, cannot meet the strict rules. The runner has a 25-second budget across all affected roots, including baseline checks. Verified inputs can produce different results on a later run as advisory data changes. Raw scanner JSON, including scores and grades, is not saved for new runs.

Opening an existing database with this build upgrades it to schema v7 and creates a versioned backup first. Earlier rounds remain readable. They lack replayable input records, so resubmit them for verified scanning. Use matching app and CLI builds because older versions refuse newer databases. The [SQLite migration](../../src/evidence/migration.sql) follows v6. Experimental databases that already have an unrelated evidence_runs table need a separate database path via REVIEW_DESK_DB.

## How evidence reaches a decision

1. CLI submission captures the dependency inputs and records an offline result by default. The --skip-evidence flag skips execution. MCP submissions capture inputs without starting a provider. A reviewer can run checks through the CLI or Mac app.
2. The [Rust provider interface](../../src/evidence/mod.rs) supplies capabilities, applicability and an execution context. The [Deadcheck adapter](../../src/evidence/deadcheck.rs) stages affected roots separately and invokes the external Go executable with JSON output. The adapter checks scope, totals, dependency checks and npm lockfile resolutions. It maps output to evidence.v1 with coverage, findings and execution status. Only Deadcheck ships as a provider in this change.
3. The store reserves a generation before starting the process. It releases the database lock while the scan runs. An older attempt cannot supersede a newer retry. The Mac app reads dependency_evidence and requests run_evidence through the local bridge. Agent reports still use the existing evidence operation and stay unverified.
4. The approval transaction checks the latest round and applies project rules to local results. The review export includes provider_evidence with all saved runs and any enforced approval receipt. It excludes private scanner input copies. Deleting a review removes the associated records.

The native Evidence view is available on macOS. Windows uses the shared verdict check and the CLI for scanner details. Transitive graph expansion, inline fix suggestions and automatic exception workflows remain outside this implementation.

## Build and test

Use a compatible Deadcheck build with per-dependency checks and version-source fields. Tests used the v0.2.0-dev source tree in a sibling directory named deadcheck-main. Older binaries may return incompatible JSON. To bundle the separate binary on macOS, build it outside the reviewed project and pass its absolute path to the packaging script.

```sh
scanner_dir=$(mktemp -d)
(cd ../deadcheck-main && go build -mod=readonly -trimpath -o "$scanner_dir/deadcheck" .)
REVIEW_DESK_BUNDLE_DEADCHECK="$scanner_dir/deadcheck" make app
make check
make check-app
python3 scripts/test-deadcheck.py target/debug/review-desk "$scanner_dir/deadcheck"
```

The final test runs the actual Go executable against a temporary local HTTP server with synthetic npm and OSV data. It checks offline defaults, lockfile replay after a working-tree edit, a new advisory against the pinned base and a passing revision.
