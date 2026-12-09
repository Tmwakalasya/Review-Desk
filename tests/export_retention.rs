mod common;

use common::Repository;
use review_desk::snapshot;
use review_desk::store::{NewComment, NewEvidence, NewReview, Side, Store};
use std::fs;
use std::process::Command;

fn database(repo: &Repository) -> std::path::PathBuf {
    repo.write("draft.txt", "before\n");
    repo.commit();
    repo.write("draft.txt", "after\n");
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let captured = snapshot::capture(&repo.0, &base).unwrap();
    let path = repo.0.join(".git/reviews.db");
    let mut store = Store::open(&path).unwrap();
    let id = store
        .create_review(
            &NewReview {
                title: "Export me",
                request: Some("Keep the draft"),
                look_for: &[],
                agent: Some("test-agent"),
                summary: Some("Captured"),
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
                path: Some("draft.txt"),
                line: Some((1, Side::New)),
                body: "Check the new text",
            },
        )
        .unwrap();
    store
        .add_agent_evidence(
            id,
            1,
            &NewEvidence {
                digest: "digest",
                provider: "test",
                check_name: "tests",
                result: "pass",
                started_at: 1,
                finished_at: 2,
                run_id: Some("run-1"),
            },
        )
        .unwrap();
    path
}

#[test]
fn export_is_complete_json_and_does_not_overwrite() {
    let repo = Repository::new();
    let db = database(&repo);
    let output = repo.0.join("review.json");
    let command = env!("CARGO_BIN_EXE_review-desk");
    let run = |args: &[&str]| {
        Command::new(command)
            .args(args)
            .env("REVIEW_DESK_DB", &db)
            .output()
            .unwrap()
    };
    let first = run(&["export", "1", "--output", output.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(json["format"], "review-desk.review-export");
    assert_eq!(json["version"], 1);
    assert_eq!(json["review"]["title"], "Export me");
    assert_eq!(json["rounds"][0]["files"][0]["after"], "after\n");
    assert_eq!(
        json["rounds"][0]["comments"][0]["body"],
        "Check the new text"
    );
    assert_eq!(json["rounds"][0]["evidence"][0]["verified"], false);

    let second = run(&["export", "1", "--output", output.to_str().unwrap()]);
    assert!(!second.status.success());
    assert!(!String::from_utf8_lossy(&second.stderr).is_empty());
}

#[test]
fn delete_requires_scope_and_confirmation_and_verifies_cascade() {
    let repo = Repository::new();
    let db = database(&repo);
    let command = env!("CARGO_BIN_EXE_review-desk");
    let run = |args: &[&str]| {
        Command::new(command)
            .args(args)
            .env("REVIEW_DESK_DB", &db)
            .output()
            .unwrap()
    };
    let missing = run(&["delete", "1"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--confirm"));

    let deleted = run(&["delete", "1", "--confirm"]);
    assert!(
        deleted.status.success(),
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );
    assert!(String::from_utf8_lossy(&deleted.stdout).contains("Post-delete verification"));
    let store = Store::open(&db).unwrap();
    assert!(store.list(true).unwrap().is_empty());
    assert!(store.review(1).is_err());
}
