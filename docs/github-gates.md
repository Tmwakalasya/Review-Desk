# GitHub Actions evidence & exact-SHA approval gates

Review Desk stays local-first with no built-in network client. The two reviewer
CLI commands below connect external GitHub Actions metadata and commit-exact
checks to your local `reviews.db`:

## 1. Import a GitHub Actions workflow run (RD-N08)

Fetch the workflow run JSON externally (for example via `gh api`) and bind it
to the exact round commit SHA and `snapshot_digest`:

```sh
gh api repos/OWNER/REPO/actions/runs/RUN_ID > run.json
review-desk evidence import-github REVIEW_ID \
  --round ROUND_NUMBER \
  --digest SNAPSHOT_DIGEST \
  --input run.json
```

Rules enforced by the importer:
- Rejects payloads whose `head_sha` does not match the round's full 40-char commit SHA.
- Rejects payloads whose `--digest` does not match the round's `snapshot_digest`.
- Incomplete runs (`queued`, `in_progress`, etc.) never resolve to `success`.
- Failed, cancelled, timed-out, or action-required runs trigger the high-level
  `reported_check_failure` attention signal.
- Stored with `provenance = 'github_actions'` and `verified = false` because local
  JSON imports are not cryptographically attested against GitHub's servers.
- Earlier rounds' imported runs automatically show `stale: true` after resubmission.
- Not exposed over MCP or the desktop bridge.

## 2. Verify exact-SHA approval (RD-N09)

```sh
review-desk check-approval REVIEW_ID \
  --sha FULL_40_CHAR_COMMIT_SHA \
  --repo /path/to/repo \
  --require-green-ci \
  --json
```

Deterministic exit codes:
- `0` — latest round is explicitly approved, review is not closed, commit SHA
  matches verbatim, optional working-tree digest matches, and (with
  `--require-green-ci`) non-stale `github_actions` evidence is green.
- `2` — mismatch or stale state (SHA mismatch, superseded round, missing commit
  SHA, dirty working tree / digest mismatch, or missing/failing/pending CI).
- `3` — review is unapproved or closed.

Live GitHub Check Run posting and cryptographic webhook/OIDC attestation remain
future server-side work once beta validation confirms demand.
