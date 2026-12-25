mod common;

use common::{Repository, configure_unsafe_helpers};
use review_desk::snapshot::{self, Change};
use review_desk::store::{NewComment, NewEvidence, NewReview, Side, Status, Store, Verdict};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Runs the real binary against a database kept inside the test repository's
/// `.git` folder, so it never shows up as a change and is removed with it.
struct Desk {
    db: PathBuf,
    cwd: PathBuf,
}

impl Desk {
    fn new(repo: &Repository) -> Self {
        Self {
            db: repo.0.join(".git/review-desk-test.db"),
            cwd: repo.0.clone(),
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(args)
            .current_dir(&self.cwd)
            .env("REVIEW_DESK_DB", &self.db)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "review-desk {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(!output.status.success(), "review-desk {args:?} succeeded");
        String::from_utf8(output.stderr).unwrap()
    }

    /// `feedback` reports its outcome in the exit status.
    fn feedback(&self, args: &[&str]) -> (i32, String) {
        let mut all = vec!["feedback"];
        all.extend_from_slice(args);
        let output = self.run(&all);
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
        )
    }
}

#[test]
fn agent_and_reviewer_complete_a_review_loop() {
    let repo = Repository::new();
    repo.write("drafts.txt", "line one\nline two\nline three\n");
    repo.commit();
    repo.write("drafts.txt", "line one\nline 2\nline three\n");
    repo.write("notes.md", "# Notes\n");
    let status_before = repo.git(&["status", "--porcelain=v1", "-z"]).stdout;
    let index_before = fs::read(repo.0.join(".git/index")).unwrap();
    let desk = Desk::new(&repo);

    let submitted = desk.ok(&[
        "submit",
        "--title",
        "Keep drafts",
        "--request",
        "Don't lose my draft when I switch rooms",
        "--look-for",
        "The draft comes back",
        "--summary",
        "First pass",
        "--agent",
        "test-agent",
    ]);
    assert!(
        submitted.contains("review #1 · round 1 · 2 files"),
        "{submitted}"
    );
    assert!(submitted.contains("--wait 90"), "{submitted}");
    assert_eq!(fs::read(repo.0.join(".git/index")).unwrap(), index_before);
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-z"]).stdout,
        status_before
    );
    let (code, waiting) = desk.feedback(&["1"]);
    assert_eq!(code, 4);
    assert!(waiting.contains("waiting for review"), "{waiting}");
    assert!(desk.ok(&["list"]).contains("needs review"));

    desk.ok(&[
        "comment",
        "1",
        "--file",
        "drafts.txt",
        "--line",
        "2",
        "Spell",
        "it",
        "out",
    ]);
    // Comments stay private until the reviewer decides.
    assert!(!desk.feedback(&["1"]).1.contains("Spell it out"));
    desk.ok(&["request-changes", "1", "Also keep the tone"]);
    let (code, feedback) = desk.feedback(&["1"]);
    assert_eq!(code, 3);
    for expected in [
        "changes requested on round 1",
        "Original request: Don't lose my draft when I switch rooms",
        "## 1. General",
        "Also keep the tone",
        "## 2. drafts.txt:2",
        "> 2 | line 2",
        "Spell it out",
        "review-desk submit --review 1",
    ] {
        assert!(
            feedback.contains(expected),
            "missing {expected:?} in:\n{feedback}"
        );
    }

    // The agent responds: fixes the line and drops the scratch file.
    repo.write("drafts.txt", "line one\nline two (kept)\nline three\n");
    fs::remove_file(repo.0.join("notes.md")).unwrap();
    assert!(
        desk.ok(&["submit", "--review", "1", "--summary", "Spelled out"])
            .contains("round 2")
    );
    let (code, waiting) = desk.feedback(&["1"]);
    assert_eq!(code, 4);
    assert!(waiting.contains("waiting for review (round 2)"));

    let interdiff = desk.ok(&["interdiff", "1"]);
    assert!(
        interdiff.contains("2 files changed between round 1 and round 2"),
        "{interdiff}"
    );
    assert!(
        interdiff.contains("-line 2\n+line two (kept)"),
        "{interdiff}"
    );
    assert!(interdiff.contains("notes.md · removed"), "{interdiff}");

    let stored = Store::open(&desk.db).unwrap().review(1).unwrap();
    let first_digest = stored.rounds[0].snapshot_digest.as_deref();
    let second_digest = stored.rounds[1].snapshot_digest.as_deref();
    assert!(first_digest.is_some() && second_digest.is_some());
    assert_ne!(first_digest, second_digest);

    // With two rounds, the reviewer must say which one they read.
    assert!(desk.fails(&["approve", "1"]).contains("--round 2"));
    desk.ok(&["approve", "1", "--round", "2", "Nice"]);
    let (code, approved) = desk.feedback(&["1"]);
    assert_eq!(code, 0);
    assert!(
        approved.contains("approved (round 2)") && approved.contains("Nice"),
        "{approved}"
    );
    assert!(
        desk.fails(&["submit", "--review", "1"])
            .contains("already approved")
    );
    assert!(desk.ok(&["list"]).contains("No open reviews"));
    assert!(desk.ok(&["list", "--all"]).contains("Keep drafts · "));
    let shown = desk.ok(&["show", "1", "--round", "1", "--diff"]);
    assert!(
        shown.contains("M  drafts.txt") && shown.contains("+line 2"),
        "{shown}"
    );
}

#[test]
fn reviewer_writes_never_land_on_an_unread_round() {
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.commit();
    repo.write("a.txt", "one\n2\nthree\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Edit"]);

    // The reviewer is reading round 1 when the agent submits round 2.
    repo.write("a.txt", "one\n2\n3\n");
    desk.ok(&["submit", "--review", "1", "--summary", "More"]);
    let stale = desk.fails(&["approve", "1", "--round", "1"]);
    assert!(
        stale.contains("Round 2 of review #1 arrived while you were on round 1"),
        "{stale}"
    );
    assert!(
        desk.fails(&[
            "comment", "1", "--round", "1", "--file", "a.txt", "--line", "2", "x"
        ])
        .contains("arrived while you were on round 1")
    );
    assert!(
        desk.fails(&["comment", "1", "x"])
            .contains("Say which one you read")
    );
    assert!(
        desk.fails(&["approve", "1", "--round", "3"])
            .contains("has no round 3")
    );
    assert_eq!(desk.feedback(&["1"]).0, 4);
}

#[test]
fn decisions_are_final() {
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\n");
    repo.commit();
    repo.write("a.txt", "one\n2\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Edit"]);
    let comment = desk.ok(&["comment", "1", "--file", "a.txt", "--line", "2", "Why?"]);
    assert!(comment.contains("round 1"), "{comment}");
    desk.ok(&["request-changes", "1"]);

    // The agent already has the decision, so nothing about round 1 may change.
    assert!(
        desk.fails(&["approve", "1"])
            .contains("already sent back to the agent")
    );
    assert!(
        desk.fails(&["comment", "1", "Late thought"])
            .contains("can't change now")
    );
    let (code, feedback) = desk.feedback(&["1"]);
    assert_eq!(code, 3);
    assert!(!feedback.contains("Late thought"));
}

#[test]
fn feedback_reports_outcomes_as_exit_codes_and_json() {
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\n");
    repo.commit();
    repo.write("a.txt", "one\n2\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Edit", "--request", "Change two"]);

    let (code, waiting) = desk.feedback(&["1", "--json"]);
    assert_eq!(code, 4);
    let waiting: serde_json::Value = serde_json::from_str(&waiting).unwrap();
    assert_eq!(waiting["status"], "needs_review");
    assert_eq!(waiting["next"], "review-desk feedback 1 --wait 90");

    desk.ok(&[
        "comment",
        "1",
        "--file",
        "a.txt",
        "--line",
        "2",
        "Use a word",
    ]);
    desk.ok(&["request-changes", "1"]);
    let (code, sent_back) = desk.feedback(&["1", "--json"]);
    assert_eq!(code, 3);
    let sent_back: serde_json::Value = serde_json::from_str(&sent_back).unwrap();
    assert_eq!(sent_back["status"], "changes_requested");
    assert_eq!(sent_back["request"], "Change two");
    let comment = &sent_back["comments"][0];
    assert_eq!(comment["path"], "a.txt");
    assert_eq!(comment["line"], 2);
    assert_eq!(comment["body"], "Use a word");
    assert_eq!(comment["context"][1]["text"], "2");

    desk.ok(&["close", "1"]);
    let (code, closed) = desk.feedback(&["1"]);
    assert_eq!(code, 5);
    assert!(closed.contains("Status: closed"));
}

#[test]
fn rejects_reviews_and_comments_that_cannot_be_acted_on() {
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\n");
    repo.commit();
    let desk = Desk::new(&repo);
    assert!(
        desk.fails(&["submit", "--title", "Nothing"])
            .contains("Nothing to review")
    );
    assert!(desk.fails(&["submit"]).contains("needs --title"));

    repo.write("a.txt", "one\n2\n");
    desk.ok(&["submit", "--title", "Edit"]);
    assert!(
        desk.fails(&["comment", "1", "--file", "b.txt", "x"])
            .contains("not part of round 1")
    );
    assert!(
        desk.fails(&["comment", "1", "--file", "a.txt", "--line", "3", "x"])
            .contains("has 2 lines")
    );
    assert!(
        desk.fails(&["comment", "1", "--line", "1", "x"])
            .contains("needs a file")
    );
    assert!(desk.fails(&["comment", "1"]).contains("needs some text"));
    assert!(
        desk.fails(&["request-changes", "1"])
            .contains("Say what should change")
    );
    assert!(
        desk.fails(&["feedback", "9"])
            .contains("Review #9 does not exist")
    );
    assert!(
        desk.fails(&["show", "x"])
            .contains("Expected a review number")
    );
    assert!(
        desk.fails(&["submit", "--review", "1", "--title", "x"])
            .contains("only to a new review")
    );
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "a.txt",
        "--old-line",
        "2",
        "Why",
        "remove",
        "two?",
    ]);
    desk.ok(&["close", "1"]);
    assert!(desk.fails(&["comment", "1", "late"]).contains("closed"));
}

#[test]
fn committed_work_is_reviewed_against_an_explicit_base() {
    let repo = Repository::new();
    repo.write("a.txt", "base\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "-b", "agent"]);
    repo.write("a.txt", "agent work\n");
    repo.commit();
    let desk = Desk::new(&repo);
    assert!(
        desk.fails(&["submit", "--title", "Work"])
            .contains("--base")
    );
    desk.ok(&["submit", "--title", "Work", "--base", "main"]);
    assert!(desk.ok(&["show", "1", "--diff"]).contains("+agent work"));

    // A later round keeps the first base even after another commit.
    repo.write("a.txt", "agent work, revised\n");
    repo.commit();
    desk.ok(&["comment", "1", "Revise"]);
    desk.ok(&["request-changes", "1"]);
    desk.ok(&["submit", "--review", "1"]);
    let interdiff = desk.ok(&["interdiff", "1"]);
    assert!(
        interdiff.contains("-agent work\n+agent work, revised"),
        "{interdiff}"
    );
    assert!(
        desk.fails(&["submit", "--title", "x", "--base", "nope"])
            .contains("not found")
    );
}

fn capture(repo: &Repository) -> snapshot::Snapshot {
    let root = snapshot::repository_root(&repo.0).unwrap();
    let base = snapshot::resolve_base(&root, None).unwrap();
    snapshot::capture(&root, &base).unwrap()
}

#[test]
fn snapshot_records_renames_deletions_binaries_and_new_files() {
    let repo = Repository::new();
    repo.write("old.txt", "same content\nmore\n");
    repo.write("gone.txt", "bye\n");
    repo.write("edited.txt", "first\nsecond\n");
    repo.write("bin", [0, 1, 2]);
    repo.write("big.txt", vec![b'a'; 600 * 1024]);
    repo.commit();
    repo.git(&["mv", "old.txt", "new.txt"]);
    fs::remove_file(repo.0.join("gone.txt")).unwrap();
    repo.write("edited.txt", "first\nchanged\n");
    repo.write("bin", [0, 1, 3]);
    repo.write("big.txt", vec![b'b'; 600 * 1024]);
    repo.write("fresh.txt", "hi\n");
    repo.write("empty.txt", "");
    let snap = capture(&repo);
    let file = |path: &str| snap.files.iter().find(|f| f.path == path).unwrap();

    let renamed = file("new.txt");
    assert_eq!(renamed.change, Change::Renamed);
    assert_eq!(renamed.previous_path.as_deref(), Some("old.txt"));
    assert_eq!(renamed.before.as_deref(), Some("same content\nmore\n"));
    assert_eq!(renamed.after, renamed.before);
    assert_eq!(
        renamed.notice.as_deref(),
        Some("Renamed with no content changes.")
    );

    let gone = file("gone.txt");
    assert_eq!(
        (gone.change, gone.before.as_deref(), gone.after.as_deref()),
        (Change::Deleted, Some("bye\n"), None)
    );
    assert!(gone.patch.as_deref().unwrap().contains("-bye"));

    // The patch is built from the stored texts, so they always agree.
    let edited = file("edited.txt");
    let patch = edited.patch.as_deref().unwrap();
    assert!(patch.contains("-second\n+changed"), "{patch}");
    assert_eq!(edited.after.as_deref(), Some("first\nchanged\n"));
    assert_eq!(edited.line_stats(), (1, 1));

    assert!(file("bin").notice.as_deref().unwrap().contains("binary"));
    assert!(file("bin").patch.is_none());
    assert!(
        file("big.txt")
            .notice
            .as_deref()
            .unwrap()
            .contains("over the 512 KiB limit")
    );
    let fresh = file("fresh.txt");
    assert_eq!(fresh.change, Change::Added);
    assert!(fresh.patch.as_deref().unwrap().contains("+hi"));
    assert_eq!(fresh.line_stats(), (1, 0));
    assert_eq!(file("empty.txt").notice.as_deref(), Some("Empty file."));
    assert!(!snap.files.iter().any(|f| f.path == "old.txt"));
}

#[test]
fn snapshot_reads_many_files_in_one_batch() {
    let repo = Repository::new();
    for i in 0..120 {
        repo.write(&format!("file{i}.txt"), format!("version one of {i}\n"));
    }
    repo.commit();
    for i in 0..120 {
        repo.write(&format!("file{i}.txt"), format!("version two of {i}\n"));
    }
    let snap = capture(&repo);
    assert_eq!(snap.files.len(), 120);
    let file = snap.files.iter().find(|f| f.path == "file77.txt").unwrap();
    assert_eq!(file.before.as_deref(), Some("version one of 77\n"));
    assert_eq!(file.after.as_deref(), Some("version two of 77\n"));
}

#[test]
fn snapshot_never_runs_repository_helpers() {
    let repo = Repository::new();
    repo.write("document.txt", "before\n");
    repo.write(".gitattributes", "*.txt diff=unsafe\n");
    repo.commit();
    repo.write("document.txt", "after\n");
    configure_unsafe_helpers(&repo);
    let snap = capture(&repo);
    assert!(snap.files[0].patch.as_deref().unwrap().contains("+after"));
    assert!(!repo.helper_marker().exists());
}

#[test]
fn snapshot_flags_unresolved_conflicts() {
    let repo = Repository::new();
    repo.write("file.txt", "base\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "-b", "other"]);
    repo.write("file.txt", "other\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("file.txt", "main\n");
    repo.commit();
    let merge = repo.command().args(["merge", "other"]).output().unwrap();
    assert!(!merge.status.success());
    let snap = capture(&repo);
    assert!(
        snap.files[0]
            .notice
            .as_deref()
            .unwrap()
            .contains("Unresolved merge conflict")
    );
    assert!(snap.files[0].after.as_deref().unwrap().contains("<<<<<<<"));
}

#[test]
fn snapshot_skips_finder_metadata() {
    let repo = Repository::new();
    repo.write("a.txt", "one\n");
    repo.commit();
    repo.write("a.txt", "two\n");
    repo.write(".DS_Store", [0, 0, 0, 1]);
    fs::create_dir(repo.0.join("nested")).unwrap();
    repo.write("nested/.DS_Store", [0, 0, 0, 1]);
    let paths: Vec<String> = capture(&repo).files.into_iter().map(|f| f.path).collect();
    assert_eq!(paths, ["a.txt"]);
}

#[test]
fn snapshot_works_before_the_first_commit() {
    let repo = Repository::new();
    repo.write("first.txt", "hello\n");
    repo.git(&["add", "first.txt"]);
    let root = snapshot::repository_root(&repo.0).unwrap();
    assert_eq!(
        snapshot::resolve_base(&root, None).unwrap(),
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    );
    let snap = capture(&repo);
    assert_eq!(snap.head, None);
    assert_eq!(snap.files[0].change, Change::Added);
    assert!(snap.files[0].patch.as_deref().unwrap().contains("+hello"));
}

#[test]
fn snapshot_preserves_crlf_working_content_and_line_coordinates() {
    let repo = Repository::new();
    repo.write("lines.txt", "one\ntwo\n");
    repo.commit();
    repo.write("lines.txt", "one\r\ntwo changed\r\n");
    let snap = capture(&repo);
    let file = &snap.files[0];
    assert_eq!(file.after.as_deref(), Some("one\r\ntwo changed\r\n"));
    assert!(file.patch.as_deref().unwrap().contains("+two changed"));

    let db = repo.0.join(".git/crlf-test.db");
    let id = Store::open(&db)
        .unwrap()
        .create_review(
            &NewReview {
                title: "CRLF",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &snap,
        )
        .unwrap();
    Store::open(&db).unwrap().round(id, None).unwrap();
    let mut store = Store::open(&db).unwrap();
    store
        .add_comment(
            id,
            1,
            &NewComment {
                path: Some("lines.txt"),
                line: Some((2, Side::New)),
                end_line: None,
                body: "Check the changed line",
            },
        )
        .unwrap();
}

#[test]
fn store_persists_state_and_tracks_viewed_files() {
    let repo = Repository::new();
    repo.write("a.txt", "one\n");
    repo.commit();
    repo.write("a.txt", "two\n");
    let snap = capture(&repo);
    let db = repo.0.join(".git/store-test.db");
    let id = Store::open(&db)
        .unwrap()
        .create_review(
            &NewReview {
                title: "Viewed",
                request: None,
                look_for: &["It works".to_owned()],
                agent: None,
                summary: Some("  "),
                session: None,
            },
            &snap,
        )
        .unwrap();
    let mut store = Store::open(&db).unwrap();
    store.set_viewed(id, 1, "a.txt", true).unwrap();
    assert!(store.set_viewed(id, 1, "missing.txt", true).is_err());
    store
        .add_comment(
            id,
            1,
            &NewComment {
                path: Some("a.txt"),
                line: Some((1, Side::Old)),
                end_line: None,
                body: "was one",
            },
        )
        .unwrap();
    store
        .set_verdict(id, 1, Verdict::ChangesRequested, None)
        .unwrap();
    assert!(store.set_verdict(id, 1, Verdict::Approved, None).is_err());

    let reopened = Store::open(&db).unwrap();
    let review = reopened.review(id).unwrap();
    assert_eq!(review.status, Status::ChangesRequested);
    assert_eq!(review.look_for, ["It works"]);
    let round = reopened.round(id, None).unwrap();
    assert_eq!(round.info.summary, None);
    assert!(round.files[0].viewed);
    assert_eq!(round.comments[0].side, Some(Side::Old));
}

#[test]
fn attention_map_is_advisory_and_tracks_review_state() {
    let repo = Repository::new();
    repo.write("a.txt", "one\n");
    repo.commit();
    repo.write("a.txt", "two\n");
    let db = repo.0.join(".git/attention.db");
    let captured = capture(&repo);
    let mut store = Store::open(&db).unwrap();
    let id = store
        .create_review(
            &NewReview {
                title: "Attention",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &captured,
        )
        .unwrap();

    let initial = store.round(id, None).unwrap();
    assert!(initial.attention.iter().any(|s| s.code == "unviewed_files"));
    assert!(initial.attention.iter().any(|s| s.code == "no_evidence"));
    assert!(initial.attention.iter().all(|s| s.advisory));

    let digest = initial.info.snapshot_digest.clone().unwrap();
    store
        .add_agent_evidence(
            id,
            1,
            &NewEvidence {
                digest: &digest,
                provider: "test",
                check_name: "unit",
                result: "failed",
                started_at: 1,
                finished_at: 2,
                run_id: None,
            },
        )
        .unwrap();
    let with_evidence = store.round(id, None).unwrap();
    assert!(
        with_evidence
            .attention
            .iter()
            .any(|s| s.code == "unverified_evidence")
    );
    assert!(
        with_evidence
            .attention
            .iter()
            .any(|s| s.code == "reported_check_failure")
    );

    repo.write("a.txt", "three\n");
    let changed = store.round(id, None).unwrap();
    assert!(
        changed
            .attention
            .iter()
            .any(|s| s.code == "snapshot_changed")
    );

    let next = capture(&repo);
    store.add_round(id, None, None, &next).unwrap();
    let old = store.round(id, Some(1)).unwrap();
    assert!(old.attention.iter().any(|s| s.code == "stale_evidence"));
    assert_eq!(old.current_snapshot_digest, None);
    assert!(
        !old.attention
            .iter()
            .any(|s| s.code == "snapshot_changed" || s.code == "snapshot_unavailable")
    );

    store.set_verdict(id, 2, Verdict::Approved, None).unwrap();
    repo.write("a.txt", "four\n");
    let approved_round = store.round(id, Some(2)).unwrap();
    assert_eq!(approved_round.current_snapshot_digest, None);
    assert!(
        !approved_round
            .attention
            .iter()
            .any(|s| s.code == "snapshot_changed" || s.code == "snapshot_unavailable")
    );
}

#[test]
fn bridge_answers_the_app_in_json() {
    use review_desk::bridge::handle;
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\n");
    repo.commit();
    repo.write("a.txt", "one\n2\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Bridge"]);
    let call = |request: &str| -> serde_json::Value {
        serde_json::from_str(&handle(&desk.db, request)).unwrap()
    };
    let list = call(r#"{"op":"list","all":true}"#);
    assert_eq!(list["ok"][0]["status"], "needs_review");
    let round = call(r#"{"op":"round","id":1}"#);
    assert_eq!(round["ok"]["files"][0]["path"], "a.txt");
    assert_eq!(round["ok"]["files"][0]["after"], "one\n2\n");
    // Writes must say which round they are about.
    assert!(
        call(r#"{"op":"comment","id":1,"body":"no round"}"#)["error"]
            .as_str()
            .unwrap()
            .contains("round")
    );
    let added = call(
        r#"{"op":"comment","id":1,"round":1,"path":"a.txt","line":2,"side":"new","body":"why?"}"#,
    );
    let comment = added["ok"]["id"].as_i64().unwrap();
    assert_eq!(
        call(r#"{"op":"viewed","id":1,"round":1,"path":"a.txt","viewed":true}"#)["ok"],
        serde_json::json!({})
    );
    assert!(
        call(&format!(
            r#"{{"op":"delete_comment","id":1,"round":1,"comment":{comment}}}"#
        ))["ok"]
            .is_object()
    );
    let refused = call(r#"{"op":"verdict","id":1,"round":1,"verdict":"changes_requested"}"#);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("Say what should change")
    );
    assert_eq!(
        call(r#"{"op":"verdict","id":1,"round":1,"verdict":"approved","note":"ok"}"#)["ok"]["round"],
        1
    );
    assert!(
        call(r#"{"op":"guide"}"#)["ok"]
            .as_str()
            .unwrap()
            .contains("exit status")
    );
    assert!(call(r#"{"op":"nope"}"#)["error"].is_string());
    assert!(call(r#"{"op":"interdiff","id":1,"number":1}"#)["error"].is_string());
}

#[test]
fn bridge_revision_tracks_mutations_and_interdiff_uses_stored_rounds() {
    use review_desk::bridge::handle;
    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\n");
    repo.commit();
    repo.write("a.txt", "one\n2\n");
    let desk = Desk::new(&repo);
    let call = |request: &str| -> serde_json::Value {
        serde_json::from_str(&handle(&desk.db, request)).unwrap()
    };
    let rev = || {
        call(r#"{"op":"revision"}"#)["ok"]["revision"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let r0 = rev();
    assert_eq!(rev(), r0);

    desk.ok(&["submit", "--title", "Revision test"]);
    let r1 = rev();
    assert_ne!(r1, r0);
    assert_eq!(rev(), r1);

    let added = call(r#"{"op":"comment","id":1,"round":1,"body":"Check this"}"#);
    let comment_id = added["ok"]["id"].as_i64().unwrap();
    let r2 = rev();
    assert_ne!(r2, r1);

    assert!(
        call(r#"{"op":"viewed","id":1,"round":1,"path":"a.txt","viewed":true}"#)["ok"].is_object()
    );
    let r3 = rev();
    assert_ne!(r3, r2);

    assert!(
        call(&format!(
            r#"{{"op":"delete_comment","id":1,"round":1,"comment":{comment_id}}}"#
        ))["ok"]
            .is_object()
    );
    let r4 = rev();
    assert_ne!(r4, r3);

    assert!(
        call(
            r#"{"op":"verdict","id":1,"round":1,"verdict":"changes_requested","note":"Please tweak"}"#
        )["ok"]
            .is_object()
    );
    let r5 = rev();
    assert_ne!(r5, r4);

    repo.write("a.txt", "one\ntwo fixed\n");
    desk.ok(&["submit", "--review", "1", "--summary", "Fixed"]);
    let r6 = rev();
    assert_ne!(r6, r5);

    let round2_digest =
        call(r#"{"op":"round","id":1,"number":2}"#)["ok"]["info"]["snapshot_digest"]
            .as_str()
            .unwrap()
            .to_owned();
    assert!(
        call(&format!(
            r#"{{"op":"evidence","review_id":1,"round":2,"digest":"{round2_digest}","provider":"cargo","check":"unit","result":"passed","started_at":1,"finished_at":2}}"#
        ))["ok"]["evidence_id"]
            .is_i64()
    );
    let r6_ev = rev();
    assert_ne!(r6_ev, r6);

    // Even if the live repo later exceeds MAX_FILES, interdiff and export read
    // only stored rounds without invoking Git.
    fs::create_dir_all(repo.0.join("bulk")).unwrap();
    for i in 0..305 {
        repo.write(&format!("bulk/f{i}.txt"), "x\n");
    }
    let interdiff = call(r#"{"op":"interdiff","id":1,"number":2}"#);
    assert_eq!(interdiff["ok"]["earlier"], 1);
    assert_eq!(interdiff["ok"]["files"][0]["path"], "a.txt");
    let exported = Store::open(&desk.db).unwrap().export_review(1).unwrap();
    assert_eq!(exported.rounds.len(), 2);
    assert!(
        exported
            .rounds
            .iter()
            .all(|round| round.current_snapshot_digest.is_none())
    );

    assert!(call(r#"{"op":"close","id":1}"#)["ok"].is_object());
    let r7 = rev();
    assert_ne!(r7, r6_ev);
    // Idempotent close does not mutate revision or emit duplicate state changes.
    assert!(call(r#"{"op":"close","id":1}"#)["ok"].is_object());
    assert_eq!(rev(), r7);
}

#[test]
fn v1_backfill_succeeds_with_deleted_repo_and_enforces_pre_approval_freshness() {
    let deleted_repo = Repository::new();
    deleted_repo.write("gone.txt", "before\n");
    deleted_repo.commit();
    deleted_repo.write("gone.txt", "after\n");
    let deleted_snap = capture(&deleted_repo);

    let live_repo = Repository::new();
    live_repo.write("live.txt", "v1\n");
    live_repo.commit();
    live_repo.write("live.txt", "v2\n");
    let live_snap = capture(&live_repo);

    let db = live_repo.0.join(".git/v1-backfill.db");
    let mut old = Store::open_with(&db, &[]).unwrap();
    old.create_review(
        &NewReview {
            title: "Deleted repo review",
            request: None,
            look_for: &[],
            agent: None,
            summary: None,
            session: None,
        },
        &deleted_snap,
    )
    .unwrap();
    old.create_review(
        &NewReview {
            title: "Live repo review",
            request: None,
            look_for: &[],
            agent: None,
            summary: None,
            session: None,
        },
        &live_snap,
    )
    .unwrap();
    drop(old);

    // Delete the first repository before upgrading and approving the second.
    fs::remove_dir_all(&deleted_repo.0).unwrap();

    let mut store = Store::open(&db).unwrap();
    live_repo.write("live.txt", "v2-dirty\n");
    let err = store
        .set_verdict(2, 1, Verdict::Approved, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed since round"), "{err}");

    live_repo.write("live.txt", "v2\n");
    store.set_verdict(2, 1, Verdict::Approved, None).unwrap();

    let r1 = store.review(1).unwrap();
    let r2 = store.review(2).unwrap();
    assert_eq!(
        r1.rounds[0].snapshot_digest.as_deref().map(str::len),
        Some(64)
    );
    assert_eq!(
        r2.rounds[0].snapshot_digest.as_deref().map(str::len),
        Some(64)
    );
    assert_eq!(r2.status, Status::Approved);
}

#[test]
fn multiline_range_comments_render_validate_and_normalize() {
    let repo = Repository::new();
    repo.write("a.txt", "old one\nold two\nold three\nold four\n");
    repo.commit();
    repo.write(
        "a.txt",
        "line one\nline two\nline three\nline four\nline five\nline six\n",
    );
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Range comments"]);

    // Validation errors.
    assert!(
        desk.fails(&["comment", "1", "--file", "a.txt", "--end-line", "4", "Oops"])
            .contains("An end line requires a starting --line or --old-line.")
    );
    assert!(
        desk.fails(&["comment", "1", "--end-line", "4", "Oops"])
            .contains("An end line requires a starting --line or --old-line.")
    );
    assert!(
        desk.fails(&[
            "comment",
            "1",
            "--file",
            "a.txt",
            "--line",
            "4",
            "--end-line",
            "2",
            "Backwards",
        ])
        .contains("End line 2 must be at or after start line 4.")
    );
    assert!(
        desk.fails(&[
            "comment",
            "1",
            "--file",
            "a.txt",
            "--line",
            "2",
            "--end-line",
            "7",
            "Past end",
        ])
        .contains("End line 7 is outside the current version of a.txt, which has 6 lines.")
    );
    assert!(
        desk.fails(&[
            "comment",
            "1",
            "--file",
            "a.txt",
            "--old-line",
            "1",
            "--end-line",
            "5",
            "Past base",
        ])
        .contains("End line 5 is outside the base version of a.txt, which has 4 lines.")
    );

    // Same start and end line normalizes to a single-line comment.
    let single = desk.ok(&[
        "comment",
        "1",
        "--file",
        "a.txt",
        "--line",
        "5",
        "--end-line",
        "5",
        "Single normalized",
    ]);
    assert!(single.contains("on a.txt:5."), "{single}");

    // New-side multi-line range.
    let new_range = desk.ok(&[
        "comment",
        "1",
        "--file",
        "a.txt",
        "--line",
        "2",
        "--end-line",
        "4",
        "Tighten this block",
    ]);
    assert!(new_range.contains("on a.txt:2-4."), "{new_range}");

    // Old-side multi-line range.
    let old_range = desk.ok(&[
        "comment",
        "1",
        "--file",
        "a.txt",
        "--old-line",
        "1",
        "--end-line",
        "2",
        "Why drop these two?",
    ]);
    assert!(old_range.contains("on a.txt:1-2."), "{old_range}");

    let shown = desk.ok(&["show", "1"]);
    assert!(shown.contains("a.txt:2-4"), "{shown}");
    assert!(shown.contains("a.txt:1-2 (base)"), "{shown}");
    assert!(
        shown.contains("  a.txt:5\n") && !shown.contains("a.txt:5-5"),
        "{shown}"
    );

    desk.ok(&["request-changes", "1"]);

    let (code, markdown) = desk.feedback(&["1"]);
    assert_eq!(code, 3);
    for expected in [
        "## 1. a.txt, lines 1-2 of the base version",
        "> 1 | old one",
        "> 2 | old two",
        "  3 | old three",
        "  4 | old four",
        "Why drop these two?",
        "## 2. a.txt:2-4",
        "  1 | line one",
        "> 2 | line two",
        "> 3 | line three",
        "> 4 | line four",
        "  5 | line five",
        "  6 | line six",
        "Tighten this block",
        "## 3. a.txt:5",
        "> 5 | line five",
        "Single normalized",
    ] {
        assert!(
            markdown.contains(expected),
            "missing {expected:?} in:\n{markdown}"
        );
    }
    assert!(!markdown.contains("a.txt:5-5"), "{markdown}");

    let (code, raw_json) = desk.feedback(&["1", "--json"]);
    assert_eq!(code, 3);
    let json: serde_json::Value = serde_json::from_str(&raw_json).unwrap();
    let comments = json["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 3);

    assert_eq!(comments[0]["path"], "a.txt");
    assert_eq!(comments[0]["line"], 1);
    assert_eq!(comments[0]["end_line"], 2);
    assert_eq!(comments[0]["side"], "old");
    assert_eq!(comments[0]["context"].as_array().unwrap().len(), 4);

    assert_eq!(comments[1]["path"], "a.txt");
    assert_eq!(comments[1]["line"], 2);
    assert_eq!(comments[1]["end_line"], 4);
    assert_eq!(comments[1]["side"], "new");
    assert_eq!(comments[1]["context"].as_array().unwrap().len(), 6);

    assert_eq!(comments[2]["path"], "a.txt");
    assert_eq!(comments[2]["line"], 5);
    assert_eq!(comments[2]["end_line"], serde_json::Value::Null);
    assert_eq!(comments[2]["side"], "new");
}

#[test]
fn bridge_supports_range_comments_delete_review_and_list_diffstats() {
    use review_desk::bridge::handle;

    let repo = Repository::new();
    repo.write("a.txt", "one\ntwo\nthree\nfour\n");
    repo.write("b.txt", "keep\nold\n");
    repo.write("bin.dat", [0, 1, 2]);
    repo.commit();

    repo.write("a.txt", "one\nTWO\nTHREE\nfour\nfive\n"); // +3 -2
    repo.write("b.txt", "keep\n"); // +0 -1
    repo.write("bin.dat", [0, 1, 3]); // binary (+0 -0)
    repo.write("c.txt", "brand new\n"); // +1 -0
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Diffstats & Bridge"]);
    desk.ok(&["submit", "--title", "Keep this review"]);

    let call = |request: &str| -> serde_json::Value {
        serde_json::from_str(&handle(&desk.db, request)).unwrap()
    };

    // Initial list stats across 4 files: 0 viewed, +4 -3.
    let list = call(r#"{"op":"list","all":true}"#);
    let r1_summary = list["ok"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == 1)
        .unwrap();
    assert_eq!(r1_summary["files"], 4);
    assert_eq!(r1_summary["viewed_files"], 0);
    assert_eq!(r1_summary["added_lines"], 4);
    assert_eq!(r1_summary["removed_lines"], 3);

    // Mark two files viewed and confirm viewed_files updates.
    assert!(
        call(r#"{"op":"viewed","id":1,"round":1,"path":"a.txt","viewed":true}"#)["ok"].is_object()
    );
    assert!(
        call(r#"{"op":"viewed","id":1,"round":1,"path":"c.txt","viewed":true}"#)["ok"].is_object()
    );
    let list = call(r#"{"op":"list","all":false}"#);
    let r1_summary = list["ok"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == 1)
        .unwrap();
    assert_eq!(r1_summary["files"], 4);
    assert_eq!(r1_summary["viewed_files"], 2);
    assert_eq!(r1_summary["added_lines"], 4);
    assert_eq!(r1_summary["removed_lines"], 3);

    // Range comments through bridge.
    let added = call(
        r#"{"op":"comment","id":1,"round":1,"path":"a.txt","line":2,"end_line":3,"side":"new","body":"Check range"}"#,
    );
    assert!(added["ok"]["id"].is_i64(), "{added}");
    let normalized = call(
        r#"{"op":"comment","id":1,"round":1,"path":"a.txt","line":4,"end_line":4,"side":"new","body":"Normalized"}"#,
    );
    assert!(normalized["ok"]["id"].is_i64(), "{normalized}");
    assert!(
        call(
            r#"{"op":"comment","id":1,"round":1,"path":"a.txt","end_line":3,"body":"Missing start"}"#
        )["error"]
            .as_str()
            .unwrap()
            .contains("An end line requires a starting --line or --old-line.")
    );
    let round = call(r#"{"op":"round","id":1,"number":1}"#);
    assert_eq!(round["ok"]["comments"][0]["line"], 2);
    assert_eq!(round["ok"]["comments"][0]["end_line"], 3);
    assert_eq!(round["ok"]["comments"][0]["side"], "new");
    assert_eq!(round["ok"]["comments"][1]["line"], 4);
    assert_eq!(
        round["ok"]["comments"][1]["end_line"],
        serde_json::Value::Null
    );

    // Submit round 2 with fewer files: list stats reflect ONLY the latest round.
    repo.write("b.txt", "keep\nold\n");
    fs::remove_file(repo.0.join("c.txt")).unwrap();
    desk.ok(&["submit", "--review", "1", "--summary", "Trimmed"]);
    let list = call(r#"{"op":"list","all":true}"#);
    let r1_summary = list["ok"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == 1)
        .unwrap();
    assert_eq!(r1_summary["rounds"], 2);
    assert_eq!(r1_summary["files"], 2);
    assert_eq!(r1_summary["viewed_files"], 0);
    assert_eq!(r1_summary["added_lines"], 3);
    assert_eq!(r1_summary["removed_lines"], 2);

    // Attach evidence on round 2 and delete review #1 through the bridge.
    let digest = call(r#"{"op":"round","id":1,"number":2}"#)["ok"]["info"]["snapshot_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        call(&format!(
            r#"{{"op":"evidence","review_id":1,"round":2,"digest":"{digest}","provider":"cargo","check":"unit","result":"pass","started_at":1,"finished_at":2}}"#
        ))["ok"]["evidence_id"]
            .is_i64()
    );

    let rev_before_delete = call(r#"{"op":"revision"}"#)["ok"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let deleted = call(r#"{"op":"delete_review","id":1}"#);
    assert_eq!(deleted["ok"]["scope"], "review");
    assert_eq!(deleted["ok"]["deleted_reviews"], 1);
    assert_eq!(deleted["ok"]["deleted_rounds"], 2);
    assert_eq!(deleted["ok"]["deleted_files"], 6);
    assert_eq!(deleted["ok"]["deleted_comments"], 2);
    assert_eq!(deleted["ok"]["deleted_evidence"], 1);
    assert_eq!(deleted["ok"]["remaining_reviews"], 0);
    assert_eq!(deleted["ok"]["remaining_rounds"], 0);
    assert_eq!(deleted["ok"]["remaining_files"], 0);
    assert_eq!(deleted["ok"]["remaining_comments"], 0);
    assert_eq!(deleted["ok"]["remaining_evidence"], 0);

    let rev_after_delete = call(r#"{"op":"revision"}"#)["ok"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(rev_after_delete, rev_before_delete);

    // Review #1 is gone, deleting again errors, and review #2 remains intact.
    assert!(call(r#"{"op":"review","id":1}"#)["error"].is_string());
    assert!(
        call(r#"{"op":"delete_review","id":1}"#)["error"]
            .as_str()
            .unwrap()
            .contains("Review #1 does not exist.")
    );
    let remaining = call(r#"{"op":"list","all":true}"#)["ok"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], 2);
    assert_eq!(remaining[0]["title"], "Keep this review");
}

#[test]
fn bridge_cumulative_interdiff_spans_unreviewed_rounds_and_supports_explicit_baseline() {
    use review_desk::bridge::handle;

    let repo = Repository::new();
    repo.write("alpha.rs", "fn a() -> i32 { 1 }\n");
    repo.write("beta.rs", "fn b() -> i32 { 1 }\n");
    repo.commit();

    repo.write("alpha.rs", "fn a() -> i32 { 2 }\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Multi-round agent loop"]);

    let call = |request: &str| -> serde_json::Value {
        serde_json::from_str(&handle(&desk.db, request)).unwrap()
    };

    // Reviewer requests changes on round 1.
    assert!(
        call(
            r#"{"op":"verdict","id":1,"round":1,"verdict":"changes_requested","note":"Update alpha and beta"}"#
        )["ok"]
        .is_object()
    );

    // Agent submits round 2 (edits alpha) and then round 3 (edits beta) while reviewer is away.
    repo.write("alpha.rs", "fn a() -> i32 { 3 }\n");
    desk.ok(&["submit", "--review", "1", "--summary", "Round 2 alpha"]);

    repo.write("beta.rs", "fn b() -> i32 { 2 }\n");
    desk.ok(&["submit", "--review", "1", "--summary", "Round 3 beta"]);

    // Default interdiff for round 3 compares against round 1 (last reviewed) cumulatively.
    let cumulative = call(r#"{"op":"interdiff","id":1,"number":3}"#);
    assert_eq!(cumulative["ok"]["earlier"], 1);
    assert_eq!(cumulative["ok"]["later"], 3);
    assert_eq!(cumulative["ok"]["baseline_reason"], "last_reviewed");
    assert_eq!(cumulative["ok"]["cumulative"], true);
    assert_eq!(cumulative["ok"]["skipped_rounds"], 1);
    let paths: Vec<&str> = cumulative["ok"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"alpha.rs"), "{paths:?}");
    assert!(paths.contains(&"beta.rs"), "{paths:?}");

    // Explicit baseline round 2 compares only round 2 -> round 3.
    let explicit = call(r#"{"op":"interdiff","id":1,"number":3,"earlier":2}"#);
    assert_eq!(explicit["ok"]["earlier"], 2);
    assert_eq!(explicit["ok"]["later"], 3);
    assert_eq!(explicit["ok"]["baseline_reason"], "explicit");
    assert_eq!(explicit["ok"]["cumulative"], false);
    let explicit_paths: Vec<&str> = explicit["ok"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(explicit_paths, vec!["beta.rs"]);
}

#[test]
fn suggested_code_edits_and_omitted_diff_notices_surface_cleanly() {
    use review_desk::feedback;

    let repo = Repository::new();
    repo.write("lib.rs", "let retries = 1;\nlet timeout = 5;\n");
    repo.commit();

    repo.write("lib.rs", "let retries = 2;\nlet timeout = 5;\n");
    repo.write("huge.txt", vec![b'x'; 512 * 1024 + 64]);
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Suggestions and large file"]);

    let mut store = Store::open(&desk.db).unwrap();
    let round = store.round(1, Some(1)).unwrap();

    // Oversized file gets an actionable notice and triggers the omitted_file_diffs attention signal.
    let huge = round
        .files
        .iter()
        .find(|f| f.file.path == "huge.txt")
        .unwrap();
    let notice = huge.file.notice.as_deref().unwrap();
    assert!(
        notice.contains("over the 512 KiB limit")
            && notice.contains("diff omitted")
            && notice.contains("--base <rev>"),
        "{notice}"
    );
    let omitted_signal = round
        .attention
        .iter()
        .find(|s| s.code == "omitted_file_diffs")
        .expect("expected omitted_file_diffs attention signal");
    assert!(omitted_signal.advisory);
    assert!(omitted_signal.detail.contains("huge.txt"));

    // Comment containing a ```suggestion block.
    let body = "Use 3 retries for transient errors:\n\n```suggestion\nlet retries = 3;\n```";
    store
        .add_comment(
            1,
            1,
            &NewComment {
                path: Some("lib.rs"),
                line: Some((1, Side::New)),
                end_line: None,
                body,
            },
        )
        .unwrap();

    // Clipboard markdown formatter works even before a verdict is recorded.
    let review = store.review(1).unwrap();
    let updated_round = store.round(1, Some(1)).unwrap();
    let clipboard = feedback::render_comments_markdown(&review, &updated_round);
    assert!(clipboard.contains("lib.rs:1"), "{clipboard}");
    assert!(
        clipboard.contains("```suggestion\nlet retries = 3;\n```"),
        "{clipboard}"
    );
    assert!(
        clipboard.contains("concrete replacement code"),
        "{clipboard}"
    );

    // Extract suggestions directly (both backtick and tilde fences, ignoring unclosed fences).
    assert_eq!(
        feedback::extract_suggestions(body),
        vec!["let retries = 3;"]
    );
    assert_eq!(
        feedback::extract_suggestions("~~~suggestion\na\nb\n~~~\n```suggestion\nunclosed"),
        vec!["a\nb"]
    );

    // After requesting changes, both Markdown and JSON feedback expose the suggestion cleanly.
    store
        .set_verdict(1, 1, Verdict::ChangesRequested, None)
        .unwrap();
    let (code, md) = desk.feedback(&["1"]);
    assert_eq!(code, 3);
    assert!(md.contains("```suggestion\nlet retries = 3;\n```"), "{md}");
    assert!(md.contains("concrete replacement code"), "{md}");

    let (code, raw_json) = desk.feedback(&["1", "--json"]);
    assert_eq!(code, 3);
    let payload: serde_json::Value = serde_json::from_str(&raw_json).unwrap();
    assert_eq!(
        payload["comments"][0]["suggestions"],
        serde_json::json!(["let retries = 3;"])
    );

    // Hitting the 300-file cap in snapshot::capture gives concrete --base guidance.
    fs::create_dir_all(repo.0.join("bulk")).unwrap();
    for i in 0..305 {
        repo.write(&format!("bulk/f{i}.txt"), "x\n");
    }
    let root = snapshot::repository_root(&repo.0).unwrap();
    let base = snapshot::resolve_base(&root, None).unwrap();
    let cap_err = snapshot::capture(&root, &base).unwrap_err().to_string();
    assert!(
        cap_err.contains("300-file limit")
            && cap_err.contains("--base <rev>")
            && cap_err.contains(snapshot::short_rev(&base)),
        "{cap_err}"
    );
}
