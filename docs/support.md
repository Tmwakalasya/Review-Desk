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
or provide `--output FILE`. To remove stored review data, use an explicit
scope and confirmation: `review-desk delete REVIEW_ID --confirm` or
`review-desk delete --all --confirm`. Deletion reports a post-delete
verification and does not remove reports, repositories, or user-owned setup
files. See [Privacy and local data](privacy.md) for retention and backup/WAL
details.

Support cannot confirm behavior not covered by the v0.6.0 source or release
metadata. In particular, automatic update checks and crash-report submission
by the shipped binary are **UNVERIFIED**.
