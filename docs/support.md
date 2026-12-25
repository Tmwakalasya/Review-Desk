# Support

For product questions, reproducible bugs, and help with setup, use [GitHub
Issues](https://github.com/Tmwakalasya/Review-Desk/issues). Include only the
minimum diagnostic detail needed; review databases and generated HTML reports
can contain source code, diffs, comments, filenames, and repository names.

For a security vulnerability, use GitHub's private vulnerability reporting as
described in [SECURITY.md](../SECURITY.md), not a public issue. There is no
security email address.

## Useful local checks

The following commands report local paths without uploading data:

```sh
review-desk db
```

If a report was generated without `--output`, look in the operating system
temporary directory for `review-desk-<review-id>.html`. If a custom database
was selected, check `REVIEW_DESK_DB` and the command output before sharing any
files.

For a machine-readable copy of a review, run `review-desk export REVIEW_ID`
or provide `--output FILE`. Deletion is intentionally not exposed through the agent-reachable CLI. Use the confirmed **Delete Review…** action in the desktop app; see [Privacy and local data](privacy.md) for retention and backup/WAL details.

For migration failures or a damaged database, follow [database recovery](recovery.md).
Verify a disposable copy before choosing a recovered database. Never attach a
database or backup to a public issue.

For platform-specific preview prerequisites and known gaps, see
[docs/windows.md](windows.md), [docs/linux.md](linux.md), and the
[v0.9.0 release notes](releases/v0.9.0.md).

Support cannot confirm behavior not covered by the v0.9.0 source (or signed
v0.8.0 macOS release) and release metadata. In particular, automatic update
checks and crash-report submission by shipped binaries are **UNVERIFIED**.
