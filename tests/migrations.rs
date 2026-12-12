//! Upgrading people's databases. The migration list is passed in, so these
//! tests exercise the upgrade machinery independently of the real migrations.
mod common;

use common::Repository;
use review_desk::snapshot;
use review_desk::store::{
    MIGRATIONS, NewComment, NewEvidence, NewReview, SCHEMA_VERSION, Side, Store,
};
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

#[test]
fn v1_and_v5_databases_upgrade_cleanly_to_v7_and_support_range_comments() {
    assert_eq!(SCHEMA_VERSION, 7);
    assert_eq!(MIGRATIONS.len(), 6);

    let repo = Repository::new();
    repo.write("a.txt", "old 1\nold 2\nold 3\nold 4\n");
    repo.commit();
    repo.write("a.txt", "new 1\nnew 2\nnew 3\nnew 4\nnew 5\n");
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let captured = snapshot::capture(&repo.0, &base).unwrap();

    // Seed a v1 database (no migrations) with one review and one single-line comment.
    let v1_path = repo.0.join(".git/from-v1.db");
    {
        let mut store = Store::open_with(&v1_path, &[]).unwrap();
        let id = store
            .create_review(
                &NewReview {
                    title: "From v1",
                    request: Some("Keep history"),
                    look_for: &[],
                    agent: Some("claude"),
                    summary: Some("Round 1"),
                    session: None,
                },
                &captured,
            )
            .unwrap();
        store
            .add_comment(
                id,
                1,
                &NewComment {
                    path: Some("a.txt"),
                    line: Some((1, Side::New)),
                    end_line: None,
                    body: "Existing v1 comment",
                },
            )
            .unwrap();
        // Range comments cannot be written to an unmigrated database.
        assert!(
            store
                .add_comment(
                    id,
                    1,
                    &NewComment {
                        path: Some("a.txt"),
                        line: Some((2, Side::New)),
                        end_line: Some(4),
                        body: "Too early",
                    },
                )
                .is_err()
        );
    }
    assert_eq!(version(&v1_path), 1);

    // Seed a v5 database (first 4 migrations) with review, comment, and evidence.
    let v5_path = repo.0.join(".git/from-v5.db");
    {
        let mut store = Store::open_with(&v5_path, &MIGRATIONS[..4]).unwrap();
        let id = store
            .create_review(
                &NewReview {
                    title: "From v5",
                    request: Some("Preserve v5 rows"),
                    look_for: &["Check range".to_owned()],
                    agent: Some("codex"),
                    summary: Some("Round 1"),
                    session: Some("sess-5"),
                },
                &captured,
            )
            .unwrap();
        store
            .add_comment(
                id,
                1,
                &NewComment {
                    path: Some("a.txt"),
                    line: Some((2, Side::New)),
                    end_line: None,
                    body: "Existing v5 comment",
                },
            )
            .unwrap();
        let digest = store
            .round(id, Some(1))
            .unwrap()
            .info
            .snapshot_digest
            .unwrap();
        store
            .add_agent_evidence(
                id,
                1,
                &NewEvidence {
                    digest: &digest,
                    provider: "cargo",
                    check_name: "test",
                    result: "pass",
                    started_at: 10,
                    finished_at: 20,
                    run_id: Some("run-5"),
                },
            )
            .unwrap();
    }
    assert_eq!(version(&v5_path), 5);

    // Upgrade both to v7 and compare against a fresh v7 database.
    let fresh_path = repo.0.join(".git/fresh-v7.db");
    Store::open(&fresh_path).unwrap();
    let mut from_v1 = Store::open(&v1_path).unwrap();
    let mut from_v5 = Store::open(&v5_path).unwrap();

    assert_eq!(version(&fresh_path), 7);
    assert_eq!(version(&v1_path), 7);
    assert_eq!(version(&v5_path), 7);
    assert_eq!(schema(&fresh_path), schema(&v1_path));
    assert_eq!(schema(&fresh_path), schema(&v5_path));

    // Backups exist at their original versions and remain readable.
    let v1_backup = repo.0.join(".git/from-v1.db.v1.backup");
    let v5_backup = repo.0.join(".git/from-v5.db.v5.backup");
    assert_eq!(version(&v1_backup), 1);
    assert_eq!(version(&v5_backup), 5);
    assert_eq!(
        Store::open_with(&v1_backup, &[])
            .unwrap()
            .round(1, Some(1))
            .unwrap()
            .comments[0]
            .end_line,
        None
    );
    assert_eq!(
        Store::open_with(&v5_backup, &MIGRATIONS[..4])
            .unwrap()
            .round(1, Some(1))
            .unwrap()
            .comments[0]
            .end_line,
        None
    );

    // Prior rows are preserved and new range comments work on both upgraded DBs.
    let r1 = from_v1.round(1, Some(1)).unwrap();
    assert_eq!(r1.comments.len(), 1);
    assert_eq!(r1.comments[0].body, "Existing v1 comment");
    assert_eq!(r1.comments[0].end_line, None);
    from_v1
        .add_comment(
            1,
            1,
            &NewComment {
                path: Some("a.txt"),
                line: Some((2, Side::New)),
                end_line: Some(4),
                body: "Range after v1->v7",
            },
        )
        .unwrap();
    let r1_after = from_v1.round(1, Some(1)).unwrap();
    assert_eq!(r1_after.comments.len(), 2);
    assert_eq!(r1_after.comments[1].line, Some(2));
    assert_eq!(r1_after.comments[1].end_line, Some(4));

    let r5 = from_v5.round(1, Some(1)).unwrap();
    assert_eq!(r5.comments.len(), 1);
    assert_eq!(r5.comments[0].body, "Existing v5 comment");
    assert_eq!(r5.comments[0].end_line, None);
    assert_eq!(r5.evidence.len(), 1);
    assert_eq!(r5.evidence[0].check_name, "test");
    from_v5
        .add_comment(
            1,
            1,
            &NewComment {
                path: Some("a.txt"),
                line: Some((1, Side::Old)),
                end_line: Some(3),
                body: "Base range after v5->v7",
            },
        )
        .unwrap();
    let r5_after = from_v5.round(1, Some(1)).unwrap();
    assert_eq!(r5_after.comments.len(), 2);
    assert_eq!(r5_after.comments[1].line, Some(1));
    assert_eq!(r5_after.comments[1].end_line, Some(3));
    assert_eq!(r5_after.comments[1].side, Some(Side::Old));
}
