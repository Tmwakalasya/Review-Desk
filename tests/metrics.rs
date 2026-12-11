mod common;

use common::Repository;
use review_desk::metrics::RETENTION_DAYS;
use review_desk::snapshot;
use review_desk::store::{NewReview, Store, Verdict, now};
use rusqlite::Connection;
use std::process::Command;

fn setup() -> (Repository, Store) {
    let repo = Repository::new();
    repo.write("a.txt", "one\n");
    repo.commit();
    repo.write("a.txt", "two\n");
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let captured = snapshot::capture(&repo.0, &base).unwrap();
    let path = repo.0.join("metrics.db");
    let mut store = Store::open(&path).unwrap();
    store.enable_metrics().unwrap();
    store
        .create_review(
            &NewReview {
                title: "Metrics test",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &captured,
        )
        .unwrap();
    (repo, store)
}

#[test]
fn metrics_are_off_by_default_and_collect_only_allowlisted_metadata() {
    let repo = Repository::new();
    let path = repo.0.join("metrics.db");
    let store = Store::open(&path).unwrap();
    assert!(!store.metrics_status().unwrap().enabled);
    assert_eq!(store.metrics_status().unwrap().event_count, 0);
    let conn = Connection::open(path).unwrap();
    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(metrics_events)")
        .unwrap()
        .query_map([], |row| row.get(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        columns,
        ["id", "event", "occurred_at", "app_version", "platform"]
    );
}

#[test]
fn review_loop_events_are_recorded_and_disable_stops_new_events() {
    let (_repo, mut store) = setup();
    assert_eq!(store.metrics_status().unwrap().event_count, 2); // activation + start
    store
        .set_verdict(1, 1, Verdict::ChangesRequested, Some("Please revise."))
        .unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, 3);
    store.disable_metrics().unwrap();
    store.close(1).unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, 3);
}

#[test]
fn delete_removes_events_and_disables_collection() {
    let (_repo, mut store) = setup();
    store.delete_metrics().unwrap();
    let status = store.metrics_status().unwrap();
    assert!(!status.enabled);
    assert_eq!(status.event_count, 0);
}

#[test]
fn old_events_are_pruned_when_metrics_are_written() {
    let (repo, mut store) = setup();
    let path = repo.0.join("metrics.db");
    let conn = Connection::open(path).unwrap();
    let old = now().unwrap() - RETENTION_DAYS * 24 * 60 * 60 - 1;
    conn.execute(
        "INSERT INTO metrics_events (event, occurred_at, app_version, platform)
         VALUES ('command_failed', ?1, 'test', 'test')",
        [old],
    )
    .unwrap();
    drop(conn);
    store.record_metric_failure().unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, 3);
}

#[test]
fn status_excludes_old_events_without_mutating_the_database() {
    let (repo, mut store) = setup();
    let path = repo.0.join("metrics.db");
    let conn = Connection::open(&path).unwrap();
    let old = now().unwrap() - RETENTION_DAYS * 24 * 60 * 60 - 1;
    conn.execute(
        "INSERT INTO metrics_events (event, occurred_at, app_version, platform)
         VALUES ('command_failed', ?1, 'test', 'test')",
        [old],
    )
    .unwrap();
    drop(conn);

    let ro =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let ro_status = review_desk::metrics::status(&ro).unwrap();
    assert_eq!(ro_status.event_count, 2);
    assert!(ro_status.oldest_event_at.unwrap() > old);
    assert_eq!(store.metrics_status().unwrap(), ro_status);

    // status() must be strictly read-only and leave the expired row untouched.
    let raw_count: i64 = ro
        .query_row("SELECT COUNT(*) FROM metrics_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(raw_count, 3);
    drop(ro);

    // Writes still prune expired rows.
    store.record_metric_failure().unwrap();
    let verify = Connection::open(&path).unwrap();
    let pruned_count: i64 = verify
        .query_row("SELECT COUNT(*) FROM metrics_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pruned_count, 3);
}

#[test]
fn closing_an_already_closed_review_is_idempotent_for_metrics() {
    let (_repo, mut store) = setup();
    let before = store.metrics_status().unwrap().event_count;
    store.close(1).unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, before + 1);
    store.close(1).unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, before + 1);
}

#[test]
fn failure_metrics_respect_explicit_db_flag() {
    let repo = Repository::new();
    let prod_db = repo.0.join("prod.db");
    let custom_db = repo.0.join("custom.db");
    let missing_db = repo.0.join("missing.db");

    let mut prod_store = Store::open(&prod_db).unwrap();
    prod_store.enable_metrics().unwrap();
    let prod_before = prod_store.metrics_status().unwrap().event_count;
    drop(prod_store);

    // Failing with a nonexistent --db path must neither create it nor touch prod.db.
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["mcp", "--db", missing_db.to_str().unwrap()])
        .env("REVIEW_DESK_DB", &prod_db)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!missing_db.exists());
    let prod_store = Store::open(&prod_db).unwrap();
    assert_eq!(
        prod_store.metrics_status().unwrap().event_count,
        prod_before
    );
    drop(prod_store);

    // Failing with an existing --db path (metrics enabled) records command_failed there
    // and leaves prod.db untouched.
    let mut custom_store = Store::open(&custom_db).unwrap();
    custom_store.enable_metrics().unwrap();
    let custom_before = custom_store.metrics_status().unwrap().event_count;
    drop(custom_store);

    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["mcp", "--db", custom_db.to_str().unwrap()])
        .env("REVIEW_DESK_DB", &prod_db)
        .output()
        .unwrap();
    assert!(!output.status.success());

    let prod_store = Store::open(&prod_db).unwrap();
    assert_eq!(
        prod_store.metrics_status().unwrap().event_count,
        prod_before
    );
    drop(prod_store);

    let custom_store = Store::open(&custom_db).unwrap();
    assert_eq!(
        custom_store.metrics_status().unwrap().event_count,
        custom_before + 1
    );
    drop(custom_store);

    let conn = Connection::open(&custom_db).unwrap();
    let failed_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM metrics_events WHERE event = 'command_failed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(failed_count, 1);
    drop(conn);

    // Inline --db=VALUE form is also respected even when argument parsing fails.
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args([
            "mcp",
            &format!("--db={}", custom_db.to_str().unwrap()),
            "--not-a-valid-flag",
        ])
        .env("REVIEW_DESK_DB", &prod_db)
        .output()
        .unwrap();
    assert!(!output.status.success());

    let prod_store = Store::open(&prod_db).unwrap();
    assert_eq!(
        prod_store.metrics_status().unwrap().event_count,
        prod_before
    );
    drop(prod_store);

    let custom_store = Store::open(&custom_db).unwrap();
    assert_eq!(
        custom_store.metrics_status().unwrap().event_count,
        custom_before + 2
    );
    drop(custom_store);

    // Failing hook invocations with --db also isolate failure metrics from prod.db.
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["hook", "stop", "--db", custom_db.to_str().unwrap(), "extra"])
        .env("REVIEW_DESK_DB", &prod_db)
        .output()
        .unwrap();
    assert!(!output.status.success());

    let prod_store = Store::open(&prod_db).unwrap();
    assert_eq!(
        prod_store.metrics_status().unwrap().event_count,
        prod_before
    );
    drop(prod_store);

    let custom_store = Store::open(&custom_db).unwrap();
    assert_eq!(
        custom_store.metrics_status().unwrap().event_count,
        custom_before + 3
    );
    drop(custom_store);

    // Without --db (or when --db appears only after `--`), failures still record in prod.db.
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["show", "--", "--db", custom_db.to_str().unwrap()])
        .env("REVIEW_DESK_DB", &prod_db)
        .output()
        .unwrap();
    assert!(!output.status.success());

    let prod_store = Store::open(&prod_db).unwrap();
    assert_eq!(
        prod_store.metrics_status().unwrap().event_count,
        prod_before + 1
    );
    drop(prod_store);

    let custom_store = Store::open(&custom_db).unwrap();
    assert_eq!(
        custom_store.metrics_status().unwrap().event_count,
        custom_before + 3
    );
}
