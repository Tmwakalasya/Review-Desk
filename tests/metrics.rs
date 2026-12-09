mod common;

use common::Repository;
use review_desk::metrics::RETENTION_DAYS;
use review_desk::snapshot;
use review_desk::store::{NewReview, Store, Verdict, now};
use rusqlite::Connection;
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::process::{Command, Stdio};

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
fn status_prunes_old_events_without_recording_a_new_event() {
    let (repo, store) = setup();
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

    assert_eq!(store.metrics_status().unwrap().event_count, 2);
}

#[cfg(unix)]
#[test]
fn runner_failures_do_not_record_metrics() {
    let repo = Repository::new();
    let path = repo.0.join("metrics.db");
    let mut store = Store::open(&path).unwrap();
    store.enable_metrics().unwrap();
    let before = store.metrics_status().unwrap().event_count;
    drop(store);

    let mut child = Command::new("script")
        .args([
            "-q",
            "/dev/null",
            env!("CARGO_BIN_EXE_review-desk"),
            "run",
            "--repo",
            repo.0.to_str().unwrap(),
            "--timeout-ms",
            "1000",
            "--max-log-bytes",
            "128",
            "--",
            "/bin/false",
        ])
        .env("REVIEW_DESK_DB", &path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"RUN\n").unwrap();
    input.flush().unwrap();
    let output = child.wait_with_output().unwrap();
    drop(input);
    assert!(!output.status.success());

    let store = Store::open(&path).unwrap();
    assert_eq!(store.metrics_status().unwrap().event_count, before);
}
