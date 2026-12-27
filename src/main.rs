use review_desk::store::{
    NewComment, NewReview, Review, Side, Status, Store, Verdict, default_path, now,
};
use review_desk::{
    AGENT_GUIDE, Result, feedback, git, hook, instant, interdiff, mcp, report, snapshot, web_server,
};
use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const HELP: &str = "\
Review Desk: review the work coding agents hand you, and send feedback back.

Quick start: run `review-desk review` in any Git repo to review your changes in the browser immediately.

For agents
  submit --title TEXT [--request TEXT] [--look-for TEXT]... [--summary TEXT]
         [--agent NAME] [--base REV] [--repo PATH]
                               Submit the working copy as a new review
  submit --review ID [--summary TEXT] [--base REV]
                               Submit the next round of an existing review
  feedback ID [--wait SECONDS] [--json]
                               The reviewer's decision. Exit status: 0 approved,
                               3 changes requested, 4 still waiting, 5 closed
  guide                        How an agent should use Review Desk

For reviewers
  review [PATH] [--base REV] [--title TEXT] [--port N] [--no-open] [--db PATH]
                               Capture local changes and open them in the browser (alias: open)
  prompt ID [--round N] [--copy]
                               Export comments as an agent-ready Markdown prompt (--copy for clipboard)
  ui [--port N] [--no-open] [--repo PATH] [--base REV] [--db PATH]
                               Open the local browser UI on 127.0.0.1
  list [--all]                 Open reviews (--all includes approved and closed)
  show ID [--round N] [--diff] A review, its files and comments
  interdiff ID [--round N]     What changed since the previous round
  comment ID [--round N] [--file PATH [--line N | --old-line N] [--end-line M]] TEXT
                               Comment on the round you read
  request-changes ID [--round N] [NOTE]
                               Send the comments back to the agent
  approve ID [--round N] [NOTE]
                               Accept the round you read
  close ID                     Stop a review without approving it

For local metrics (off by default)
  metrics status               Show local metrics state and event count
  metrics enable|disable       Change opt-in collection
  metrics delete               Delete all local metrics and disable collection

Data lifecycle (reviewer-only)
  export ID [--output FILE]    Export one review as versioned JSON
  evidence import-github ID [--round N] --digest HEX [--input FILE]
                               Import a GitHub Actions workflow run JSON bound
                               to the round's exact commit SHA and snapshot digest
  check-approval ID --sha HEX [--round N] [--repo PATH] [--require-green-ci] [--json]
                               Fail-closed exact-SHA approval verifier
                               (exit 0 approved, 2 mismatch/stale/CI, 3 unapproved/closed)

Other
  init [--repo PATH] [--agent auto|claude|codex|cursor|opencode|gemini|both|all]
       [--preview] [--json] [--command PATH] [--allow-claude]
       [--require-approval] [--mcp] [--remove-mcp]
                               Set up agent instructions (default: --agent auto;
                               permissions are opt-in). --require-approval adds
                               Claude Code hooks that keep a session from
                               finishing until its review is approved
  hook session-start | hook stop [--db PATH]
                               Run by those Claude Code hooks (reads stdin)
  mcp --repo-root PATH [--repo-root PATH] [--db PATH] [--timeout-ms N]
                               Run the agent-only MCP stdio server
  report REPO [--output FILE]  Write a standalone HTML page of a working copy
  db                           Print the database path

Diffs compare a base commit (HEAD when the review starts) with the working tree,
including untracked files. Once a review has several rounds, reviewer commands
need --round, so a decision can never land on a round you haven't read.
Review Desk never commits, stages, or runs project code. Data: REVIEW_DESK_DB, or {DATA_PATH}
";

fn help() -> String {
    HELP.replace("{DATA_PATH}", data_path_hint())
}

#[cfg(target_os = "macos")]
fn data_path_hint() -> &'static str {
    "~/Library/Application Support/Review Desk/reviews.db"
}

#[cfg(target_os = "windows")]
fn data_path_hint() -> &'static str {
    "%LOCALAPPDATA%\\Review Desk\\reviews.db"
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn data_path_hint() -> &'static str {
    "$XDG_DATA_HOME/review-desk/reviews.db (or ~/.local/share/review-desk/reviews.db)"
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(i32::from(code)),
        Err(error) => {
            eprintln!("review-desk: {error}");
            std::process::exit(1);
        }
    }
}

/// Runs one command and returns its exit status.
fn run() -> Result<u8> {
    let args = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("Argument is not UTF-8: {}", arg.to_string_lossy()))
        })
        .collect::<std::result::Result<Vec<String>, String>>()?;
    let Some((command, rest)) = args.split_first() else {
        print!("{}", help());
        return Ok(0);
    };
    if rest
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "-h" || arg == "--help")
    {
        print!("{}", help());
        return Ok(0);
    }
    let result = (|| -> Result<u8> {
        match command.as_str() {
            "-h" | "--help" | "help" => print!("{}", help()),
            "-V" | "--version" => println!("review-desk {}", env!("CARGO_PKG_VERSION")),
            "guide" => print!("{AGENT_GUIDE}"),
            "init" => setup(&Args::parse(
                rest,
                &["--repo", "--agent", "--command"],
                &[
                    "--preview",
                    "--json",
                    "--allow-claude",
                    "--require-approval",
                    "--mcp",
                    "--remove-mcp",
                ],
            )?)?,
            "hook" => run_hook(rest)?,
            "mcp" => run_mcp(&Args::parse(
                rest,
                &["--repo-root", "--db", "--timeout-ms"],
                &[],
            )?)?,
            "db" => println!("{}", default_path()?.display()),
            "metrics" => metrics(&Args::parse(rest, &[], &[])?)?,
            "submit" => submit(&Args::parse(
                rest,
                &[
                    "--title",
                    "--request",
                    "--look-for",
                    "--summary",
                    "--agent",
                    "--base",
                    "--repo",
                    "--review",
                ],
                &[],
            )?)?,
            "feedback" => return feedback(&Args::parse(rest, &["--wait"], &["--json"])?),
            "review" | "open" => run_review(&Args::parse(
                rest,
                &["--base", "--title", "--port", "--db"],
                &["--no-open"],
            )?)?,
            "prompt" => run_prompt(&Args::parse(rest, &["--round", "--db"], &["--copy"])?)?,
            "ui" => run_ui(&Args::parse(
                rest,
                &["--port", "--repo", "--base", "--db"],
                &["--no-open"],
            )?)?,
            "list" => list(&Args::parse(rest, &[], &["--all"])?)?,
            "show" => show(&Args::parse(rest, &["--round"], &["--diff"])?)?,
            "interdiff" => show_interdiff(&Args::parse(rest, &["--round"], &[])?)?,
            "comment" => comment(&Args::parse(
                rest,
                &["--round", "--file", "--line", "--old-line", "--end-line"],
                &[],
            )?)?,
            "request-changes" => decide(
                &Args::parse(rest, &["--round"], &[])?,
                Verdict::ChangesRequested,
            )?,
            "approve" => decide(&Args::parse(rest, &["--round"], &[])?, Verdict::Approved)?,
            "close" => close(&Args::parse(rest, &[], &[])?)?,
            "export" => export_review(&Args::parse(rest, &["--output", "-o"], &[])?)?,
            "evidence" => import_evidence(&Args::parse(
                rest,
                &["--round", "--digest", "--input", "-i"],
                &[],
            )?)?,
            "check-approval" => {
                return check_approval(&Args::parse(
                    rest,
                    &["--sha", "--round", "--repo"],
                    &["--require-green-ci", "--json"],
                )?);
            }
            "report" => write_report(&Args::parse(rest, &["--output", "-o"], &[])?)?,
            other => {
                return Err(format!(
                "Unknown command {other:?}. Run review-desk --help.\nTo write an HTML page of a working copy, run: review-desk report <repository>"
            )
            .into());
            }
        }
        Ok(0)
    })();
    if result.is_err() {
        record_metric_failure_best_effort(explicit_db_arg(rest));
    }
    result
}

fn metrics(args: &Args) -> Result<()> {
    if !args.values.is_empty() || !args.switches.is_empty() || args.positional.len() != 1 {
        return Err("Usage: review-desk metrics status|enable|disable|delete".into());
    }
    let mut store = review_desk::store::Store::open_default()?;
    match args.positional[0].as_str() {
        "status" => println!("{}", serde_json::to_string_pretty(&store.metrics_status()?)?),
        "enable" => {
            store.enable_metrics()?;
            println!("Local metrics enabled. Only metadata event counts are stored; no network upload is configured.");
        }
        "disable" => {
            store.disable_metrics()?;
            println!("Local metrics disabled. Existing metrics remain until `review-desk metrics delete`.");
        }
        "delete" => {
            store.delete_metrics()?;
            println!("Local metrics deleted and disabled.");
        }
        other => return Err(format!("Unknown metrics action {other:?}. Usage: review-desk metrics status|enable|disable|delete").into()),
    }
    Ok(())
}

fn explicit_db_arg(rest: &[String]) -> Option<&Path> {
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if arg == "--db" {
            return iter.next().map(Path::new);
        }
        if let Some(value) = arg.strip_prefix("--db=") {
            return Some(Path::new(value));
        }
    }
    None
}

fn record_metric_failure_best_effort(explicit_db: Option<&Path>) {
    let default;
    let path = match explicit_db {
        Some(path) => path,
        None => {
            let Ok(path) = default_path() else { return };
            default = path;
            default.as_path()
        }
    };
    if !path.exists() {
        return;
    }
    if let Ok(mut store) = Store::open(path) {
        let _ = store.record_metric_failure();
    }
}

/// Options and positional arguments for one subcommand.
struct Args {
    values: Vec<(&'static str, String)>,
    switches: Vec<&'static str>,
    positional: Vec<String>,
}

impl Args {
    fn parse(raw: &[String], valued: &[&'static str], switches: &[&'static str]) -> Result<Self> {
        let mut args = Args {
            values: Vec::new(),
            switches: Vec::new(),
            positional: Vec::new(),
        };
        let mut raw = raw.iter();
        let mut positional_only = false;
        while let Some(arg) = raw.next() {
            if positional_only || !arg.starts_with('-') || arg == "-" {
                args.positional.push(arg.clone());
                continue;
            }
            if arg == "--" {
                positional_only = true;
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value)),
                _ => (arg.as_str(), None),
            };
            if let Some(&flag) = valued.iter().find(|flag| **flag == name) {
                let value = match inline {
                    Some(value) => value.to_owned(),
                    None => raw
                        .next()
                        .ok_or_else(|| format!("{flag} needs a value"))?
                        .clone(),
                };
                args.values.push((flag, value));
            } else if let Some(&flag) = switches.iter().find(|flag| **flag == name)
                && inline.is_none()
            {
                args.switches.push(flag);
            } else {
                return Err(format!(
                    "Unknown option {arg}. Put -- before text that starts with a dash."
                )
                .into());
            }
        }
        Ok(args)
    }

    fn one(&self, flag: &str) -> Result<Option<&str>> {
        let mut found = self.many(flag).into_iter();
        let first = found.next();
        if found.next().is_some() {
            return Err(format!("{flag} was given more than once").into());
        }
        Ok(first)
    }

    fn many(&self, flag: &str) -> Vec<&str> {
        self.values
            .iter()
            .filter(|(name, _)| *name == flag)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    fn has(&self, flag: &str) -> bool {
        self.switches.contains(&flag) || self.values.iter().any(|(name, _)| *name == flag)
    }

    /// The leading review ID, then any remaining words joined as text.
    fn id_and_text(&self, usage: &str) -> Result<(i64, String)> {
        let (id, text) = self
            .positional
            .split_first()
            .ok_or_else(|| format!("Usage: review-desk {usage}"))?;
        Ok((review_id(id)?, text.join(" ")))
    }

    fn id_only(&self, usage: &str) -> Result<i64> {
        let (id, text) = self.id_and_text(usage)?;
        if !text.is_empty() {
            return Err(format!("Unexpected argument {text:?}. Usage: review-desk {usage}").into());
        }
        Ok(id)
    }
}

fn review_id(text: &str) -> Result<i64> {
    text.trim_start_matches('#')
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("Expected a review number like 12, got {text:?}").into())
}

fn number(flag: &str, text: Option<&str>) -> Result<Option<i64>> {
    text.map(|text| {
        text.parse::<i64>()
            .map_err(|_| format!("{flag} expects a number, got {text:?}").into())
    })
    .transpose()
}

fn short(id: &str) -> &str {
    id.get(..7).unwrap_or(id)
}

fn ago(timestamp: i64) -> String {
    let seconds = now().unwrap_or(timestamp).saturating_sub(timestamp).max(0);
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>()
}

fn submit(args: &Args) -> Result<()> {
    if let Some(extra) = args.positional.first() {
        return Err(format!(
            "Unexpected argument {extra:?}. Values need a flag, like --title \"…\"."
        )
        .into());
    }
    let summary = args.one("--summary")?;
    if let Some(id) = args.one("--review")? {
        let id = review_id(id)?;
        for flag in ["--title", "--request", "--look-for", "--agent", "--repo"] {
            if args.has(flag) {
                return Err(format!("{flag} applies only to a new review.").into());
            }
        }
        let review = Store::open_default()?.review(id)?;
        let root = PathBuf::from(&review.repo_root);
        let base = match args.one("--base")? {
            Some(base) => snapshot::resolve_base(&root, Some(base))?,
            None => review.latest()?.base.clone(),
        };
        let captured = capture(&root, &base)?;
        let round =
            Store::open_default()?.add_round(id, summary, session().as_deref(), &captured)?;
        println!(
            "Submitted round {round} of review #{id} · {} files.",
            captured.files.len()
        );
        println!(
            "Wait for feedback: review-desk feedback {id} --wait {}",
            feedback::SUGGESTED_WAIT
        );
        return Ok(());
    }
    let title = args
        .one("--title")?
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or("A new review needs --title. To add a round, pass --review ID.")?;
    let root = snapshot::repository_root(Path::new(args.one("--repo")?.unwrap_or(".")))?;
    let base = snapshot::resolve_base(&root, args.one("--base")?)?;
    let captured = capture(&root, &base)?;
    let look_for: Vec<String> = args
        .many("--look-for")
        .into_iter()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect();
    let id = Store::open_default()?.create_review(
        &NewReview {
            title,
            request: args.one("--request")?,
            look_for: &look_for,
            agent: args.one("--agent")?,
            summary,
            session: session().as_deref(),
        },
        &captured,
    )?;
    println!(
        "Submitted review #{id} · round 1 · {} files.",
        captured.files.len()
    );
    println!(
        "Wait for feedback: review-desk feedback {id} --wait {}",
        feedback::SUGGESTED_WAIT
    );
    Ok(())
}

/// The agent session submitting, from the SessionStart hook's export.
fn session() -> Option<String> {
    hook::session_from_env()
}

/// `review-desk hook session-start|stop`, run by Claude Code with JSON on
/// stdin. Always exits 0: a hook problem must never trap the agent or the
/// person, so errors are reported on stderr and the session goes on.
fn run_hook(rest: &[String]) -> Result<()> {
    use std::io::Read;
    let (event, database) = match rest {
        [event] if event == "session-start" || event == "stop" => (event.as_str(), None),
        [event, flag, database] if event == "stop" && flag == "--db" => {
            (event.as_str(), Some(database.as_str()))
        }
        _ => {
            return Err(
                "Usage: review-desk hook session-start | hook stop [--db PATH] (run by Claude Code)"
                    .into(),
            );
        }
    };
    let mut input = String::new();
    const MAX_INPUT: u64 = 1 << 20;
    if let Err(error) = std::io::stdin()
        .take(MAX_INPUT + 1)
        .read_to_string(&mut input)
    {
        eprintln!("review-desk hook {event}: cannot read input: {error}. Not holding the session.");
        return Ok(());
    }
    if input.len() as u64 > MAX_INPUT {
        eprintln!("review-desk hook {event}: input exceeds 1 MiB. Not holding the session.");
        return Ok(());
    }
    if event == "session-start" {
        let env_file = env::var_os("CLAUDE_ENV_FILE").map(PathBuf::from);
        if let Err(error) = hook::session_start(&input, env_file.as_deref()) {
            eprintln!("review-desk hook session-start: {error}");
        }
        return Ok(());
    }
    let path = database.map_or_else(default_path, |database| Ok(PathBuf::from(database)));
    let result = path.and_then(|path| hook::stop(&input, &path, &hook_command(database)));
    match result {
        Ok(Some(block)) => println!("{block}"),
        Ok(None) => {}
        Err(error) => eprintln!("review-desk hook stop: {error}. Not holding the session."),
    }
    Ok(())
}

fn run_mcp(args: &Args) -> Result<()> {
    if !args.positional.is_empty() {
        return Err("Usage: review-desk mcp --repo-root PATH [--repo-root PATH] [--db PATH] [--timeout-ms N]".into());
    }
    let roots = args
        .many("--repo-root")
        .into_iter()
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let database = args
        .one("--db")?
        .map(PathBuf::from)
        .unwrap_or(review_desk::store::default_path()?);
    let timeout = args
        .one("--timeout-ms")?
        .map(|value| {
            value
                .parse::<u64>()
                .map(Duration::from_millis)
                .map_err(|_| String::from("--timeout-ms expects a non-negative integer"))
        })
        .transpose()?
        .unwrap_or_else(mcp::Server::default_timeout);
    let mut server = mcp::Server::new(mcp::Config {
        database,
        allowed_roots: roots,
        timeout,
    })?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    server.serve(stdin.lock(), stdout.lock())
}

/// How the blocked agent should run review-desk: the executable this hook ran
/// as, and the database only when setup named one with `--db`. An inherited
/// `REVIEW_DESK_DB` already reaches the agent's shell, and repeating it would
/// stop the command matching permission rules such as `Bash(review-desk:*)`.
fn hook_command(database: Option<&str>) -> String {
    let invoked = env::args_os().next().map(PathBuf::from);
    let command = match invoked {
        Some(path) if path.components().count() > 1 => env::current_exe()
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned(),
        _ => "review-desk".to_owned(),
    };
    review_desk::init::shell_command(&command, database)
}

fn capture(root: &Path, base: &str) -> Result<snapshot::Snapshot> {
    let captured = snapshot::capture(root, base)?;
    if captured.files.is_empty() {
        return Err(format!(
            "Nothing to review: the working tree matches {}. If the work is committed, pass --base with the commit or branch you started from.",
            short(base)
        )
        .into());
    }
    Ok(captured)
}

fn feedback(args: &Args) -> Result<u8> {
    let id = args.id_only("feedback ID [--wait SECONDS] [--json]")?;
    let wait = number("--wait", args.one("--wait")?)?;
    let deadline = wait.map(|seconds| Instant::now() + Duration::from_secs(seconds.max(0) as u64));
    let store = Store::open_default()?;
    loop {
        let review = store.review(id)?;
        let waiting = review.status == Status::NeedsReview
            && deadline.is_some_and(|deadline| Instant::now() < deadline);
        if !waiting {
            let round = store.round(id, None)?;
            if args.has("--json") {
                println!("{}", feedback::json(&review, &round));
            } else {
                print!("{}", feedback::render(&review, &round));
            }
            return Ok(feedback::exit_code(review.status));
        }
        thread::sleep(Duration::from_secs(2));
    }
}

fn run_review(args: &Args) -> Result<()> {
    if args.positional.len() > 1 {
        return Err(
            "Usage: review-desk review [PATH] [--base REV] [--title TEXT] [--port N] [--no-open] [--db PATH]"
                .into(),
        );
    }
    let repo_path = args.positional.first().map_or(".", String::as_str);
    let port = parse_port(args.one("--port")?)?;
    let db = match args.one("--db")? {
        Some(path) => PathBuf::from(path),
        None => default_path()?,
    };
    let base = args.one("--base")?;
    let title = args.one("--title")?;
    let mut store = Store::open(&db)?;
    let result = instant::capture_or_reuse(
        &mut store,
        &instant::Options {
            path: Path::new(repo_path),
            base,
            title,
        },
    )?;
    drop(store);

    let file_word = if result.files == 1 { "file" } else { "files" };
    match result.action {
        instant::Action::Created => println!(
            "Captured review #{} ({} · {} {file_word}) from {}",
            result.id,
            result.title,
            result.files,
            result.root.display()
        ),
        instant::Action::Reused => println!(
            "Opening existing review #{} ({} · round {} · {} {file_word}, unchanged)",
            result.id, result.title, result.round, result.files
        ),
        instant::Action::Updated => println!(
            "Updated review #{} ({} · round {} · {} {file_word}) from {}",
            result.id,
            result.title,
            result.round,
            result.files,
            result.root.display()
        ),
    }

    let server = web_server::RunningServer::start(web_server::Config {
        db,
        port,
        default_repo: Some(result.root),
        default_base: base.map(str::to_owned),
        initial_review_id: Some(result.id),
    })?;
    let url = server.auth_url();
    println!("Review Desk UI listening on {}", server.base_url());
    println!("Open: {url}");
    println!(
        "Export comments anytime: review-desk prompt {} --copy",
        result.id
    );
    println!("Press Ctrl-C to stop.");
    let _ = std::io::stdout().flush();
    if !args.has("--no-open") {
        web_server::open_browser(&url);
    }
    server.wait();
    Ok(())
}

fn run_prompt(args: &Args) -> Result<()> {
    let id = args.id_only("prompt ID [--round N] [--copy]")?;
    let round_num = number("--round", args.one("--round")?)?;
    let db = match args.one("--db")? {
        Some(path) => PathBuf::from(path),
        None => default_path()?,
    };
    let store = Store::open(&db)?;
    let review = store.review(id)?;
    let round = store.round_stored(id, round_num)?;
    let rendered = feedback::prompt(&review, &round);
    if args.has("--copy") {
        copy_to_clipboard(&rendered)?;
        let count = round.comments.len();
        eprintln!(
            "Copied review #{id} prompt ({count} {}) to clipboard.",
            if count == 1 { "comment" } else { "comments" }
        );
    }
    print!("{rendered}");
    Ok(())
}

fn copy_to_clipboard(text: &str) -> Result<()> {
    use std::process::{Command, Stdio};

    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];

    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let wayland = env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = if wayland {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    } else {
        &[
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
            ("wl-copy", &[]),
        ]
    };

    let mut found_any = false;
    let mut last_error: Option<String> = None;

    for (program, args) in candidates {
        match Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                found_any = true;
                let write_res = if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(text.as_bytes())
                } else {
                    Ok(())
                };
                let wait_res = child.wait();
                match (write_res, wait_res) {
                    (Ok(()), Ok(status)) if status.success() => return Ok(()),
                    (Err(error), _) => last_error = Some(format!("{program}: {error}")),
                    (_, Ok(status)) => {
                        last_error = Some(format!("{program} exited with {status}"));
                    }
                    (_, Err(error)) => last_error = Some(format!("{program}: {error}")),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                found_any = true;
                last_error = Some(format!("{program}: {error}"));
            }
        }
    }

    let tried = candidates
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    if !found_any {
        return Err(format!(
            "Could not copy to clipboard: no clipboard utility found (tried {tried}). Pipe output instead, e.g. `review-desk prompt <id> | pbcopy`."
        )
        .into());
    }
    Err(format!(
        "Could not copy to clipboard (tried {tried}; {}). Pipe output directly if running without a display session.",
        last_error.unwrap_or_else(|| "command failed".to_owned())
    )
    .into())
}

fn parse_port(raw: Option<&str>) -> Result<u16> {
    match raw {
        Some(raw) => raw
            .parse::<u16>()
            .map_err(|_| format!("--port expects a port number (0-65535), got {raw:?}").into()),
        None => Ok(0),
    }
}

fn run_ui(args: &Args) -> Result<()> {
    if !args.positional.is_empty() {
        return Err(
            "Usage: review-desk ui [--port N] [--no-open] [--repo PATH] [--base REV] [--db PATH]"
                .into(),
        );
    }
    let port = parse_port(args.one("--port")?)?;
    let db = match args.one("--db")? {
        Some(path) => PathBuf::from(path),
        None => default_path()?,
    };
    let base = args.one("--base")?.map(str::to_owned);
    let explicit_repo = args.one("--repo")?;
    let mut default_repo: Option<PathBuf> = None;
    let mut initial_review_id: Option<i64> = None;

    if let Some(repo_arg) = explicit_repo {
        let root = instant::resolve_repo_root(Path::new(repo_arg))?;
        default_repo = Some(root.clone());
        let resolved_base = snapshot::resolve_base(&root, base.as_deref())?;
        let captured = snapshot::capture(&root, &resolved_base)?;
        if !captured.files.is_empty() {
            let mut store = Store::open(&db)?;
            let result = instant::store_or_reuse(&mut store, &root, captured, None)?;
            initial_review_id = Some(result.id);
            let file_word = if result.files == 1 { "file" } else { "files" };
            match result.action {
                instant::Action::Created => println!(
                    "Captured review #{} ({} {file_word}) from {}",
                    result.id,
                    result.files,
                    root.display()
                ),
                instant::Action::Reused => println!(
                    "Opening existing review #{} (round {} · {} {file_word}, unchanged)",
                    result.id, result.round, result.files
                ),
                instant::Action::Updated => println!(
                    "Updated review #{} (round {} · {} {file_word}) from {}",
                    result.id,
                    result.round,
                    result.files,
                    root.display()
                ),
            }
        } else {
            println!(
                "Working tree in {} matches {}. Opening Review Desk inbox.",
                root.display(),
                short(&resolved_base)
            );
        }
    } else if let Ok(cwd) = env::current_dir()
        && let Ok(root) = snapshot::repository_root(&cwd)
    {
        default_repo = Some(root);
    }

    let server = web_server::RunningServer::start(web_server::Config {
        db,
        port,
        default_repo,
        default_base: base,
        initial_review_id,
    })?;
    let url = server.auth_url();
    println!("Review Desk UI listening on {}", server.base_url());
    println!("Open: {url}");
    println!("Press Ctrl-C to stop.");
    let _ = std::io::stdout().flush();
    if !args.has("--no-open") {
        web_server::open_browser(&url);
    }
    server.wait();
    Ok(())
}

fn list(args: &Args) -> Result<()> {
    if let Some(extra) = args.positional.first() {
        return Err(format!("Unexpected argument {extra:?}").into());
    }
    let all = args.has("--all");
    let reviews = Store::open_default()?.list(all)?;
    if reviews.is_empty() {
        println!(
            "{}",
            if all {
                "No reviews yet. Agents submit work with: review-desk submit --title \"…\""
            } else {
                "No open reviews. Run review-desk list --all to include approved and closed ones."
            }
        );
        return Ok(());
    }
    println!(
        "{:>5}  {:<17}  {:>5}  {:>5}  {:<9}  TITLE",
        "ID", "STATUS", "ROUND", "FILES", "UPDATED"
    );
    for review in reviews {
        let repo = Path::new(&review.repo_root)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&review.repo_root);
        println!(
            "{:>5}  {:<17}  {:>5}  {:>5}  {:<9}  {} · {repo}",
            format!("#{}", review.id),
            review.status.label(),
            review.rounds,
            review.files,
            ago(review.updated_at),
            review.title
        );
    }
    Ok(())
}

fn show(args: &Args) -> Result<()> {
    let id = args.id_only("show ID [--round N] [--diff]")?;
    let store = Store::open_default()?;
    let review = store.review(id)?;
    let round = store.round(id, number("--round", args.one("--round")?)?)?;
    let info = &round.info;
    println!("Review #{} · {}", review.id, review.title);
    let mut facts = vec![format!("{} ({})", review.repo_name(), review.repo_root)];
    if let Some(branch) = &info.branch {
        facts.push(format!("branch {branch}"));
    }
    facts.push(format!("base {}", short(&info.base)));
    if let Some(agent) = &review.agent {
        facts.push(format!("agent {agent}"));
    }
    println!("{}", facts.join(" · "));
    println!(
        "Status: {} · round {} of {} · submitted {}\n",
        review.status.label(),
        info.number,
        review.rounds.len(),
        ago(info.submitted_at)
    );
    if let Some(request) = &review.request {
        print!("Request\n{}\n", indent(request));
    }
    if !review.look_for.is_empty() {
        println!("Look for");
        for item in &review.look_for {
            println!("  - {item}");
        }
        println!();
    }
    if let Some(summary) = &info.summary {
        print!("Round {} summary\n{}\n", info.number, indent(summary));
    }
    println!("Attention map (advisory)");
    if round.attention.is_empty() {
        println!("  No rule-based attention signals.");
    } else {
        for signal in &round.attention {
            println!("  [{}] {} — {}", signal.code, signal.title, signal.detail);
        }
    }
    if !round.evidence.is_empty() {
        println!("Checks ({})", round.evidence.len());
        for evidence in &round.evidence {
            println!(
                "  {} · {} · {} · {}{}",
                evidence.check_name,
                evidence.provider,
                evidence.result,
                if evidence.verified {
                    "verified"
                } else {
                    "agent reported / unverified"
                },
                if evidence.stale { " · stale" } else { "" }
            );
        }
    }
    println!("Files ({})", round.files.len());
    let width = round
        .files
        .iter()
        .map(|f| f.file.path.chars().count())
        .max()
        .unwrap_or(0);
    for file in &round.files {
        let (added, removed) = file.file.line_stats();
        let mut details = vec![format!("+{added} −{removed}")];
        if let Some(previous) = &file.file.previous_path {
            details.push(format!("from {previous}"));
        }
        if file.viewed {
            details.push("viewed".into());
        }
        println!(
            "  {}  {:<width$}  {}",
            file.file.change.letter(),
            file.file.path,
            details.join(" · ")
        );
    }
    if !round.comments.is_empty() {
        println!("\nComments ({})", round.comments.len());
        for comment in &round.comments {
            let place = match (&comment.path, comment.line, comment.end_line, comment.side) {
                (None, _, _, _) => "General".to_owned(),
                (Some(path), None, _, _) => path.clone(),
                (Some(path), Some(start), Some(end), Some(Side::Old)) if end > start => {
                    format!("{path}:{start}-{end} (base)")
                }
                (Some(path), Some(start), Some(end), _) if end > start => {
                    format!("{path}:{start}-{end}")
                }
                (Some(path), Some(line), _, Some(Side::Old)) => format!("{path}:{line} (base)"),
                (Some(path), Some(line), _, _) => format!("{path}:{line}"),
            };
            println!("  {place}\n{}", indent(&indent(&comment.body)));
        }
    }
    if review.rounds.len() > 1 {
        println!("\nRounds");
        for round in &review.rounds {
            let verdict = match round.verdict {
                None => "no decision",
                Some(Verdict::ChangesRequested) => "changes requested",
                Some(Verdict::Approved) => "approved",
            };
            println!(
                "  {:>3}  {:<17}  {:>3} files  {}",
                round.number,
                verdict,
                round.file_count,
                ago(round.submitted_at)
            );
        }
    }
    if args.has("--diff") {
        for file in &round.files {
            println!("\n── {} ──", file.file.path);
            if let Some(notice) = &file.file.notice {
                println!("{notice}");
            }
            if let Some(patch) = &file.file.patch {
                print!("{patch}");
            }
        }
    }
    Ok(())
}

fn show_interdiff(args: &Args) -> Result<()> {
    let id = args.id_only("interdiff ID [--round N]")?;
    let store = Store::open_default()?;
    let review = store.review(id)?;
    let to = match number("--round", args.one("--round")?)? {
        Some(number) => number,
        None => review.latest()?.number,
    };
    if to <= 1 {
        return Err(format!("Round {to} has no earlier round to compare with.").into());
    }
    let (earlier, later) = (store.round(id, Some(to - 1))?, store.round(id, Some(to))?);
    if earlier.info.base != later.info.base {
        println!(
            "Note: the base moved from {} to {}; some differences may come from the new base.\n",
            short(&earlier.info.base),
            short(&later.info.base)
        );
    }
    let changes = interdiff::between(&earlier, &later);
    if changes.is_empty() {
        println!("No file changed between round {} and round {to}.", to - 1);
        return Ok(());
    }
    println!(
        "{} {} changed between round {} and round {to}:",
        changes.len(),
        if changes.len() == 1 { "file" } else { "files" },
        to - 1
    );
    for change in &changes {
        let what = match change.kind {
            interdiff::Kind::Changed if change.back_to_base => "reverted to the base version",
            interdiff::Kind::Changed => "changed",
            interdiff::Kind::Created => "created",
            interdiff::Kind::Removed => "removed",
            interdiff::Kind::Unreadable => "changed (binary or too large to compare)",
        };
        println!("\n── {} · {what} ──", change.path);
        if let Some(patch) = &change.patch {
            print!("{patch}");
        }
    }
    Ok(())
}

/// The round a reviewer command applies to. With a single round there is
/// nothing to confuse. Once the agent has resubmitted, the reviewer must say
/// which round they read, and the store rejects it if a newer one has arrived.
fn round_to_write(store: &Store, id: i64, given: Option<i64>) -> Result<i64> {
    if let Some(round) = given {
        return Ok(round);
    }
    let review = store.review(id)?;
    match review.rounds.len() {
        1 => Ok(1),
        count => Err(format!(
            "Review #{id} has {count} rounds. Say which one you read, e.g. --round {}.",
            review.latest()?.number
        )
        .into()),
    }
}

fn comment(args: &Args) -> Result<()> {
    let usage =
        "comment ID [--round N] [--file PATH [--line N | --old-line N] [--end-line M]] TEXT";
    let (id, body) = args.id_and_text(usage)?;
    let line = match (
        number("--line", args.one("--line")?)?,
        number("--old-line", args.one("--old-line")?)?,
    ) {
        (Some(_), Some(_)) => return Err("Use either --line or --old-line, not both.".into()),
        (Some(line), None) => Some((line, Side::New)),
        (None, Some(line)) => Some((line, Side::Old)),
        (None, None) => None,
    };
    let end_line = number("--end-line", args.one("--end-line")?)?;
    let path = args.one("--file")?;
    let mut store = Store::open_default()?;
    let round = round_to_write(&store, id, number("--round", args.one("--round")?)?)?;
    store.add_comment(
        id,
        round,
        &NewComment {
            path,
            line,
            end_line,
            body: &body,
        },
    )?;
    let place = match (path, line, end_line) {
        (None, _, _) => "the change".to_owned(),
        (Some(path), None, _) => path.to_owned(),
        (Some(path), Some((start, _)), Some(end)) if end > start => format!("{path}:{start}-{end}"),
        (Some(path), Some((start, _)), _) => format!("{path}:{start}"),
    };
    println!("Comment added to round {round} of review #{id} on {place}.");
    Ok(())
}

fn decide(args: &Args, verdict: Verdict) -> Result<()> {
    let usage = match verdict {
        Verdict::ChangesRequested => "request-changes ID [--round N] [NOTE]",
        Verdict::Approved => "approve ID [--round N] [NOTE]",
    };
    let (id, note) = args.id_and_text(usage)?;
    let mut store = Store::open_default()?;
    let round = round_to_write(&store, id, number("--round", args.one("--round")?)?)?;
    store.set_verdict(id, round, verdict, Some(&note))?;
    let review: Review = store.review(id)?;
    let comments = store.round_stored(id, Some(round))?.comments.len();
    match verdict {
        Verdict::ChangesRequested => println!(
            "Requested changes on review #{id}, round {round} ({comments} {}). The agent reads them with: review-desk feedback {id}",
            if comments == 1 { "comment" } else { "comments" }
        ),
        Verdict::Approved => println!("Approved review #{id} ({}), round {round}.", review.title),
    }
    Ok(())
}

fn close(args: &Args) -> Result<()> {
    let id = args.id_only("close ID")?;
    Store::open_default()?.close(id)?;
    println!("Closed review #{id}.");
    Ok(())
}

fn export_review(args: &Args) -> Result<()> {
    let id = args.id_only("export ID [--output FILE]")?;
    let export = Store::open_default()?.export_review(id)?;
    let json = serde_json::to_string_pretty(&export)?;
    if let Some(path) = args.one("--output")?.or(args.one("-o")?) {
        let path = PathBuf::from(path);
        review_desk::export::publish(&path, |file| {
            file.write_all(json.as_bytes())?;
            file.write_all(b"\n")
        })?;
        println!("Exported review #{id} as JSON to {}.", path.display());
    } else {
        println!("{json}");
    }
    Ok(())
}

fn import_evidence(args: &Args) -> Result<()> {
    let usage = "evidence import-github ID [--round N] --digest HEX [--input FILE]";
    let [action, raw_id] = &args.positional[..] else {
        return Err(format!("Usage: review-desk {usage}").into());
    };
    if action != "import-github" {
        return Err(
            format!("Unknown evidence action {action:?}. Usage: review-desk {usage}").into(),
        );
    }
    let id: i64 = raw_id
        .parse()
        .map_err(|_| format!("Invalid review ID {raw_id:?}. Usage: review-desk {usage}"))?;
    let digest = args
        .one("--digest")?
        .ok_or_else(|| format!("Missing --digest. Usage: review-desk {usage}"))?;
    let payload = match args.one("--input")?.or(args.one("-i")?) {
        Some(path) => {
            std::fs::read_to_string(path).map_err(|error| format!("Cannot read {path}: {error}"))?
        }
        None => {
            use std::io::Read;
            let mut buffer = String::new();
            std::io::stdin().read_to_string(&mut buffer)?;
            buffer
        }
    };
    let run = review_desk::github_actions::parse_workflow_run(&payload)?;
    let mut store = Store::open_default()?;
    let round = round_to_write(&store, id, number("--round", args.one("--round")?)?)?;
    let evidence_id = store.add_github_actions_evidence(id, round, digest, &run)?;
    println!(
        "Imported GitHub Actions run {} ({}: {}) onto review #{id}, round {round} (evidence #{evidence_id}; unverified local JSON import).",
        run.run_id, run.check_name, run.result
    );
    Ok(())
}

fn check_approval(args: &Args) -> Result<u8> {
    let usage =
        "check-approval ID --sha HEX [--round N] [--repo PATH] [--require-green-ci] [--json]";
    let id = args.id_only(usage)?;
    let expected_sha = args
        .one("--sha")?
        .ok_or_else(|| format!("Missing --sha. Usage: review-desk {usage}"))?;
    let round = number("--round", args.one("--round")?)?;
    let repo = args.one("--repo")?.map(Path::new);
    let store = Store::open_default()?;
    let result = review_desk::approval_check::verify(
        &store,
        &review_desk::approval_check::CheckOptions {
            review_id: id,
            expected_sha,
            round,
            repo,
            require_green_ci: args.has("--require-green-ci"),
        },
    )?;
    if args.has("--json") {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{}", result.detail);
    }
    Ok(result.status.exit_code())
}

fn write_report(args: &Args) -> Result<()> {
    let [repository] = &args.positional[..] else {
        return Err("Usage: review-desk report REPO [--output FILE]".into());
    };
    let review = git::capture(Path::new(repository))?;
    let output = match args.one("--output")?.or(args.one("-o")?) {
        Some(path) => PathBuf::from(path),
        // Not the current directory: that is usually the repository being read.
        None => env::temp_dir().join(format!("review-desk-{}.html", review.id)),
    };
    report::write(&review, &output)?;
    println!(
        "Captured {} changed files. Checks not run.",
        review.files.len()
    );
    println!("Open in your browser: {}", output.canonicalize()?.display());
    Ok(())
}

fn setup(args: &Args) -> Result<()> {
    if !args.positional.is_empty() {
        return Err("Usage: review-desk init [--repo PATH] [--agent auto|claude|codex|cursor|opencode|gemini|both|all] [--preview] [--json] [--allow-claude] [--require-approval] [--mcp] [--remove-mcp]".into());
    }
    let mcp = args.has("--mcp") || args.has("--remove-mcp");
    let plan = review_desk::init::preview_with_mcp(
        Path::new(args.one("--repo")?.unwrap_or(".")),
        review_desk::init::Agent::parse(args.one("--agent")?.unwrap_or("auto"))?,
        args.one("--command")?.unwrap_or("review-desk"),
        args.has("--allow-claude"),
        args.has("--require-approval"),
        None,
        mcp,
        args.has("--remove-mcp"),
    )?;
    if !args.has("--preview") {
        review_desk::init::apply(&plan)?;
    }
    if args.has("--json") {
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        println!(
            "{} {}",
            if args.has("--preview") {
                "Setup preview for"
            } else {
                "Configured"
            },
            plan.repo_root
        );
        if plan.agent == review_desk::init::Agent::Auto {
            if plan.detected_agents.is_empty() {
                println!("  detected: none (defaulting to portable AGENTS.md + CLAUDE.md)");
            } else {
                let names = plan
                    .detected_agents
                    .iter()
                    .map(|agent| agent.label())
                    .collect::<Vec<_>>()
                    .join(", ");
                println!("  detected: {names}");
            }
        }
        for step in &plan.steps {
            println!("  {}: {} · {}", step.action.label(), step.path, step.detail);
        }
        if args.has("--preview") {
            println!("No files written. Run without --preview to apply.");
        } else {
            println!(
                "Start a new agent session in this project so it reads the instructions. Your first submitted review confirms the connection."
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::explicit_db_arg;
    use std::path::Path;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn extracts_explicit_db_arg_forms() {
        let separate = strings(&["--repo-root", "/repo", "--db", "/tmp/custom.db"]);
        assert_eq!(
            explicit_db_arg(&separate),
            Some(Path::new("/tmp/custom.db"))
        );

        let inline = strings(&["--unknown", "--db=/tmp/inline.db", "--timeout-ms", "10"]);
        assert_eq!(explicit_db_arg(&inline), Some(Path::new("/tmp/inline.db")));

        let after_separator = strings(&["--", "--db", "/tmp/ignored.db"]);
        assert_eq!(explicit_db_arg(&after_separator), None);

        let missing_value = strings(&["--repo-root", "/repo", "--db"]);
        assert_eq!(explicit_db_arg(&missing_value), None);

        let absent = strings(&["--repo-root", "/repo"]);
        assert_eq!(explicit_db_arg(&absent), None);
    }
}
