//! Upgrading people's databases. The migration list is passed in, so these
//! tests exercise the upgrade machinery independently of the real migrations.
mod common;

use common::Repository;
use review_desk::snapshot;
use review_desk::store::{NewReview, SCHEMA_VERSION, Store};
use rusqlite::Connection;
use std::path::Path;

const ADD_SESSION: &str = "ALTER TABLE reviews ADD COLUMN session TEXT;";
const ADD_NOTES: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);";

fn version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn schema(path: &Path) -> Vec<(String, String, Option<String>)> {
    let conn = Connection::open(path).unwrap();
    let mut statement = conn
        .prepare("SELECT type, name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A version 1 database holding one review.
fn version_one(repo: &Repository, name: &str) -> std::path::PathBuf {
    repo.write("a.txt", "one\n");
    repo.commit();
    repo.write("a.txt", "two\n");
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let captured = snapshot::capture(&repo.0, &base).unwrap();
    let path = repo.0.join(".git").join(name);
    let mut store = Store::open_with(&path, &[]).unwrap();
    store
        .create_review(
            &NewReview {
                title: "Before the upgrade",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &captured,
        )
        .unwrap();
    path
}

#[test]
fn new_databases_start_at_the_current_version() {
    let repo = Repository::new();
    let path = repo.0.join(".git/new.db");
    Store::open(&path).unwrap();
    assert_eq!(version(&path), SCHEMA_VERSION);
}

#[test]
fn old_databases_are_backed_up_then_upgraded_in_place() {
    let repo = Repository::new();
    let path = version_one(&repo, "reviews.db");
    assert_eq!(version(&path), 1);

    let store = Store::open_with(&path, &[ADD_SESSION, ADD_NOTES]).unwrap();
    assert_eq!(version(&path), 3);
    assert_eq!(store.review(1).unwrap().title, "Before the upgrade");
    let conn = Connection::open(&path).unwrap();
    conn.execute("UPDATE reviews SET session = 'abc' WHERE id = 1", [])
        .unwrap();
    conn.execute("INSERT INTO notes (body) VALUES ('x')", [])
        .unwrap();

    // The copy taken before the upgrade is still version 1, with the data.
    let backup = repo.0.join(".git/reviews.db.v1.backup");
    assert_eq!(version(&backup), 1);
    assert_eq!(
        Store::open_with(&backup, &[])
            .unwrap()
            .review(1)
            .unwrap()
            .title,
        "Before the upgrade"
    );
}

#[test]
fn upgrades_run_only_the_migrations_a_database_is_missing() {
    let repo = Repository::new();
    let path = version_one(&repo, "reviews.db");
    Store::open_with(&path, &[ADD_SESSION]).unwrap();
    assert_eq!(version(&path), 2);
    // Running ADD_SESSION again would fail with a duplicate column.
    Store::open_with(&path, &[ADD_SESSION, ADD_NOTES]).unwrap();
    assert_eq!(version(&path), 3);
    assert!(repo.0.join(".git/reviews.db.v2.backup").exists());
    // Already current: nothing to do, no new backup.
    Store::open_with(&path, &[ADD_SESSION, ADD_NOTES]).unwrap();
    assert!(!repo.0.join(".git/reviews.db.v3.backup").exists());
}

#[test]
fn new_and_upgraded_databases_have_the_same_schema() {
    let repo = Repository::new();
    let upgraded = version_one(&repo, "old.db");
    Store::open_with(&upgraded, &[ADD_SESSION, ADD_NOTES]).unwrap();
    let fresh = repo.0.join(".git/fresh.db");
    Store::open_with(&fresh, &[ADD_SESSION, ADD_NOTES]).unwrap();
    assert_eq!(schema(&fresh), schema(&upgraded));
}

#[test]
fn a_failed_upgrade_leaves_the_database_untouched() {
    let repo = Repository::new();
    let path = version_one(&repo, "reviews.db");
    let error = Store::open_with(&path, &[ADD_SESSION, "CREATE TABLE reviews (id INTEGER);"])
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("to schema version 3 failed"), "{error}");
    assert_eq!(version(&path), 1);
    // The first migration was rolled back with the second.
    Store::open_with(&path, &[ADD_SESSION]).unwrap();
    assert_eq!(version(&path), 2);
}

#[test]
fn databases_from_a_newer_review_desk_are_refused() {
    let repo = Repository::new();
    let path = version_one(&repo, "reviews.db");
    Store::open_with(&path, &[ADD_SESSION]).unwrap();
    let error = Store::open_with(&path, &[]).err().unwrap().to_string();
    assert!(
        error.contains("written by a newer Review Desk (schema version 2; this one understands 1)"),
        "{error}"
    );
    assert_eq!(version(&path), 2);
}

#[test]
fn incomplete_backup_prevents_upgrade_instead_of_being_trusted() {
    let repo = Repository::new();
    let path = version_one(&repo, "reviews.db");
    // A failed/interrupted VACUUM INTO can leave its destination behind.
    std::fs::write(repo.0.join(".git/reviews.db.v1.backup"), []).unwrap();
    assert!(Store::open_with(&path, &[ADD_SESSION]).is_err());
    assert_eq!(version(&path), 1);
    assert_eq!(
        Store::open_with(&path, &[])
            .unwrap()
            .review(1)
            .unwrap()
            .title,
        "Before the upgrade"
    );
}
