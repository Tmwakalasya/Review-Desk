use review_desk::config::cli_user_allow_network;
use review_desk::evidence::{self, ExecutionStatus, RoundEvidence, Severity};
use review_desk::store::{
    NewComment, NewReview, Review, Side, Status, Store, Verdict, default_path, now,
};
use review_desk::{AGENT_GUIDE, Result, feedback, git, hook, interdiff, mcp, report, snapshot};
use std::env;
#[cfg(unix)]
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const HELP: &str = "\
Review Desk: review the work coding agents hand you, and send feedback back.

For agents
  submit --title TEXT [--request TEXT] [--look-for TEXT]... [--summary TEXT]
         [--agent NAME] [--base REV] [--repo PATH] [--allow-network] [--skip-evidence]
                               Submit the working copy as a new review
  submit --review ID [--summary TEXT] [--base REV] [--allow-network] [--skip-evidence]
                               Submit the next round of an existing review
  feedback ID [--wait SECONDS] [--json]
                               The reviewer's decision. Exit status: 0 approved,
                               3 changes requested, 4 still waiting, 5 closed
  guide                        How an agent should use Review Desk

For reviewers
  list [--all]                 Open reviews (--all includes approved and closed)
  show ID [--round N] [--diff] A review, its files and comments
  interdiff ID [--round N]     What changed since the previous round
  evidence show ID [--round N] [--json]
                               Show dependency scan coverage and findings
  evidence run ID [--round N] [--allow-network] [--json]
                               Re-run applicable evidence providers for a round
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

Other
  init [--repo PATH] [--agent claude|codex|both] [--preview] [--json]
       [--command PATH] [--allow-claude] [--require-approval] [--mcp]
       [--remove-mcp]
                               Set up agent instructions (permissions are opt-in).
                               --require-approval adds Claude Code hooks that keep
                               a session from finishing until its review is approved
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
                &["--allow-network", "--skip-evidence"],
            )?)?,
            "feedback" => return feedback(&Args::parse(rest, &["--wait"], &["--json"])?),
            "list" => list(&Args::parse(rest, &[], &["--all"])?)?,
            "show" => show(&Args::parse(rest, &["--round"], &["--diff"])?)?,
            "interdiff" => show_interdiff(&Args::parse(rest, &["--round"], &[])?)?,
            "evidence" => run_evidence(rest)?,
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
    let skip_evidence = args.has("--skip-evidence");
    let user_allow_network = cli_user_allow_network(args.has("--allow-network"));
    if let Some(id) = args.one("--review")? {
        let id = review_id(id)?;
        for flag in ["--title", "--request", "--look-for", "--agent", "--repo"] {
            if args.has(flag) {
                return Err(format!("{flag} applies only to a new review.").into());
            }
        }
        let mut store = Store::open_default()?;
        let review = store.review(id)?;
        let root = PathBuf::from(&review.repo_root);
        let base = match args.one("--base")? {
            Some(base) => snapshot::resolve_base(&root, Some(base))?,
            None => review.latest()?.base.clone(),
        };
        let captured = capture(&root, &base)?;
        let round = store.add_round(id, summary, session().as_deref(), &captured)?;
        println!(
            "Submitted round {round} of review #{id} · {} files.",
            captured.files.len()
        );
        if !skip_evidence && evidence::ManifestDetector::has_manifests(&captured.files) {
            let saved = store.run_evidence(id, round, user_allow_network)?;
            print_evidence_brief(&saved);
        }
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
    let mut store = Store::open_default()?;
    let id = store.create_review(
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
    if !skip_evidence && evidence::ManifestDetector::has_manifests(&captured.files) {
        let saved = store.run_evidence(id, 1, user_allow_network)?;
        print_evidence_brief(&saved);
    }
    println!(
        "Wait for feedback: review-desk feedback {id} --wait {}",
        feedback::SUGGESTED_WAIT
    );
    Ok(())
}

fn print_evidence_brief(envelopes: &[evidence::EvidenceEnvelope]) {
    for env in envelopes {
        let status = match env.execution.status {
            ExecutionStatus::Completed => {
                let crit = env
                    .findings
                    .iter()
                    .filter(|f| f.severity == Severity::Critical)
                    .count();
                let warn = env
                    .findings
                    .iter()
                    .filter(|f| f.severity == Severity::Warning)
                    .count();
                format!("completed ({crit} critical, {warn} warnings)")
            }
            ExecutionStatus::Partial => "partial scan".to_owned(),
            ExecutionStatus::SkippedOfflinePolicy => "skipped (offline policy)".to_owned(),
            ExecutionStatus::Unavailable => "unavailable (binary not found)".to_owned(),
            ExecutionStatus::TimedOut => "timed out".to_owned(),
            ExecutionStatus::Failed => "failed".to_owned(),
        };
        println!("Evidence: {} · {status}", env.provider_id);
    }
}

fn run_evidence(rest: &[String]) -> Result<()> {
    let Some((sub, tail)) = rest.split_first() else {
        return Err(
            "Usage: review-desk evidence show|run ID [--round N] [--allow-network] [--json]".into(),
        );
    };
    match sub.as_str() {
        "show" => {
            let parsed = Args::parse(tail, &["--round"], &["--json"])?;
            let id = parsed.id_only("evidence show ID [--round N] [--json]")?;
            let round = number("--round", parsed.one("--round")?)?;
            let user_allow_network = cli_user_allow_network(false);
            let bundle = Store::open_default()?.round_evidence(id, round, user_allow_network)?;
            if parsed.has("--json") {
                println!("{}", serde_json::to_string_pretty(&bundle)?);
            } else {
                print_evidence_bundle(id, &bundle);
            }
            Ok(())
        }
        "run" => {
            let parsed = Args::parse(tail, &["--round"], &["--allow-network", "--json"])?;
            let id = parsed.id_only("evidence run ID [--round N] [--allow-network] [--json]")?;
            let round_arg = number("--round", parsed.one("--round")?)?;
            let user_allow_network = cli_user_allow_network(parsed.has("--allow-network"));
            let mut store = Store::open_default()?;
            let number = store.round_stored(id, round_arg)?.info.number;
            store.run_evidence(id, number, user_allow_network)?;
            let bundle = store.round_evidence(id, Some(number), user_allow_network)?;
            if parsed.has("--json") {
                println!("{}", serde_json::to_string_pretty(&bundle)?);
            } else {
                print_evidence_bundle(id, &bundle);
            }
            Ok(())
        }
        other => Err(format!(
            "Unknown evidence subcommand {other:?}. Use: review-desk evidence show|run ID"
        )
        .into()),
    }
}

fn print_evidence_bundle(review_id: i64, bundle: &RoundEvidence) {
    println!(
        "Evidence for review #{review_id} · round {}",
        bundle.round_number
    );
    if let Some(digest) = &bundle.snapshot_digest {
        println!("Snapshot: {digest}");
    }
    println!("Network policy: {}", bundle.network_decision.reason);
    println!("Approval: {}", bundle.approval.message);
    if bundle.has_manifests && !bundle.snapshot_verified {
        println!("Unverified snapshot. Submit a new round to scan.");
    }
    if bundle.pending {
        println!("Scan pending. Earlier results are historical.");
    }
    if bundle.runs.is_empty() {
        println!(
            "{}",
            if bundle.has_manifests {
                "No evidence runs recorded yet. Run: review-desk evidence run ID"
            } else {
                "No supported dependency manifests changed in this round."
            }
        );
        return;
    }
    for run in &bundle.runs {
        println!(
            "\nProvider: {} ({:?}) · {:?} · {} findings",
            run.provider_id,
            run.kind,
            run.status,
            run.findings.len()
        );
        for cov in &run.coverage {
            let reason = cov
                .reason
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            println!(
                "  coverage: {} [{}] -> {:?} ({} checked){reason}",
                cov.scope, cov.check_type, cov.status, cov.checked_count
            );
        }
        for f in &run.findings {
            let place = match (&f.file_path, f.line) {
                (Some(p), Some(l)) => format!("{p}:{l}"),
                (Some(p), None) => p.clone(),
                _ => "-".to_owned(),
            };
            println!(
                "  [{:?}] {} ({}) @ {place}",
                f.severity,
                f.title,
                f.category.as_str()
            );
        }
    }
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
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&path)
            .map_err(|error| format!("Cannot create export {}: {error}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(json.as_bytes())?;
        file.write_all(b"\n")?;
        println!("Exported review #{id} as JSON to {}.", path.display());
    } else {
        println!("{json}");
    }
    Ok(())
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
        return Err("Usage: review-desk init [--repo PATH] [--agent claude|codex|both] [--preview] [--json] [--allow-claude] [--require-approval] [--mcp] [--remove-mcp]".into());
    }
    let mcp = args.has("--mcp") || args.has("--remove-mcp");
    let plan = review_desk::init::preview_with_mcp(
        Path::new(args.one("--repo")?.unwrap_or(".")),
        review_desk::init::Agent::parse(args.one("--agent")?.unwrap_or("both"))?,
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
