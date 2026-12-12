CREATE TABLE evidence_runs (
    id              INTEGER PRIMARY KEY,
    round_id        INTEGER NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
    provider_id     TEXT    NOT NULL,
    provider_ver    TEXT,
    kind            TEXT    NOT NULL CHECK (kind IN ('dependency', 'sast', 'secrets', 'tests')),
    snapshot_digest TEXT    NOT NULL,
    status          TEXT    NOT NULL CHECK (status IN (
                        'completed', 'partial', 'failed', 'timed_out',
                        'unavailable', 'skipped_offline_policy'
                    )),
    network_used    INTEGER NOT NULL DEFAULT 0,
    duration_ms     INTEGER,
    warnings_json   TEXT    NOT NULL DEFAULT '[]',
    raw_json        TEXT,
    started_at      INTEGER NOT NULL,
    completed_at    INTEGER
);
CREATE INDEX evidence_runs_by_round ON evidence_runs(round_id, provider_id);
CREATE TABLE evidence_coverage (
    id               INTEGER PRIMARY KEY,
    run_id           INTEGER NOT NULL REFERENCES evidence_runs(id) ON DELETE CASCADE,
    scope            TEXT    NOT NULL,
    ecosystem        TEXT,
    check_type       TEXT    NOT NULL,
    status           TEXT    NOT NULL CHECK (status IN (
                         'complete', 'partial', 'unsupported', 'failed', 'skipped'
                     )),
    checked_count    INTEGER NOT NULL DEFAULT 0,
    unverified_count INTEGER NOT NULL DEFAULT 0,
    reason           TEXT
);
CREATE INDEX evidence_coverage_by_run ON evidence_coverage(run_id);
CREATE TABLE evidence_findings (
    id                INTEGER PRIMARY KEY,
    run_id            INTEGER NOT NULL REFERENCES evidence_runs(id) ON DELETE CASCADE,
    round_id          INTEGER NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
    fingerprint       TEXT    NOT NULL,
    category          TEXT    NOT NULL CHECK (category IN (
                          'vulnerability', 'deprecation', 'maintenance',
                          'license', 'sast', 'secret', 'test_failure'
                      )),
    severity          TEXT    NOT NULL CHECK (severity IN ('critical', 'warning', 'info')),
    verification      TEXT    NOT NULL CHECK (verification IN ('confirmed', 'unverified', 'heuristic')),
    title             TEXT    NOT NULL,
    description       TEXT,
    file_path         TEXT,
    line              INTEGER,
    package_name      TEXT,
    ecosystem         TEXT,
    affected_version  TEXT,
    suggested_version TEXT,
    advisory_id       TEXT,
    dependency_path   TEXT    NOT NULL DEFAULT '[]',
    metadata_json     TEXT    NOT NULL DEFAULT '{}'
);
CREATE INDEX evidence_findings_by_round ON evidence_findings(round_id, fingerprint);
CREATE INDEX evidence_findings_by_file ON evidence_findings(round_id, file_path);
CREATE TABLE evidence_snapshots (
    round_id INTEGER PRIMARY KEY REFERENCES rounds(id) ON DELETE CASCADE,
    inputs_digest TEXT NOT NULL,
    inputs_json TEXT NOT NULL,
    restrictions_json TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 0,
    finished INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE approval_receipts (
    round_id INTEGER PRIMARY KEY REFERENCES rounds(id) ON DELETE CASCADE,
    run_id INTEGER NOT NULL REFERENCES evidence_runs(id),
    snapshot_digest TEXT NOT NULL,
    rules_json TEXT NOT NULL,
    approved_at INTEGER NOT NULL
);
CREATE TRIGGER evidence_binding BEFORE INSERT ON evidence_runs
WHEN NEW.snapshot_digest IS NOT (SELECT snapshot_digest FROM rounds WHERE id=NEW.round_id)
  OR NOT EXISTS(SELECT 1 FROM evidence_snapshots WHERE round_id=NEW.round_id)
BEGIN SELECT RAISE(ABORT, 'Evidence snapshot mismatch'); END;
