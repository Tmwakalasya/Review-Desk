use review_desk::github_actions::parse_workflow_run;
use review_desk::snapshot::{Change, FileChange, Snapshot};
use review_desk::store::{EvidenceProvenance, NewReview, Store};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const HEAD_SHA: &str = "1111111111111111111111111111111111111111";
const OTHER_SHA: &str = "2222222222222222222222222222222222222222";

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "rd-gha-{label}-{}-{}",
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

fn sample_snapshot(head: Option<&str>, content: &str) -> Snapshot {
    Snapshot {
        root: "/nonexistent/repo".into(),
        branch: Some("feat/gha".into()),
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

fn run_json(id: u64, sha: &str, status: &str, conclusion: Option<&str>) -> String {
    let conclusion_json = match conclusion {
        Some(value) => format!("\"{value}\""),
        None => "null".into(),
    };
    format!(
        r#"{{
            "id": {id},
            "name": "CI",
            "head_sha": "{sha}",
            "status": "{status}",
            "conclusion": {conclusion_json},
            "run_started_at": "2026-12-21T20:00:00Z",
            "updated_at": "2026-12-21T20:03:00Z"
        }}"#
    )
}

#[test]
fn imports_matching_run_and_marks_stale_on_new_round() {
    let temp = TempDir::new("stale");
    let db = temp.0.join("reviews.db");
    let mut store = Store::open(&db).unwrap();
    let review_id = store
        .create_review(
            &NewReview {
                title: "Import GHA run",
                request: None,
                look_for: &[],
                agent: Some("codex"),
                summary: None,
                session: None,
            },
            &sample_snapshot(Some(HEAD_SHA), "v1"),
        )
        .unwrap();
    let round1 = store.round_stored(review_id, Some(1)).unwrap();
    let digest1 = round1.info.snapshot_digest.clone().unwrap();

    // Mismatched SHA must be rejected.
    let wrong_sha =
        parse_workflow_run(&run_json(10, OTHER_SHA, "completed", Some("success"))).unwrap();
    assert!(
        store
            .add_github_actions_evidence(review_id, 1, &digest1, &wrong_sha)
            .is_err()
    );

    // Mismatched digest must be rejected.
    let ok_run = parse_workflow_run(&run_json(11, HEAD_SHA, "completed", Some("success"))).unwrap();
    assert!(
        store
            .add_github_actions_evidence(review_id, 1, "deadbeef", &ok_run)
            .is_err()
    );

    // Exact match is stored unverified and non-stale on round 1.
    store
        .add_github_actions_evidence(review_id, 1, &digest1, &ok_run)
        .unwrap();
    let after_import = store.round_stored(review_id, Some(1)).unwrap();
    assert_eq!(after_import.evidence.len(), 1);
    assert_eq!(
        after_import.evidence[0].provenance,
        EvidenceProvenance::GithubActions
    );
    assert!(!after_import.evidence[0].verified);
    assert!(!after_import.evidence[0].stale);
    assert_eq!(after_import.evidence[0].result, "success");

    // Failed run is kept as failure and raises a high-level attention signal.
    let failed = parse_workflow_run(&run_json(12, HEAD_SHA, "completed", Some("failure"))).unwrap();
    store
        .add_github_actions_evidence(review_id, 1, &digest1, &failed)
        .unwrap();
    let with_failure = store.round_stored(review_id, Some(1)).unwrap();
    assert!(
        with_failure
            .attention
            .iter()
            .any(|signal| signal.code == "reported_check_failure")
    );

    // Submitting round 2 marks round 1's evidence stale.
    store
        .add_round(
            review_id,
            Some("round 2"),
            None,
            &sample_snapshot(Some(OTHER_SHA), "v2"),
        )
        .unwrap();
    let old_round = store.round_stored(review_id, Some(1)).unwrap();
    assert!(old_round.evidence.iter().all(|item| item.stale));
}

#[test]
fn cli_imports_github_actions_json_file() {
    let temp = TempDir::new("cli");
    let db = temp.0.join("reviews.db");
    let mut store = Store::open(&db).unwrap();
    let review_id = store
        .create_review(
            &NewReview {
                title: "CLI import",
                request: None,
                look_for: &[],
                agent: Some("codex"),
                summary: None,
                session: None,
            },
            &sample_snapshot(Some(HEAD_SHA), "v1"),
        )
        .unwrap();
    let digest = store
        .round_stored(review_id, Some(1))
        .unwrap()
        .info
        .snapshot_digest
        .unwrap();
    let payload_path = temp.0.join("run.json");
    fs::write(
        &payload_path,
        run_json(42, HEAD_SHA, "completed", Some("cancelled")),
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .env("REVIEW_DESK_DB", &db)
        .args([
            "evidence",
            "import-github",
            &review_id.to_string(),
            "--digest",
            &digest,
            "--input",
            payload_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stored = store.round_stored(review_id, Some(1)).unwrap();
    assert_eq!(stored.evidence.len(), 1);
    assert_eq!(stored.evidence[0].result, "cancelled");
    assert_eq!(stored.evidence[0].run_id.as_deref(), Some("42"));
}
