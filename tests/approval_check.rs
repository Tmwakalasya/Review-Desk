use review_desk::approval_check::{CheckOptions, CheckStatus, verify};
use review_desk::github_actions::parse_workflow_run;
use review_desk::snapshot::{Change, FileChange, Snapshot};
use review_desk::store::{NewReview, Store, Verdict};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "rd-check-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snap(head: Option<&str>, content: &str) -> Snapshot {
    Snapshot {
        root: "/nonexistent/repo".into(),
        branch: Some("feat/gate".into()),
        head: head.map(str::to_owned),
        base: "0000000000000000000000000000000000000000".into(),
        files: vec![FileChange {
            path: "src/lib.rs".into(),
            previous_path: None,
            change: Change::Modified,
            patch: Some(format!("@@ -1 +1 @@\n-old\n+{content}\n")),
            notice: None,
            before: Some("old\n".into()),
            after: Some(format!("{content}\n")),
        }],
    }
}

fn new_review(store: &mut Store, head: Option<&str>, content: &str) -> i64 {
    store
        .create_review(
            &NewReview {
                title: "Exact SHA gate test",
                request: None,
                look_for: &[],
                agent: Some("codex"),
                summary: None,
                session: None,
            },
            &snap(head, content),
        )
        .unwrap()
}

#[test]
fn enforces_exact_sha_round_freshness_and_verdict() {
    let temp = TempDir::new("exact");
    let db = temp.0.join("reviews.db");
    let mut store = Store::open(&db).unwrap();
    let id = new_review(&mut store, Some(SHA_A), "v1");

    // Unapproved fails with exit code 3.
    let pending = verify(
        &store,
        &CheckOptions {
            review_id: id,
            expected_sha: SHA_A,
            round: None,
            repo: None,
            require_green_ci: false,
        },
    )
    .unwrap();
    assert_eq!(pending.status, CheckStatus::NotApproved);
    assert_eq!(pending.status.exit_code(), 3);

    // Approve round 1 on SHA_A.
    store.set_verdict(id, 1, Verdict::Approved, None).unwrap();

    // Exact match passes (case-insensitive normalization).
    let upper = SHA_A.to_ascii_uppercase();
    let ok = verify(
        &store,
        &CheckOptions {
            review_id: id,
            expected_sha: &upper,
            round: Some(1),
            repo: None,
            require_green_ci: false,
        },
    )
    .unwrap();
    assert!(ok.passed);
    assert_eq!(ok.status.exit_code(), 0);

    // Different SHA fails closed with exit code 2.
    let mismatch = verify(
        &store,
        &CheckOptions {
            review_id: id,
            expected_sha: SHA_B,
            round: None,
            repo: None,
            require_green_ci: false,
        },
    )
    .unwrap();
    assert_eq!(mismatch.status, CheckStatus::ShaMismatch);
    assert_eq!(mismatch.status.exit_code(), 2);

    // Short SHA is rejected outright.
    assert!(
        verify(
            &store,
            &CheckOptions {
                review_id: id,
                expected_sha: "aaaaaaaa",
                round: None,
                repo: None,
                require_green_ci: false,
            },
        )
        .is_err()
    );

    // A closed review fails closed even when its round was approved earlier.
    let closed_id = new_review(&mut store, Some(SHA_A), "v1");
    store
        .set_verdict(closed_id, 1, Verdict::Approved, None)
        .unwrap();
    store.close(closed_id).unwrap();
    let closed = verify(
        &store,
        &CheckOptions {
            review_id: closed_id,
            expected_sha: SHA_A,
            round: None,
            repo: None,
            require_green_ci: false,
        },
    )
    .unwrap();
    assert_eq!(closed.status, CheckStatus::Closed);
    assert_eq!(closed.status.exit_code(), 3);

    // Checking a superseded round on a multi-round review fails closed as stale.
    let multi_id = new_review(&mut store, Some(SHA_A), "v1");
    store
        .add_round(multi_id, Some("round 2"), None, &snap(Some(SHA_B), "v2"))
        .unwrap();
    store
        .set_verdict(multi_id, 2, Verdict::Approved, None)
        .unwrap();
    let stale = verify(
        &store,
        &CheckOptions {
            review_id: multi_id,
            expected_sha: SHA_A,
            round: Some(1),
            repo: None,
            require_green_ci: false,
        },
    )
    .unwrap();
    assert_eq!(stale.status, CheckStatus::StaleRound);
    assert_eq!(stale.status.exit_code(), 2);
}

#[test]
fn enforces_optional_green_github_actions_ci_and_cli_exit_code() {
    let temp = TempDir::new("ci");
    let db = temp.0.join("reviews.db");
    let mut store = Store::open(&db).unwrap();
    let id = new_review(&mut store, Some(SHA_A), "v1");
    store.set_verdict(id, 1, Verdict::Approved, None).unwrap();
    let digest = store
        .round_stored(id, Some(1))
        .unwrap()
        .info
        .snapshot_digest
        .unwrap();

    // Without CI evidence, --require-green-ci fails.
    let missing_ci = verify(
        &store,
        &CheckOptions {
            review_id: id,
            expected_sha: SHA_A,
            round: None,
            repo: None,
            require_green_ci: true,
        },
    )
    .unwrap();
    assert_eq!(missing_ci.status, CheckStatus::CiNotGreen);

    // Passing GHA evidence satisfies --require-green-ci.
    let passing = parse_workflow_run(&format!(
        r#"{{"id": 1, "name": "CI", "head_sha": "{SHA_A}", "status": "completed", "conclusion": "success", "run_started_at": "2026-12-21T20:00:00Z", "updated_at": "2026-12-21T20:01:00Z"}}"#
    ))
    .unwrap();
    store
        .add_github_actions_evidence(id, 1, &digest, &passing)
        .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .env("REVIEW_DESK_DB", &db)
        .args([
            "check-approval",
            &id.to_string(),
            "--sha",
            SHA_A,
            "--require-green-ci",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["passed"], true);

    // Adding a failing run blocks the gate.
    let failing = parse_workflow_run(&format!(
        r#"{{"id": 2, "name": "Lint", "head_sha": "{SHA_A}", "status": "completed", "conclusion": "failure", "run_started_at": "2026-12-21T20:02:00Z", "updated_at": "2026-12-21T20:03:00Z"}}"#
    ))
    .unwrap();
    store
        .add_github_actions_evidence(id, 1, &digest, &failing)
        .unwrap();
    let blocked = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .env("REVIEW_DESK_DB", &db)
        .args([
            "check-approval",
            &id.to_string(),
            "--sha",
            SHA_A,
            "--require-green-ci",
        ])
        .output()
        .unwrap();
    assert_eq!(blocked.status.code(), Some(2));
}
