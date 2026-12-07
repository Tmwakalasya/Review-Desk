mod common;

use common::Repository;
use review_desk::snapshot::{self, Change};
use review_desk::store::{NewComment, NewReview, Side, Status, Store, Verdict};
use std::fs;
use std::path::{Path, PathBuf};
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
    assert_eq!(fs::read(repo.0.join(".git/index")).unwrap(), index_before);
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-z"]).stdout,
        status_before
    );
    assert!(desk.ok(&["feedback", "1"]).contains("waiting for review"));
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
    desk.ok(&["request-changes", "1", "Also keep the tone"]);
    let feedback = desk.ok(&["feedback", "1"]);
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
    assert!(
        desk.ok(&["feedback", "1"])
            .contains("waiting for review (round 2)")
    );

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

    desk.ok(&["approve", "1", "Nice"]);
    let approved = desk.ok(&["feedback", "1"]);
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
    assert!(desk.ok(&["feedback", "1"]).contains("Status: closed"));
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
    repo.write("bin", [0, 1, 2]);
    repo.write("big.txt", vec![b'a'; 600 * 1024]);
    repo.commit();
    repo.git(&["mv", "old.txt", "new.txt"]);
    fs::remove_file(repo.0.join("gone.txt")).unwrap();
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

    let gone = file("gone.txt");
    assert_eq!(
        (gone.change, gone.before.as_deref(), gone.after.as_deref()),
        (Change::Deleted, Some("bye\n"), None)
    );
    assert!(file("bin").notice.as_deref().unwrap().contains("binary"));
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
fn snapshot_never_runs_repository_helpers() {
    let repo = Repository::new();
    repo.write("document.txt", "before\n");
    repo.write(".gitattributes", "*.txt diff=unsafe\n");
    repo.commit();
    repo.write("document.txt", "after\n");
    repo.git(&[
        "config",
        "diff.unsafe.textconv",
        "sh -c 'touch helper-was-run'",
    ]);
    repo.git(&["config", "diff.external", "sh -c 'touch helper-was-run'"]);
    repo.git(&["config", "core.fsmonitor", "sh -c 'touch helper-was-run'"]);
    let snap = capture(&repo);
    assert!(snap.files[0].patch.as_deref().unwrap().contains("+after"));
    assert!(!repo.0.join("helper-was-run").exists());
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
fn snapshot_works_before_the_first_commit() {
    let repo = Repository::new();
    repo.write("first.txt", "hello\n");
    repo.git(&["add", "first.txt"]);
    let snap = capture(&repo);
    assert_eq!(snap.head, None);
    assert_eq!(snap.files[0].change, Change::Added);
    assert!(snap.files[0].patch.as_deref().unwrap().contains("+hello"));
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
            },
            &snap,
        )
        .unwrap();
    let mut store = Store::open(&db).unwrap();
    store.set_viewed(id, "a.txt", true).unwrap();
    assert!(store.set_viewed(id, "missing.txt", true).is_err());
    store
        .add_comment(
            id,
            &NewComment {
                path: Some("a.txt"),
                line: Some((1, Side::Old)),
                body: "was one",
            },
        )
        .unwrap();
    store
        .set_verdict(id, Verdict::ChangesRequested, None)
        .unwrap();

    let reopened = Store::open(&db).unwrap();
    let review = reopened.review(id).unwrap();
    assert_eq!(review.status, Status::ChangesRequested);
    assert_eq!(review.look_for, ["It works"]);
    let round = reopened.round(id, None).unwrap();
    assert_eq!(round.info.summary, None);
    assert!(round.files[0].viewed);
    assert_eq!(round.comments[0].side, Some(Side::Old));
    assert!(Path::new(&db).exists());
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
    let added =
        call(r#"{"op":"comment","id":1,"path":"a.txt","line":2,"side":"new","body":"why?"}"#);
    let comment = added["ok"]["id"].as_i64().unwrap();
    assert_eq!(
        call(r#"{"op":"viewed","id":1,"path":"a.txt","viewed":true}"#)["ok"],
        serde_json::json!({})
    );
    assert!(
        call(&format!(
            r#"{{"op":"delete_comment","id":1,"comment":{comment}}}"#
        ))["ok"]
            .is_object()
    );
    let refused = call(r#"{"op":"verdict","id":1,"verdict":"changes_requested"}"#);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("Say what should change")
    );
    assert_eq!(
        call(r#"{"op":"verdict","id":1,"verdict":"approved","note":"ok"}"#)["ok"]["round"],
        1
    );
    assert!(
        call(r#"{"op":"guide"}"#)["ok"]
            .as_str()
            .unwrap()
            .contains("review-desk submit")
    );
    assert!(call(r#"{"op":"nope"}"#)["error"].is_string());
    assert!(call(r#"{"op":"interdiff","id":1,"number":1}"#)["error"].is_string());
}
