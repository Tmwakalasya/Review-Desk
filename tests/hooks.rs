//! The Claude Code approval gate: sessions recorded by `submit`, the
//! SessionStart and Stop hooks, and installing them with `init`. Everything
//! runs through the real binary with a scratch database and a scratch Claude
//! Code settings folder.
mod common;

use common::Repository;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Desk {
    repo: Repository,
    db: PathBuf,
    settings: PathBuf,
}

impl Desk {
    fn new() -> Self {
        let repo = Repository::new();
        repo.write("app.txt", "one\n");
        repo.commit();
        let db = repo.0.join(".git/reviews.db");
        let settings = repo.0.join(".git/claude-config");
        Self { repo, db, settings }
    }

    fn command(&self, args: &[&str], session: Option<&str>) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_review-desk"));
        command
            .args(args)
            .current_dir(&self.repo.0)
            .env("REVIEW_DESK_DB", &self.db)
            .env("CLAUDE_CONFIG_DIR", &self.settings)
            .env_remove("REVIEW_DESK_SESSION")
            .env_remove("CLAUDE_ENV_FILE");
        if let Some(session) = session {
            command.env("REVIEW_DESK_SESSION", session);
        }
        command
    }

    fn run(&self, args: &[&str], session: Option<&str>) -> Output {
        let output = self.command(args, session).output().unwrap();
        assert!(
            output.status.success(),
            "review-desk {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn submit(&self, text: &str, session: Option<&str>) {
        self.repo.write("app.txt", text);
        self.run(&["submit", "--title", "Change the text"], session);
    }

    fn resubmit(&self, id: &str, text: &str, session: Option<&str>) {
        self.repo.write("app.txt", text);
        self.run(&["submit", "--review", id, "--summary", "Fixed"], session);
    }

    /// Run a hook with `input` on stdin; returns (exit code, stdout, stderr).
    fn hook(&self, event: &str, input: &str, env_file: Option<&Path>) -> (i32, String, String) {
        let mut command = self.command(&["hook", event], None);
        if let Some(env_file) = env_file {
            command.env("CLAUDE_ENV_FILE", env_file);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    /// The Stop hook's decision for `session`: the block reason, or None.
    fn stop(&self, session: &str) -> Option<String> {
        let input = format!(
            r#"{{"session_id":"{session}","hook_event_name":"Stop","stop_hook_active":false,"cwd":"/tmp"}}"#
        );
        let (code, stdout, stderr) = self.hook("stop", &input, None);
        assert_eq!(code, 0, "stop hook failed: {stderr}");
        if stdout.trim().is_empty() {
            return None;
        }
        let output: Value = serde_json::from_str(stdout.trim()).unwrap();
        assert_eq!(output["decision"], "block");
        Some(output["reason"].as_str().unwrap().to_owned())
    }

    #[cfg(unix)]
    fn settings_json(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.settings.join("settings.json")).unwrap())
            .unwrap()
    }
}

#[test]
fn a_session_is_held_until_the_review_it_submitted_is_approved() {
    let desk = Desk::new();
    desk.submit("two\n", Some("session-a"));

    let reason = desk
        .stop("session-a")
        .expect("waiting review holds the session");
    assert!(reason.contains("review #1"), "{reason}");
    assert!(reason.contains("feedback 1 --wait 90"), "{reason}");
    assert!(reason.contains("status 4"), "{reason}");
    // An inherited REVIEW_DESK_DB also reaches the agent's shell; repeating it
    // would stop the command matching rules such as Bash(review-desk:*).
    assert!(!reason.contains("REVIEW_DESK_DB"), "{reason}");
    // Other sessions, including ones that never used Review Desk, finish freely.
    assert_eq!(desk.stop("session-b"), None);

    desk.run(&["comment", "1", "Say three"], None);
    desk.run(&["request-changes", "1"], None);
    let reason = desk
        .stop("session-a")
        .expect("changes requested holds the session");
    assert!(reason.contains("requested changes"), "{reason}");
    assert!(reason.contains("feedback 1`"), "{reason}");
    assert!(reason.contains("submit --review 1"), "{reason}");

    desk.resubmit("1", "three\n", Some("session-a"));
    assert!(desk.stop("session-a").unwrap().contains("round 2"));

    // Pre-approval: working-tree edits after capture refuse approval and keep
    // holding the session until the captured snapshot matches again.
    desk.repo.write("app.txt", "three-dirty\n");
    let refused = desk
        .command(&["approve", "1", "--round", "2"], None)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    let refused_err = String::from_utf8_lossy(&refused.stderr);
    assert!(refused_err.contains("changed since round"), "{refused_err}");
    assert!(desk.stop("session-a").unwrap().contains("round 2"));

    desk.repo.write("app.txt", "three\n");
    desk.run(&["approve", "1", "--round", "2"], None);
    assert_eq!(desk.stop("session-a"), None);

    // Post-approval: approval is an immutable historical decision bound to
    // round 2's snapshot. Committing and continuing to edit must keep the
    // review approved, never re-block the Stop hook, and never re-enter inbox.
    desk.repo.commit();
    desk.repo.write("app.txt", "four\n");
    let feedback = desk
        .command(&["feedback", "1", "--json"], None)
        .output()
        .unwrap();
    assert_eq!(feedback.status.code(), Some(0));
    let feedback_json: Value = serde_json::from_slice(&feedback.stdout).unwrap();
    assert_eq!(feedback_json["status"], "approved");
    assert_eq!(desk.stop("session-a"), None);

    let active_list = String::from_utf8(desk.run(&["list"], None).stdout).unwrap();
    assert!(active_list.contains("No open reviews"), "{active_list}");
    let all_list = String::from_utf8(desk.run(&["list", "--all"], None).stdout).unwrap();
    assert!(all_list.contains("approved"), "{all_list}");

    let resubmit_after_approve = desk
        .command(
            &["submit", "--review", "1", "--summary", "More"],
            Some("session-a"),
        )
        .output()
        .unwrap();
    assert!(!resubmit_after_approve.status.success());
    let resubmit_err = String::from_utf8_lossy(&resubmit_after_approve.stderr);
    assert!(resubmit_err.contains("already approved"), "{resubmit_err}");

    // Even if that repository later accumulates >300 changed files, listing
    // the inbox and checking the Stop hook must succeed without invoking Git.
    fs::create_dir_all(desk.repo.0.join("bulk")).unwrap();
    for i in 0..305 {
        desk.repo.write(&format!("bulk/file-{i}.txt"), "x\n");
    }
    let active_list = String::from_utf8(desk.run(&["list"], None).stdout).unwrap();
    assert!(active_list.contains("No open reviews"), "{active_list}");
    let all_list = String::from_utf8(desk.run(&["list", "--all"], None).stdout).unwrap();
    assert!(all_list.contains("approved"), "{all_list}");
    assert_eq!(desk.stop("session-a"), None);
}

#[test]
fn a_later_session_that_resubmits_takes_over_the_review() {
    let desk = Desk::new();
    desk.submit("two\n", Some("session-a"));
    desk.run(&["request-changes", "1", "Say three"], None);
    // The first session lost its context; a new one picks the review up.
    desk.resubmit("1", "three\n", Some("session-b"));
    assert_eq!(desk.stop("session-a"), None);
    assert!(desk.stop("session-b").is_some());
    desk.run(&["close", "1"], None);
    assert_eq!(desk.stop("session-b"), None);
}

#[test]
fn reviews_without_a_valid_session_never_hold_anyone() {
    let desk = Desk::new();
    desk.submit("two\n", None);
    desk.repo.write("other.txt", "x\n");
    desk.run(&["submit", "--title", "Second"], Some("bad id; rm -rf /"));
    assert_eq!(desk.stop("bad"), None);
    assert_eq!(desk.stop("session-a"), None);
}

#[test]
fn the_stop_hook_fails_open() {
    let desk = Desk::new();
    // No database yet: nothing to wait for, and none is created.
    assert_eq!(desk.stop("session-a"), None);
    assert!(!desk.db.exists());
    desk.submit("two\n", Some("session-a"));
    for input in [
        "",
        "not json",
        "{}",
        r#"{"session_id": 7}"#,
        r#"{"session_id":"a b"}"#,
    ] {
        let (code, stdout, _) = desk.hook("stop", input, None);
        assert_eq!((code, stdout.as_str()), (0, ""), "input {input:?}");
    }
    // A database from a newer Review Desk is reported, not obeyed.
    let conn = rusqlite::Connection::open(&desk.db).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let (code, stdout, stderr) = desk.hook("stop", r#"{"session_id":"session-a"}"#, None);
    assert_eq!((code, stdout.as_str()), (0, ""));
    assert!(stderr.contains("Not holding the session"), "{stderr}");
}

#[test]
fn unreadable_and_oversized_hook_input_does_not_hold_a_session() {
    let desk = Desk::new();
    desk.submit("two\n", Some("session-a"));
    let mut oversized = br#"{"session_id":"session-a"}"#.to_vec();
    oversized.resize((1 << 20) + 1, b' ');
    for event in ["session-start", "stop"] {
        for input in [vec![0xff], oversized.clone()] {
            let mut child = desk
                .command(&["hook", event], None)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(&input).unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("Not holding the session"));
        }
    }
}

#[test]
fn session_start_exports_the_session_for_later_commands() {
    let desk = Desk::new();
    let env_file = desk.repo.0.join(".git/claude-env");
    let input = r#"{"session_id":"3f2a-41c9","hook_event_name":"SessionStart","source":"startup"}"#;
    let (code, _, _) = desk.hook("session-start", input, Some(&env_file));
    assert_eq!(code, 0);
    let exported = fs::read_to_string(&env_file).unwrap();
    assert_eq!(exported, "export REVIEW_DESK_SESSION='3f2a-41c9'\n");

    // The exported line, run before a command the way Claude Code does,
    // reaches submit.
    desk.repo.write("app.txt", "two\n");
    #[cfg(unix)]
    {
        let script = format!(
            ". '{}' && '{}' submit --title 'From the shell'",
            env_file.display(),
            env!("CARGO_BIN_EXE_review-desk")
        );
        let output = Command::new("/bin/sh")
            .args(["-c", &script])
            .current_dir(&desk.repo.0)
            .env("REVIEW_DESK_DB", &desk.db)
            .env_remove("REVIEW_DESK_SESSION")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(desk.stop("3f2a-41c9").is_some());
    }

    // Unsafe IDs are never written into the shell file.
    let (code, _, stderr) = desk.hook(
        "session-start",
        r#"{"session_id":"x'; touch /tmp/pwned; '"}"#,
        Some(&env_file),
    );
    assert_eq!(code, 0);
    assert!(stderr.contains("Unexpected session ID"), "{stderr}");
    assert_eq!(fs::read_to_string(&env_file).unwrap(), exported);
    // Outside Claude Code there is no env file and nothing to do.
    assert_eq!(desk.hook("session-start", input, None).0, 0);
}

#[cfg(unix)]
#[test]
fn init_installs_the_hooks_once_and_keeps_other_settings() {
    let desk = Desk::new();
    fs::create_dir_all(&desk.settings).unwrap();
    let existing = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }]
  }
}
"#;
    fs::write(desk.settings.join("settings.json"), existing).unwrap();

    let preview = desk.run(
        &[
            "init",
            "--agent",
            "claude",
            "--require-approval",
            "--preview",
        ],
        None,
    );
    assert!(String::from_utf8_lossy(&preview.stdout).contains("until its review is approved"));
    assert_eq!(
        fs::read_to_string(desk.settings.join("settings.json")).unwrap(),
        existing
    );

    desk.run(&["init", "--agent", "claude", "--require-approval"], None);
    let settings = desk.settings_json();
    assert_eq!(settings["model"], "opus");
    let stop = settings["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop[0]["hooks"][0]["command"], "say done");
    assert_eq!(stop[1]["hooks"][0]["command"], "review-desk hook stop");
    assert_eq!(stop[1]["hooks"][0]["timeout"], 30);
    assert_eq!(
        settings["hooks"]["SessionStart"][0]["hooks"][0]["command"],
        "review-desk hook session-start"
    );

    // Running setup again changes nothing.
    let again = desk.run(&["init", "--agent", "claude", "--require-approval"], None);
    assert!(String::from_utf8_lossy(&again.stdout).contains("unchanged"));
    assert_eq!(desk.settings_json(), settings);

    // A moved CLI replaces our hook instead of adding a second one.
    let moved = desk.repo.0.join(".git/Review Desk.app/review-desk");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_review-desk"), &moved).unwrap();
    let moved = moved.to_str().unwrap();
    desk.run(
        &[
            "init",
            "--agent",
            "claude",
            "--require-approval",
            "--command",
            moved,
        ],
        None,
    );
    let settings = desk.settings_json();
    let stop = settings["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop.len(), 2, "{stop:?}");
    assert_eq!(stop[0]["hooks"][0]["command"], "say done");
    assert_eq!(
        stop[1]["hooks"][0]["command"],
        format!("'{moved}' hook stop")
    );
    assert_eq!(
        settings["hooks"]["SessionStart"].as_array().unwrap().len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn the_installed_stop_command_runs_through_the_shell() {
    let desk = Desk::new();
    let moved = desk.repo.0.join(".git/Review Desk.app/review-desk");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_review-desk"), &moved).unwrap();
    desk.run(
        &[
            "init",
            "--agent",
            "both",
            "--require-approval",
            "--command",
            moved.to_str().unwrap(),
        ],
        None,
    );
    desk.submit("two\n", Some("session-a"));
    let command = desk.settings_json()["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let reason = shell_hook(&command, Some(&desk.db)).expect("held");
    // The reason names the same executable, so the agent can run it as given.
    assert!(
        reason.contains(&format!("`'{}' feedback 1 --wait 90`", moved.display())),
        "{reason}"
    );
}

#[cfg(unix)]
#[test]
fn a_database_named_by_setup_is_passed_to_the_stop_hook() {
    // App setup always names its database, as its instruction files do.
    let desk = Desk::new();
    desk.submit("two\n", Some("session-a"));
    let cli = env!("CARGO_BIN_EXE_review-desk");
    let db = desk.db.to_str().unwrap();
    let [(start_event, start), (stop_event, stop)] =
        review_desk::init::approval_hooks(cli, Some(db));
    assert_eq!((start_event, stop_event), ("SessionStart", "Stop"));
    assert_eq!(start, format!("'{cli}' hook session-start"));
    assert_eq!(stop, format!("'{cli}' hook stop --db '{db}'"));
    // Nothing inherited: the hook reads the named database and tells the agent
    // to name it too.
    let reason = shell_hook(&stop, None).expect("held");
    assert!(
        reason.contains(&format!(
            "`REVIEW_DESK_DB='{db}' '{cli}' feedback 1 --wait 90`"
        )),
        "{reason}"
    );

    // Setup from the CLI later replaces that hook instead of adding another.
    fs::create_dir_all(&desk.settings).unwrap();
    let settings =
        json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": stop }] }] } });
    fs::write(desk.settings.join("settings.json"), settings.to_string()).unwrap();
    desk.run(&["init", "--agent", "claude", "--require-approval"], None);
    assert_eq!(
        desk.settings_json()["hooks"]["Stop"],
        json!([{ "hooks": [{ "type": "command", "command": "review-desk hook stop", "timeout": 30 }] }])
    );
}

/// Run an installed hook command the way Claude Code does, through a shell
/// with the input on stdin. Returns the block reason, if any.
#[cfg(unix)]
fn shell_hook(command: &str, database: Option<&Path>) -> Option<String> {
    let mut shell = Command::new("/bin/sh");
    shell
        .args(["-c", command])
        .env_remove("REVIEW_DESK_DB")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(database) = database {
        shell.env("REVIEW_DESK_DB", database);
    }
    let mut child = shell.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"session_id":"session-a"}"#)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    let block: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(block["decision"], "block");
    Some(block["reason"].as_str().unwrap().to_owned())
}

#[cfg(unix)]
#[test]
fn init_combines_the_permission_rule_and_hooks_and_refuses_codex() {
    let desk = Desk::new();
    let output = desk.run(
        &[
            "init",
            "--agent",
            "claude",
            "--allow-claude",
            "--require-approval",
            "--json",
        ],
        None,
    );
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    let settings_steps = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["path"].as_str().unwrap().ends_with("settings.json"))
        .count();
    assert_eq!(settings_steps, 1);
    let settings = desk.settings_json();
    assert_eq!(settings["permissions"]["allow"][0], "Bash(review-desk:*)");
    assert!(settings["hooks"]["Stop"].is_array());

    let refused = desk
        .command(&["init", "--agent", "codex", "--require-approval"], None)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Claude Code hooks"));
}

#[cfg(windows)]
#[test]
fn windows_hook_installation_is_refused_without_writing_settings_or_instructions() {
    let desk = Desk::new();
    fs::create_dir_all(&desk.settings).unwrap();
    let settings = desk.settings.join("settings.json");
    let original =
        json!({"model": "opus", "permissions": {"allow": ["Bash(git status)"]}}).to_string();
    fs::write(&settings, &original).unwrap();
    for agent in ["claude", "both"] {
        let output = desk
            .command(&["init", "--agent", agent, "--require-approval"], None)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("not available on Windows"));
        assert_eq!(fs::read_to_string(&settings).unwrap(), original);
        assert!(!desk.repo.0.join("CLAUDE.md").exists());
        assert!(!desk.repo.0.join("AGENTS.md").exists());
        assert!(!desk.db.exists());
    }
}

#[test]
fn version_one_databases_are_upgraded_and_then_record_sessions() {
    use review_desk::{
        snapshot,
        store::{NewComment, NewReview, Side, Store},
    };
    let desk = Desk::new();
    // The frozen version 1 schema, as Review Desk 0.5 and earlier leave it.
    let mut old = Store::open_with(&desk.db, &[]).unwrap();
    desk.repo.write("app.txt", "two\n");
    let base = snapshot::resolve_base(&desk.repo.0, None).unwrap();
    let captured = snapshot::capture(&desk.repo.0, &base).unwrap();
    old.create_review(
        &NewReview {
            title: "Existing review",
            request: Some("Preserve my review"),
            look_for: &[],
            agent: None,
            summary: Some("First round"),
            session: None,
        },
        &captured,
    )
    .unwrap();
    old.add_comment(
        1,
        1,
        &NewComment {
            path: Some("app.txt"),
            line: Some((1, Side::New)),
            end_line: None,
            body: "Existing private note",
        },
    )
    .unwrap();
    let mut original = serde_json::to_value(old.round(1, None).unwrap()).unwrap();
    // The upgraded database is read after the repository has moved to the
    // next round, so the live working-tree identity is expected to differ.
    original["current_snapshot_digest"] = serde_json::Value::Null;
    drop(old);
    let version = |db: &Path| -> i64 {
        rusqlite::Connection::open(db)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(version(&desk.db), 1);
    desk.resubmit("1", "three\n", Some("session-a"));
    assert_eq!(version(&desk.db), review_desk::store::SCHEMA_VERSION);
    assert!(desk.stop("session-a").is_some());
    let upgraded = Store::open(&desk.db).unwrap();
    let mut upgraded_round = serde_json::to_value(upgraded.round(1, Some(1)).unwrap()).unwrap();
    upgraded_round["current_snapshot_digest"] = serde_json::Value::Null;
    assert_eq!(upgraded_round, original);
    let backup = desk.db.with_file_name("reviews.db.v1.backup");
    assert_eq!(version(&backup), 1);
    let backup = Store::open_with(&backup, &[]).unwrap();
    let mut backup_round = serde_json::to_value(backup.round(1, None).unwrap()).unwrap();
    backup_round["current_snapshot_digest"] = serde_json::Value::Null;
    assert_eq!(backup_round, original);
}
