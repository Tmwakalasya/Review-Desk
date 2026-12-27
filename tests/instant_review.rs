mod common;

use common::Repository;
use review_desk::instant::{Action, Options, capture_or_reuse};
use review_desk::store::{Status, Store, Verdict};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

struct Desk {
    db: PathBuf,
    cwd: PathBuf,
}

impl Desk {
    fn new(repo: &Repository) -> Self {
        Self {
            db: repo.0.join(".git/instant-review-test.db"),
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

struct SpawnedServer {
    child: Child,
    lines: Vec<String>,
    port: u16,
    token: String,
}

impl Drop for SpawnedServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_review_server(cwd: &Path, db: &Path, args: &[&str]) -> SpawnedServer {
    let mut child = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(args)
        .current_dir(cwd)
        .env("REVIEW_DESK_DB", db)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn review-desk");

    let stdout = child.stdout.take().expect("piped stdout");
    let mut reader = BufReader::new(stdout);
    let mut lines = Vec::new();
    let mut auth_url = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read stdout line");
        if n == 0 {
            let status = child.wait().expect("wait exited child");
            let mut stderr = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut stderr);
            }
            panic!(
                "review-desk {args:?} exited early ({status}).\nstdout:\n{}\nstderr:\n{stderr}",
                lines.join("")
            );
        }
        if let Some(url) = line.trim().strip_prefix("Open: ") {
            auth_url = Some(url.to_owned());
        }
        let done = line.trim() == "Press Ctrl-C to stop.";
        lines.push(line);
        if done {
            break;
        }
    }

    let url = auth_url.expect("expected Open: <url> in stdout");
    let after_scheme = url
        .strip_prefix("http://127.0.0.1:")
        .expect("localhost url");
    let (port_str, rest) = after_scheme.split_once("/auth?token=").expect("auth path");
    let port: u16 = port_str.parse().expect("numeric port");
    let token = rest.to_owned();

    SpawnedServer {
        child,
        lines,
        port,
        token,
    }
}

struct RawResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl RawResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("valid JSON response")
    }
}

fn send_http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> RawResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to local server");
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    if !body.is_empty() {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    req.push_str(body);
    stream.write_all(req.as_bytes()).expect("write request");
    stream.flush().expect("flush request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body_part) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response should have header/body separator");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");
    let parsed_headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect();
    RawResponse {
        status,
        headers: parsed_headers,
        body: body_part.to_owned(),
    }
}

#[test]
fn bare_invocation_prints_help_with_quick_start_in_dirty_repo_and_outside_git() {
    let repo = Repository::new_named("bare-help");
    repo.write("app.rs", "fn main() {}\n");
    repo.commit();
    repo.write("app.rs", "fn main() { println!(\"hi\"); }\n");
    let desk = Desk::new(&repo);

    let in_repo = desk.ok(&[]);
    assert!(
        in_repo.contains(
            "Quick start: run `review-desk review` in any Git repo to review your changes in the browser immediately."
        ),
        "{in_repo}"
    );
    assert!(in_repo.contains("review [PATH]"), "{in_repo}");
    assert!(in_repo.contains("alias: open"), "{in_repo}");
    assert!(
        in_repo.contains("prompt ID [--round N] [--copy]"),
        "{in_repo}"
    );
    // Bare invocation must remain non-mutating and exit cleanly.
    assert!(!desk.db.exists());

    let outside = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .current_dir(std::env::temp_dir())
        .env("REVIEW_DESK_DB", &desk.db)
        .output()
        .unwrap();
    assert!(outside.status.success());
    let outside_text = String::from_utf8(outside.stdout).unwrap();
    assert_eq!(outside_text, in_repo);
}

#[test]
fn instant_review_smart_titles_reuse_append_and_agent_isolation() {
    let repo = Repository::new_named("checkout-api");
    let repo_name = repo.0.file_name().unwrap().to_str().unwrap().to_owned();
    fs::create_dir_all(repo.0.join("src")).unwrap();
    repo.write("src/auth.rs", "pub fn ok() -> bool { false }\n");
    repo.commit();
    repo.write("src/auth.rs", "pub fn ok() -> bool { true }\n");

    let db = repo.0.join(".git/instant-core.db");
    let mut store = Store::open(&db).unwrap();

    // 1. On main with 1 changed file -> repo name + file summary.
    let first = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(first.action, Action::Created);
    assert_eq!(first.id, 1);
    assert_eq!(first.round, 1);
    assert_eq!(first.files, 1);
    assert_eq!(first.title, format!("{repo_name}: src/auth.rs"));

    // 2. Identical working tree -> reuses existing review without creating a round or duplicate review.
    let second = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(second.action, Action::Reused);
    assert_eq!(second.id, 1);
    assert_eq!(second.round, 1);
    assert_eq!(store.list(true).unwrap().len(), 1);
    assert_eq!(store.review(1).unwrap().rounds.len(), 1);

    // 3. New edits in working tree -> appends round 2 to the open local review.
    repo.write(
        "src/auth.rs",
        "pub fn ok() -> bool { true }\npub fn check() -> u8 { 1 }\n",
    );
    let third = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(third.action, Action::Updated);
    assert_eq!(third.id, 1);
    assert_eq!(third.round, 2);
    assert_eq!(store.list(true).unwrap().len(), 1);
    assert_eq!(store.review(1).unwrap().rounds.len(), 2);

    // 4. Unchanged after round 2 -> reuses round 2.
    let fourth = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(fourth.action, Action::Reused);
    assert_eq!(fourth.id, 1);
    assert_eq!(fourth.round, 2);

    // 5. Explicit different --title creates a distinct review without mutating #1.
    let named = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: Some("Security pass"),
        },
    )
    .unwrap();
    assert_eq!(named.action, Action::Created);
    assert_eq!(named.id, 2);
    assert_eq!(named.title, "Security pass");

    // Passing the same --title again reuses #2.
    let named_again = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: Some("Security pass"),
        },
    )
    .unwrap();
    assert_eq!(named_again.action, Action::Reused);
    assert_eq!(named_again.id, 2);

    // 6. Approving/closing existing open local reviews causes next capture to start fresh.
    store.set_verdict(1, 2, Verdict::Approved, None).unwrap();
    store.close(2).unwrap();

    // Switch to a feature branch -> smart title derives from branch name.
    repo.git(&["checkout", "--quiet", "-b", "feat/auth-flow"]);
    let branch_review = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(branch_review.action, Action::Created);
    assert_eq!(branch_review.id, 3);
    assert_eq!(branch_review.title, "Review feat/auth-flow");
    store.close(3).unwrap();

    // 7. Detached HEAD -> repo name + changed file summary.
    repo.git(&["checkout", "--quiet", "--detach"]);
    repo.write("src/extra.rs", "pub const X: i32 = 1;\n");
    let detached = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(detached.action, Action::Created);
    assert_eq!(
        detached.title,
        format!("{repo_name}: src/auth.rs, src/extra.rs")
    );
    store.close(detached.id).unwrap();

    // 8. An open agent-submitted review (agent != "local") is never hijacked by instant review.
    let desk = Desk {
        db: db.clone(),
        cwd: repo.0.clone(),
    };
    desk.ok(&["submit", "--title", "Agent PR", "--agent", "claude"]);
    let agent_review = store
        .list(false)
        .unwrap()
        .into_iter()
        .find(|r| r.title == "Agent PR")
        .unwrap();
    let local_next = capture_or_reuse(
        &mut store,
        &Options {
            path: &repo.0,
            base: None,
            title: None,
        },
    )
    .unwrap();
    assert_eq!(local_next.action, Action::Created);
    assert_ne!(local_next.id, agent_review.id);
    assert_eq!(store.review(agent_review.id).unwrap().rounds.len(), 1);
}

#[test]
fn cli_review_and_open_launch_pre_focused_ui_reuse_append_and_support_base() {
    let repo = Repository::new_named("cli-instant");
    repo.write("app.ts", "export const v = 1;\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "-b", "feat/instant-cli"]);
    repo.write("app.ts", "export const v = 2;\n");

    let db = repo.0.join(".git/cli-instant.db");

    // 1. `review-desk review --no-open` captures cwd, prints URL, and pre-focuses review #1.
    {
        let srv = spawn_review_server(
            &repo.0,
            &db,
            &[
                "review",
                "--no-open",
                "--port",
                "0",
                "--db",
                db.to_str().unwrap(),
            ],
        );
        let banner = srv.lines.join("");
        assert!(
            banner.contains("Captured review #1 (Review feat/instant-cli · 1 file)"),
            "{banner}"
        );
        assert!(
            banner.contains("Export comments anytime: review-desk prompt 1 --copy"),
            "{banner}"
        );

        // /auth redirects straight to /#review=1 with session cookie.
        let auth = send_http(
            srv.port,
            "GET",
            &format!("/auth?token={}", srv.token),
            &[],
            "",
        );
        assert_eq!(auth.status, 303);
        assert_eq!(auth.header("location"), Some("/#review=1"));
        let cookie = auth
            .header("set-cookie")
            .expect("Set-Cookie")
            .split(';')
            .next()
            .unwrap()
            .to_owned();

        // /api/ui_context exposes initial_review_id == 1 for direct auto-selection.
        let ctx = send_http(
            srv.port,
            "POST",
            "/api/ui_context",
            &[("Cookie", &cookie), ("Content-Type", "application/json")],
            "{}",
        );
        assert_eq!(ctx.status, 200);
        assert_eq!(ctx.json()["ok"]["initial_review_id"], json!(1));
        assert_eq!(
            ctx.json()["ok"]["default_repo"],
            json!(
                review_desk::snapshot::repository_root(&repo.0)
                    .unwrap()
                    .display()
                    .to_string()
            )
        );
    }

    // 2. `review-desk open <PATH> --no-open` reuses the unchanged open review.
    {
        let srv = spawn_review_server(
            std::env::temp_dir().as_path(),
            &db,
            &[
                "open",
                repo.0.to_str().unwrap(),
                "--no-open",
                "--port",
                "0",
                "--db",
                db.to_str().unwrap(),
            ],
        );
        let banner = srv.lines.join("");
        assert!(
            banner.contains(
                "Opening existing review #1 (Review feat/instant-cli · round 1 · 1 file, unchanged)"
            ),
            "{banner}"
        );
        let store = Store::open(&db).unwrap();
        assert_eq!(store.list(true).unwrap().len(), 1);
        assert_eq!(store.review(1).unwrap().rounds.len(), 1);
    }

    // 3. After editing the working tree, `review-desk open` appends round 2.
    repo.write(
        "app.ts",
        "export const v = 3;\nexport const ready = true;\n",
    );
    {
        let srv = spawn_review_server(
            &repo.0,
            &db,
            &[
                "open",
                "--no-open",
                "--port",
                "0",
                "--db",
                db.to_str().unwrap(),
            ],
        );
        let banner = srv.lines.join("");
        assert!(
            banner.contains("Updated review #1 (Review feat/instant-cli · round 2 · 1 file)"),
            "{banner}"
        );
        let store = Store::open(&db).unwrap();
        assert_eq!(store.review(1).unwrap().rounds.len(), 2);
    }

    // 4. Commit changes: review without --base explains how to pass --base; with --base main succeeds.
    repo.commit();
    let desk = Desk {
        db: db.clone(),
        cwd: repo.0.clone(),
    };
    let clean_err = desk.fails(&["review", "--no-open", "--db", db.to_str().unwrap()]);
    assert!(clean_err.contains("Nothing to review"), "{clean_err}");
    assert!(clean_err.contains("--base"), "{clean_err}");

    {
        let srv = spawn_review_server(
            &repo.0,
            &db,
            &[
                "review",
                "--base",
                "main",
                "--title",
                "Committed branch diff",
                "--no-open",
                "--port",
                "0",
                "--db",
                db.to_str().unwrap(),
            ],
        );
        let banner = srv.lines.join("");
        assert!(
            banner.contains("Captured review #2 (Committed branch diff · 1 file)"),
            "{banner}"
        );
        let auth = send_http(
            srv.port,
            "GET",
            &format!("/auth?token={}", srv.token),
            &[],
            "",
        );
        assert_eq!(auth.status, 303);
        assert_eq!(auth.header("location"), Some("/#review=2"));
    }

    // 5. Running outside any Git repository fails with a clear error.
    let non_git = std::env::temp_dir().join(format!("review-desk-nongit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&non_git);
    fs::create_dir(&non_git).unwrap();
    let err = desk.fails(&["review", non_git.to_str().unwrap(), "--no-open"]);
    let _ = fs::remove_dir_all(&non_git);
    assert!(err.contains("not inside a Git repository"), "{err}");
}

#[test]
fn cli_prompt_exports_all_comment_kinds_before_and_after_decision_and_supports_round() {
    let repo = Repository::new_named("prompt-export");
    fs::create_dir_all(repo.0.join("src")).unwrap();
    repo.write("src/a.rs", "old 1\nold 2\nold 3\nold 4\nold 5\n");
    repo.write("src/b.rs", "let banner = \"~~~\";\nlet count = 1;\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "-b", "feat/prompt-test"]);

    repo.write(
        "src/a.rs",
        "fn header() {}\nlet limit = 10;\nlet page = 1;\nlet offset = page * limit;\nreturn offset;\nlet done = true;\n",
    );
    repo.write(
        "src/b.rs",
        "let banner = \"~~~\";\nlet count = 2;\nlet end = 3;\n",
    );

    let desk = Desk::new(&repo);
    desk.ok(&[
        "submit",
        "--title",
        "Fix pagination math",
        "--request",
        "Make page 1 start at offset 0",
    ]);

    // Add comments deliberately out of file/line order to verify file-grouped ordering.
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "src/b.rs",
        "--line",
        "2",
        "Prefer a named constant here.",
    ]);
    desk.ok(&["comment", "1", "Add a regression test for page 1."]);
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "src/a.rs",
        "--line",
        "4",
        "--end-line",
        "5",
        "Compute zero-based offset:\n```suggestion\nlet offset = (page - 1) * limit;\nreturn offset;\n```",
    ]);
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "src/a.rs",
        "--line",
        "2",
        "Validate limit > 0.",
    ]);
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "src/a.rs",
        "--old-line",
        "1",
        "--end-line",
        "2",
        "Did anything rely on old 1-2?",
    ]);
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "src/a.rs",
        "Check module visibility.",
    ]);

    // Before clicking Request changes: `feedback` stays waiting (exit 4) and hides comments.
    let fb_before = desk.run(&["feedback", "1"]);
    assert_eq!(fb_before.status.code(), Some(4));
    assert!(!String::from_utf8_lossy(&fb_before.stdout).contains("Validate limit > 0."));

    // `prompt` immediately exports all comments cleanly before any verdict!
    let before_prompt = desk.ok(&["prompt", "1"]);
    let store = Store::open(&desk.db).unwrap();
    let review = store.review(1).unwrap();
    assert_eq!(review.status, Status::NeedsReview);
    let base_short = &review.rounds[0].base[..7];

    for expected in [
        "# Review #1 · Fix pagination math",
        &format!("Repository: {}", review.repo_root),
        "Branch: feat/prompt-test",
        &format!("Base: {base_short} (round 1)"),
        "Original request: Make page 1 start at offset 0",
        "## 1. General",
        "Add a regression test for page 1.",
        "## 2. src/a.rs (whole file)",
        "Check module visibility.",
        "## 3. src/a.rs, lines 1-2 of the base version",
        "> 1 | old 1",
        "> 2 | old 2",
        "Did anything rely on old 1-2?",
        "## 4. src/a.rs:2",
        "> 2 | let limit = 10;",
        "Validate limit > 0.",
        "## 5. src/a.rs:4-5",
        "> 4 | let offset = page * limit;",
        "> 5 | return offset;",
        "```suggestion\nlet offset = (page - 1) * limit;\nreturn offset;\n```",
        "## 6. src/b.rs:2",
        // src/b.rs contains `~~~`, so fence dynamically widens to `~~~~`.
        "~~~~\n  1 | let banner = \"~~~\";\n> 2 | let count = 2;\n  3 | let end = 3;\n~~~~",
        "Prefer a named constant here.",
        "Note: fenced `suggestion` blocks contain concrete replacement code for the referenced lines.",
        "Please address each item above carefully and keep unrelated code unchanged.",
    ] {
        assert!(
            before_prompt.contains(expected),
            "missing {expected:?} in:\n{before_prompt}"
        );
    }

    // Verify file-grouped ordering: General -> src/a.rs (whole, 1-2, 2, 4-5) -> src/b.rs:2.
    let idx_general = before_prompt.find("## 1. General").unwrap();
    let idx_a_whole = before_prompt.find("## 2. src/a.rs (whole file)").unwrap();
    let idx_a_base = before_prompt
        .find("## 3. src/a.rs, lines 1-2 of the base version")
        .unwrap();
    let idx_a_line2 = before_prompt.find("## 4. src/a.rs:2").unwrap();
    let idx_a_range = before_prompt.find("## 5. src/a.rs:4-5").unwrap();
    let idx_b_line2 = before_prompt.find("## 6. src/b.rs:2").unwrap();
    assert!(idx_general < idx_a_whole);
    assert!(idx_a_whole < idx_a_base);
    assert!(idx_a_base < idx_a_line2);
    assert!(idx_a_line2 < idx_a_range);
    assert!(idx_a_range < idx_b_line2);

    // After requesting changes, `prompt` continues to work identically and `feedback` keeps exit 3.
    desk.ok(&["request-changes", "1"]);
    let after_prompt = desk.ok(&["prompt", "1"]);
    assert_eq!(after_prompt, before_prompt);
    let fb_after = desk.run(&["feedback", "1"]);
    assert_eq!(fb_after.status.code(), Some(3));

    // Round 2 with no comments: default `prompt 1` reads round 2; `--round 1` reads round 1.
    repo.write(
        "src/a.rs",
        "fn header() {}\nlet limit = 10;\nlet page = 1;\nlet offset = (page - 1) * limit;\nreturn offset;\nlet done = true;\n",
    );
    desk.ok(&["submit", "--review", "1", "--summary", "Fixed offset"]);
    let round2_prompt = desk.ok(&["prompt", "1"]);
    assert!(round2_prompt.contains("(round 2)"), "{round2_prompt}");
    assert!(
        round2_prompt.contains("No comments on this round."),
        "{round2_prompt}"
    );
    let round1_again = desk.ok(&["prompt", "1", "--round", "1"]);
    assert_eq!(round1_again, before_prompt);

    // Clean error handling.
    assert!(
        desk.fails(&["prompt", "999"])
            .contains("Review #999 does not exist")
    );
    assert!(
        desk.fails(&["prompt", "1", "--round", "99"])
            .contains("Review #1 has no round 99")
    );
    assert!(
        desk.fails(&["prompt", "nope"])
            .contains("Expected a review number")
    );
    assert!(
        desk.fails(&["prompt", "1", "--round", "abc"])
            .contains("--round expects a number")
    );
}

#[test]
fn cli_prompt_copy_reports_missing_clipboard_and_copies_when_available() {
    let repo = Repository::new_named("prompt-copy");
    repo.write("main.rs", "fn main() {}\n");
    repo.commit();
    repo.write("main.rs", "fn main() { let x = 1; }\n");
    let desk = Desk::new(&repo);
    desk.ok(&["submit", "--title", "Copy test"]);
    desk.ok(&[
        "comment",
        "1",
        "--file",
        "main.rs",
        "--line",
        "1",
        "Drop unused binding.",
    ]);

    // 1. On Unix, missing clipboard utilities on PATH fail cleanly with a helpful error and empty
    //    stdout. (On Windows, `clip.exe` lives in System32 and is resolved even with an empty PATH.)
    #[cfg(unix)]
    {
        let empty_bin = repo.0.join(".git/empty-bin");
        fs::create_dir(&empty_bin).unwrap();
        let missing = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["prompt", "1", "--copy"])
            .current_dir(&desk.cwd)
            .env("REVIEW_DESK_DB", &desk.db)
            .env("PATH", &empty_bin)
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(!missing.status.success());
        assert!(missing.stdout.is_empty());
        let missing_err = String::from_utf8_lossy(&missing.stderr);
        assert!(
            missing_err.contains("no clipboard utility found"),
            "{missing_err}"
        );
    }

    // 2. On Unix, a mock clipboard binary captures exact prompt text and confirms on stderr.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mock_bin = repo.0.join(".git/mock-bin");
        fs::create_dir(&mock_bin).unwrap();
        let captured_file = repo.0.join(".git/clipboard-out.txt");
        let tool_name = if cfg!(target_os = "macos") {
            "pbcopy"
        } else {
            "xclip"
        };
        let script_path = mock_bin.join(tool_name);
        fs::write(
            &script_path,
            format!("#!/bin/sh\ncat > '{}'\n", captured_file.display()),
        )
        .unwrap();
        let mut perms = fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script_path, perms).unwrap();

        let copied = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["prompt", "1", "--copy"])
            .current_dir(&desk.cwd)
            .env("REVIEW_DESK_DB", &desk.db)
            .env("PATH", format!("{}:/bin:/usr/bin", mock_bin.display()))
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(
            copied.status.success(),
            "prompt --copy failed: {}",
            String::from_utf8_lossy(&copied.stderr)
        );
        let stdout = String::from_utf8(copied.stdout).unwrap();
        let stderr = String::from_utf8(copied.stderr).unwrap();
        assert!(
            stderr.contains("Copied review #1 prompt (1 comment) to clipboard."),
            "{stderr}"
        );
        assert_eq!(fs::read_to_string(&captured_file).unwrap(), stdout);

        // Add a second comment and verify pluralization.
        desk.ok(&["comment", "1", "Also check formatting."]);
        let copied_two = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["prompt", "1", "--copy"])
            .current_dir(&desk.cwd)
            .env("REVIEW_DESK_DB", &desk.db)
            .env("PATH", format!("{}:/bin:/usr/bin", mock_bin.display()))
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(copied_two.status.success());
        let stderr_two = String::from_utf8(copied_two.stderr).unwrap();
        assert!(
            stderr_two.contains("Copied review #1 prompt (2 comments) to clipboard."),
            "{stderr_two}"
        );
    }

    // 3. On Windows, `clip.exe` is built into System32, so verify `--copy` succeeds end-to-end
    //    and reports the clipboard confirmation on stderr.
    #[cfg(windows)]
    {
        let copied = desk.run(&["prompt", "1", "--copy"]);
        assert!(
            copied.status.success(),
            "prompt --copy failed: {}",
            String::from_utf8_lossy(&copied.stderr)
        );
        let stdout = String::from_utf8(copied.stdout).unwrap();
        let stderr = String::from_utf8(copied.stderr).unwrap();
        assert!(stdout.contains("Drop unused binding."), "{stdout}");
        assert!(
            stderr.contains("Copied review #1 prompt (1 comment) to clipboard."),
            "{stderr}"
        );

        // Add a second comment and verify pluralization.
        desk.ok(&["comment", "1", "Also check formatting."]);
        let copied_two = desk.run(&["prompt", "1", "--copy"]);
        assert!(
            copied_two.status.success(),
            "prompt --copy failed: {}",
            String::from_utf8_lossy(&copied_two.stderr)
        );
        let stderr_two = String::from_utf8(copied_two.stderr).unwrap();
        assert!(
            stderr_two.contains("Copied review #1 prompt (2 comments) to clipboard."),
            "{stderr_two}"
        );
    }
}
