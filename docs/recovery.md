# Database recovery

These instructions describe current `dev` and were verified with its CLI using
disposable databases. They do not promise recovery of damaged or missing data.
Use a copy throughout; never overwrite the original to test a recovery.

## Stop writers and preserve the evidence

1. Record `review-desk --version` and `review-desk db` from the environment that
   owns the inbox. Custom `REVIEW_DESK_DB` settings can select another database.
2. Quit the desktop app completely; closing its window is insufficient. Stop
   agents/hooks, MCP servers, and CLI processes that access this database. Keep
   them stopped while copying or changing the selected database.
3. Copy the database and any matching `-wal`, `-shm`, and `-journal` sidecars
   together into a private preservation directory. Keep their basenames together.
   Do not mix sidecars from different databases or discard a WAL: it may hold
   committed changes. Copying only the main file while writers run is unsafe.
4. Preserve any `<database>.vN.backup` files separately. These are pre-migration
   SQLite snapshots, not ongoing backups. They omit changes made after that
   backup and persist until manually removed. Existing valid backups are reused.

For a damaged active database, make a second copy of the preserved file set and
work on that second copy only. SQLite may need to recover its journal there.
Stop if integrity checks fail; retain the untouched preservation copy for help.

## Verify a migration backup without changing it

The following is a POSIX shell example (macOS/Linux), requiring `sqlite3` and
`review-desk` on PATH. Set `backup` to an actual standalone migration backup,
not a live database. Use a fresh directory each time; do not reuse a destination
that may have old sidecars. Windows users should perform the equivalent copies
and environment selection in their shell.

```sh
backup='/absolute/path/to/reviews.db.v5.backup'
umask 077
recovery_dir=$(mktemp -d "${TMPDIR:-/tmp}/review-desk-recovery.XXXXXX")
cp "$backup" "$recovery_dir/candidate.db"
chmod 600 "$recovery_dir/candidate.db"
sqlite3 -readonly "$recovery_dir/candidate.db" \
  'PRAGMA quick_check; PRAGMA user_version;'
```

Require `ok` from `quick_check` and record the schema version. A filename alone
is not proof of compatibility. Current `dev` understands schema 6. A newer CLI
may migrate an older candidate as soon as it opens it; a CLI that understands
only an older schema refuses a newer database. Never change `user_version` to
force compatibility. For rollback, use an app/CLI pair that supports the backup's
schema. For recovery into current `dev`, allow migration of the disposable copy.
Do not point the CLI directly at the preserved backup.

```sh
REVIEW_DESK_DB="$recovery_dir/candidate.db" review-desk db
REVIEW_DESK_DB="$recovery_dir/candidate.db" review-desk list --all
sqlite3 -readonly "$recovery_dir/candidate.db" \
  'PRAGMA quick_check; PRAGMA foreign_key_check; PRAGMA user_version;'
```

Confirm the printed path is the candidate, integrity is `ok`, foreign-key check
prints no rows, and the schema is supported. Inspect expected reviews (replace
`1` with an ID from the list):

```sh
REVIEW_DESK_DB="$recovery_dir/candidate.db" review-desk show 1 --diff
REVIEW_DESK_DB="$recovery_dir/candidate.db" review-desk export 1 \
  --output "$recovery_dir/review-1.json"
```

Check titles, round counts, comments, decisions, and captured content against
what you expect. Integrity checks alone cannot establish that all history is
present. JSON exports are inspection/archival files; there is no JSON import
command for restoring a database.

## Select a verified recovery

Keep the original and preservation copy untouched. After all processes using
the candidate have exited, move the verified candidate and any matching sidecars
together to a new private, durable directory. Configure the app, CLI and MCP
launch environments to select that exact path with `REVIEW_DESK_DB`; shell
variables do not automatically configure a Finder-launched Mac app. Verify each
client's selected inbox before resuming agents. Keep the app and CLI compatible.
If you cannot confirm the app's selection, continue CLI-only and seek support.

Recovery files, exports, and migration backups contain source and comments.
After deciding what to retain, clean up disposable copies explicitly; deleting
a review or uninstalling the app does not remove them. See [privacy](privacy.md)
for deletion scope and [support](support.md) for reporting a failure.
