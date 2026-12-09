//! `review-desk init`: set a repository up for coding agents in one step.
//!
//! The one command that writes outside the database, and only these files:
//! the agent instructions in the repository's `AGENTS.md` / `CLAUDE.md`, and,
//! when asked, Claude Code's user settings (one permission rule, and the hooks
//! that hold a session until its review is approved). Everything else in the
//! repository is left alone, as always.
use crate::{AGENT_GUIDE, Result, snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const START: &str =
    "<!-- review-desk: instructions for coding agents, kept up to date by `review-desk init` -->";
const END: &str = "<!-- /review-desk -->";
/// Lets Claude Code run `review-desk` without asking each time.
pub const CLAUDE_RULE: &str = "Bash(review-desk:*)";
/// The Claude Code hook events `--require-approval` installs, and the
/// `review-desk hook` argument each one runs.
const HOOKS: [(&str, &str); 2] = [("SessionStart", "session-start"), ("Stop", "stop")];
const IMPORT: &str = "@AGENTS.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Created,
    Updated,
    Unchanged,
    Skipped,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::Updated => "updated",
            Action::Unchanged => "unchanged",
            Action::Skipped => "skipped",
        }
    }
}

/// One file `init` looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub path: String,
    pub action: Action,
    pub detail: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub repo_root: String,
    pub steps: Vec<Step>,
    pub agent: Agent,
    pub command: String,
    pub allow_claude: bool,
    /// Claude Code hooks that keep a session from finishing until the review
    /// it submitted is approved.
    #[serde(default)]
    pub require_approval: bool,
    pub database: Option<String>,
    /// Install or remove the agent-facing MCP configuration.
    #[serde(default)]
    pub mcp: bool,
    #[serde(default)]
    pub remove_mcp: bool,
}

/// Claude Code's user settings: `$CLAUDE_CONFIG_DIR/settings.json`, else
/// `~/.claude/settings.json`.
pub fn claude_settings() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Ok(PathBuf::from(dir).join("settings.json"));
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set.")?;
    Ok(PathBuf::from(home).join(".claude/settings.json"))
}

/// Agent choice determines which instruction files setup owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
    Both,
}

impl Agent {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "both" => Ok(Self::Both),
            _ => Err("Choose --agent claude, codex, or both".into()),
        }
    }
}

/// Inspect everything before writing. The app shows these exact contents.
pub fn preview(path: &Path, agent: Agent, command: &str, allow_claude: bool) -> Result<Setup> {
    preview_for_database(path, agent, command, allow_claude, None)
}

/// Preview the project instructions and, when requested, the exact MCP files
/// owned by Review Desk. MCP setup is opt-in so existing init callers keep the
/// v0.6.0 behavior.
#[allow(clippy::too_many_arguments)]
pub fn preview_with_mcp(
    path: &Path,
    agent: Agent,
    command: &str,
    allow_claude: bool,
    require_approval: bool,
    database: Option<&str>,
    mcp: bool,
    remove_mcp: bool,
) -> Result<Setup> {
    let mut setup = preview_with_hooks(
        path,
        agent,
        command,
        allow_claude,
        require_approval,
        database,
    )?;
    setup.mcp = mcp;
    setup.remove_mcp = remove_mcp;
    if mcp || remove_mcp {
        let root = Path::new(&setup.repo_root);
        let files = mcp_files(root, agent, command, database, remove_mcp)?;
        for (file, outcome) in files {
            if outcome.action == Action::Skipped {
                return Err(format!("{}: {}", file.display(), outcome.detail).into());
            }
            setup.steps.push(Step {
                path: file.to_str().ok_or("Setup path is not UTF-8")?.to_owned(),
                before: read(&file)?,
                after: outcome.text,
                action: outcome.action,
                detail: outcome.detail,
            });
        }
    }
    Ok(setup)
}

/// App-generated commands name the same inbox as the app, even with --db or
/// a different environment in the agent process.
pub fn preview_for_database(
    path: &Path,
    agent: Agent,
    command: &str,
    allow_claude: bool,
    database: Option<&str>,
) -> Result<Setup> {
    preview_with_hooks(path, agent, command, allow_claude, false, database)
}

/// The full preview: `require_approval` also installs the Claude Code hooks.
pub fn preview_with_hooks(
    path: &Path,
    agent: Agent,
    command: &str,
    allow_claude: bool,
    require_approval: bool,
    database: Option<&str>,
) -> Result<Setup> {
    let root = snapshot::repository_root(path)?;
    if command != "review-desk"
        && (!Path::new(command).is_absolute() || !Path::new(command).is_file())
    {
        return Err(
            "The CLI command must be review-desk or an existing absolute executable path".into(),
        );
    }
    if command.contains(['\n', '\r', '\0']) {
        return Err("The CLI path cannot contain line breaks".into());
    }
    #[cfg(unix)]
    if command != "review-desk" {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(command)?.permissions().mode() & 0o111 == 0 {
            return Err("The selected CLI file is not executable".into());
        }
    }
    if let Some(database) = database
        && (!Path::new(database).is_absolute() || database.contains(['\n', '\r', '\0']))
    {
        return Err("The review database must be an absolute path without line breaks".into());
    }
    if allow_claude && (agent == Agent::Codex || command != "review-desk" || database.is_some()) {
        return Err(
            "--allow-claude requires Claude instructions, the review-desk command on PATH, and the default database"
                .into(),
        );
    }
    if require_approval && agent == Agent::Codex {
        return Err(
            "--require-approval installs Claude Code hooks; choose --agent claude or both".into(),
        );
    }
    if require_approval && cfg!(windows) {
        return Err("--require-approval is not available on Windows yet".into());
    }
    let shell_command = setup_command(command, database);
    let guide = AGENT_GUIDE.replace("review-desk ", &format!("{shell_command} "));
    #[cfg(windows)]
    let guide = guide.replace(" \\\n", " `\n");
    let mut files = instruction_files(&root, agent, &guide)?;
    if allow_claude || require_approval {
        let settings = claude_settings()?;
        let hooks = require_approval.then(|| approval_hooks(command, database));
        let outcome = claude_settings_update(&settings, allow_claude, hooks.as_ref())?;
        files.push((settings, outcome));
    }
    let mut steps = Vec::new();
    for (file, outcome) in files {
        if outcome.action == Action::Skipped {
            return Err(format!("{}: {}", file.display(), outcome.detail).into());
        }
        let target = match fs::symlink_metadata(&file) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = fs::canonicalize(&file)?;
                if !target.starts_with(&root) {
                    return Err(format!(
                        "{} links outside this project; update it manually",
                        file.display()
                    )
                    .into());
                }
                target
            }
            Ok(_) => file.clone(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => file.clone(),
            Err(error) => return Err(error.into()),
        };
        if steps
            .iter()
            .any(|step: &Step| step.path == target.to_string_lossy())
        {
            continue;
        }
        steps.push(Step {
            path: target.to_str().ok_or("Setup path is not UTF-8")?.to_owned(),
            before: read(&target)?,
            after: outcome.text,
            action: outcome.action,
            detail: outcome.detail,
        });
    }
    Ok(Setup {
        repo_root: root
            .to_str()
            .ok_or("Repository path is not UTF-8")?
            .to_owned(),
        steps,
        agent,
        command: command.to_owned(),
        allow_claude,
        require_approval,
        database: database.map(str::to_owned),
        mcp: false,
        remove_mcp: false,
    })
}

const MCP_START: &str = "# review-desk: MCP configuration";
const MCP_END: &str = "# /review-desk MCP configuration";

fn mcp_files(
    root: &Path,
    agent: Agent,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<Vec<(PathBuf, Outcome)>> {
    let mut files = Vec::new();
    if matches!(agent, Agent::Claude | Agent::Both) {
        let path = root.join(".mcp.json");
        files.push((
            path.clone(),
            claude_mcp_update(&path, root, command, database, remove)?,
        ));
    }
    if matches!(agent, Agent::Codex | Agent::Both) {
        let home = std::env::var_os("HOME").ok_or("HOME is not set; cannot locate Codex config")?;
        let path = PathBuf::from(home).join(".codex/config.toml");
        files.push((
            path.clone(),
            codex_mcp_update(&path, root, command, database, remove)?,
        ));
    }
    Ok(files)
}

fn mcp_args(root: &Path, command: &str, database: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "mcp".to_owned(),
        "--repo-root".to_owned(),
        root.display().to_string(),
    ];
    if let Some(database) = database {
        args.extend(["--db".to_owned(), database.to_owned()]);
    }
    if command == "review-desk" {
        args.insert(0, command.to_owned());
    }
    args
}

fn mcp_command_args(root: &Path, command: &str, database: Option<&str>) -> (String, Vec<String>) {
    if command == "review-desk" {
        (
            command.to_owned(),
            mcp_args(root, command, database)
                .into_iter()
                .skip(1)
                .collect(),
        )
    } else {
        (command.to_owned(), mcp_args(root, command, database))
    }
}

fn claude_mcp_update(
    path: &Path,
    root: &Path,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<Outcome> {
    let original = read(path)?.unwrap_or_default();
    let mut value = if original.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str::<Value>(&original)
            .map_err(|error| format!("{} is not valid JSON ({error})", path.display()))?
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| format!("{} must contain a JSON object", path.display()))?;
    let (program, args) = mcp_command_args(root, command, database);
    let expected = serde_json::json!({"command": program, "args": args});
    let existing = object
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("review-desk"))
        .cloned();
    if let Some(existing) = existing.as_ref() {
        let matches_expected = &expected == existing;
        if !matches_expected {
            return Ok(Outcome::new(
                Action::Skipped,
                if remove {
                    "existing Claude Code review-desk MCP entry is not the Review Desk setup; left unchanged"
                } else {
                    "existing Claude Code review-desk MCP entry is not owned by Review Desk; update it manually"
                },
                None,
            ));
        }
    }
    if remove {
        if let Some(servers) = object.get_mut("mcpServers").and_then(Value::as_object_mut) {
            servers.remove("review-desk");
            if servers.is_empty() {
                object.remove("mcpServers");
            }
        }
    } else {
        let servers = object
            .entry("mcpServers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or("mcpServers must be an object")?;
        servers.insert("review-desk".to_owned(), expected);
    }
    if original.trim().is_empty() && remove {
        return Ok(Outcome::new(
            Action::Unchanged,
            "no Review Desk MCP configuration",
            None,
        ));
    }
    let object_empty = object.is_empty();
    let no_servers = value.get("mcpServers").is_none();
    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    if text == original {
        return Ok(Outcome::new(
            Action::Unchanged,
            if remove {
                "Review Desk MCP configuration is absent"
            } else {
                "Claude Code MCP is configured"
            },
            None,
        ));
    }
    if remove && no_servers && object_empty {
        return Ok(Outcome::new(
            Action::Updated,
            "removed Review Desk MCP configuration",
            None,
        ));
    }
    Ok(Outcome::new(
        if path.exists() {
            Action::Updated
        } else {
            Action::Created
        },
        if remove {
            "removed Review Desk MCP configuration"
        } else {
            "configured Claude Code MCP"
        },
        Some(text),
    ))
}

fn codex_mcp_update(
    path: &Path,
    root: &Path,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<Outcome> {
    let original = read(path)?.unwrap_or_default();
    let start = original.find(MCP_START);
    let end = original.find(MCP_END).map(|i| i + MCP_END.len());
    if start.is_some() != end.is_some() {
        return Ok(Outcome::new(
            Action::Skipped,
            "has an incomplete Review Desk MCP block; repair it before setup",
            None,
        ));
    }
    let mut kept = match (start, end) {
        (Some(s), Some(e)) => format!("{}{}", &original[..s], &original[e..]),
        _ => original.clone(),
    };
    if remove {
        return Ok(if kept == original {
            Outcome::new(Action::Unchanged, "no Review Desk MCP configuration", None)
        } else {
            Outcome::new(
                Action::Updated,
                "removed Review Desk MCP configuration",
                Some(kept),
            )
        });
    }
    let (program, args) = mcp_command_args(root, command, database);
    let block = format!(
        "{MCP_START}\n[mcp_servers.review-desk]\ncommand = {:?}\nargs = {:?}\n{MCP_END}\n",
        program, args
    );
    if !kept.is_empty() && !kept.ends_with('\n') {
        kept.push('\n');
    }
    kept.push_str(&block);
    Ok(Outcome::new(
        if path.exists() {
            Action::Updated
        } else {
            Action::Created
        },
        "configured Codex MCP",
        Some(kept),
    ))
}

/// The Claude Code hook commands for `command`. A database setup names (the
/// app always names its own) is passed to the Stop hook as `--db`, so the hook
/// reads it and repeats it in the commands it gives the agent, matching the
/// instruction files. Without one, the hook and the agent's shell inherit the
/// same environment from Claude Code and use the same database anyway.
pub fn approval_hooks(command: &str, database: Option<&str>) -> [(&'static str, String); 2] {
    let program = setup_command(command, None);
    HOOKS.map(|(event, argument)| {
        let db = match database {
            Some(database) if argument == "stop" => {
                format!(" --db '{}'", database.replace('\'', "'\"'\"'"))
            }
            _ => String::new(),
        };
        (event, format!("{program} hook {argument}{db}"))
    })
}

/// `command` as a shell command, with the database named when given: the
/// form the instructions and hooks use.
pub fn shell_command(command: &str, database: Option<&str>) -> String {
    setup_command(command, database)
}

#[cfg(unix)]
fn setup_command(command: &str, database: Option<&str>) -> String {
    let command = if command == "review-desk" {
        command.to_owned()
    } else {
        format!("'{}'", command.replace('\'', "'\"'\"'"))
    };
    database.map_or(command.clone(), |database| {
        format!(
            "REVIEW_DESK_DB='{}' {command}",
            database.replace('\'', "'\"'\"'")
        )
    })
}

#[cfg(windows)]
fn setup_command(command: &str, database: Option<&str>) -> String {
    let command = if command == "review-desk" {
        command.to_owned()
    } else {
        format!("& '{}'", command.replace('\'', "''"))
    };
    database.map_or(command.clone(), |database| {
        format!(
            "$env:REVIEW_DESK_DB='{}'; {command}",
            database.replace('\'', "''")
        )
    })
}

/// Refuse a stale preview before touching any file. Each replacement is atomic;
/// an I/O failure between files is reported, and rerunning setup resumes safely.
pub fn apply(expected: &Setup) -> Result<Setup> {
    let current = preview_with_mcp(
        Path::new(&expected.repo_root),
        expected.agent,
        &expected.command,
        expected.allow_claude,
        expected.require_approval,
        expected.database.as_deref(),
        expected.mcp,
        expected.remove_mcp,
    )?;
    if &current != expected {
        return Err("Project setup changed since the preview. Preview the changes again.".into());
    }
    for step in &current.steps {
        if let Some(text) = &step.after {
            if read(Path::new(&step.path))? != step.before {
                return Err(format!("{} changed during setup. Preview again; earlier files may already be configured.", step.path).into());
            }
            write(Path::new(&step.path), text)?;
        }
    }
    Ok(current)
}

struct Outcome {
    action: Action,
    detail: String,
    /// New contents, when the file should be written.
    text: Option<String>,
}

impl Outcome {
    fn new(action: Action, detail: &str, text: Option<String>) -> Self {
        Self {
            action,
            detail: detail.to_owned(),
            text,
        }
    }
}

fn instruction_files(root: &Path, agent: Agent, guide: &str) -> Result<Vec<(PathBuf, Outcome)>> {
    let claude = root.join("CLAUDE.md");
    let agents = root.join("AGENTS.md");
    let claude_text = read(&claude)?;
    let agents_text = read(&agents)?;
    if agent == Agent::Codex {
        return Ok(vec![(agents, instruction(agents_text.as_deref(), guide))]);
    }
    if agent == Agent::Claude {
        return Ok(vec![(claude, instruction(claude_text.as_deref(), guide))]);
    }
    let mut out = Vec::new();
    match (claude_text, agents_text) {
        (None, None) => {
            // AGENTS.md is read by most coding agents; Claude Code reads
            // CLAUDE.md, which imports it.
            out.push((
                agents,
                Outcome::new(Action::Created, "agent instructions", Some(block(guide))),
            ));
            out.push((
                claude,
                Outcome::new(
                    Action::Created,
                    "imports AGENTS.md for Claude Code",
                    Some(format!("{IMPORT}\n")),
                ),
            ));
        }
        (Some(text), None) => {
            out.push((claude, with_instructions(&text, guide)));
            out.push((agents, instruction(None, guide)));
        }
        (None, Some(text)) => {
            out.push((agents, with_instructions(&text, guide)));
            out.push((
                claude,
                Outcome::new(
                    Action::Created,
                    "imports AGENTS.md for Claude Code",
                    Some(format!("{IMPORT}\n")),
                ),
            ));
        }
        (Some(claude_text), Some(agents_text)) => {
            let same_file = fs::canonicalize(&claude)? == fs::canonicalize(&agents)?;
            let imports = claude_text.lines().any(|line| line.trim() == IMPORT);
            out.push((agents, with_instructions(&agents_text, guide)));
            if imports || same_file {
                let detail = if same_file {
                    "same file as AGENTS.md"
                } else {
                    "imports AGENTS.md"
                };
                out.push((claude, Outcome::new(Action::Unchanged, detail, None)));
            } else {
                out.push((claude, with_instructions(&claude_text, guide)));
            }
        }
    }
    Ok(out)
}

fn instruction(text: Option<&str>, guide: &str) -> Outcome {
    match text {
        Some(text) => with_instructions(text, guide),
        None => Outcome::new(Action::Created, "agent instructions", Some(block(guide))),
    }
}

fn block(guide: &str) -> String {
    format!("{START}\n{guide}{END}\n")
}

/// `text` with the current instructions: replaced between the markers, or
/// in place of a pasted copy of the guide, or added at the end.
fn with_instructions(text: &str, guide: &str) -> Outcome {
    let block = block(guide);
    let block = block.trim_end();
    let starts = text.matches(START).count();
    let ends = text.matches(END).count();
    if starts > 1 || ends > 1 || starts != ends {
        return Outcome::new(
            Action::Skipped,
            "has incomplete or duplicate Review Desk markers; repair the block before setup",
            None,
        );
    }
    if let Some(start) = text.find(START) {
        let Some(end) = text[start..].find(END).map(|end| start + end + END.len()) else {
            return Outcome::new(
                Action::Skipped,
                "has the start of the Review Desk instructions but not the end; fix it and run init again",
                None,
            );
        };
        if &text[start..end] == block {
            return Outcome::new(Action::Unchanged, "instructions are current", None);
        }
        let updated = format!("{}{block}{}", &text[..start], &text[end..]);
        return Outcome::new(Action::Updated, "instructions updated", Some(updated));
    }
    if text.contains(AGENT_GUIDE) {
        // Pasted by hand with `review-desk guide >> CLAUDE.md`: mark it so
        // later runs can keep it current.
        let updated = text.replacen(AGENT_GUIDE, &format!("{block}\n"), 1);
        return Outcome::new(
            Action::Updated,
            "instructions marked for updates",
            Some(updated),
        );
    }
    // A reference to the CLI can be project documentation or custom guidance.
    // Preserve it verbatim; only our marked block (or exact guide) is ours to replace.
    let detail = if text.contains("review-desk submit") {
        "Existing Review Desk references are kept. Check that they agree with the new instructions below."
    } else {
        "agent instructions added"
    };
    let mut updated = text.to_owned();
    if !updated.is_empty() {
        if !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push('\n');
    }
    updated.push_str(block);
    updated.push('\n');
    Outcome::new(Action::Updated, detail, Some(updated))
}

/// Claude Code's user settings with the permission rule and/or the approval
/// hooks added. Everything else in the file is kept. Our hooks are found by
/// their `review-desk ... hook <event>` command, so running setup again (or
/// after moving the app) updates them instead of adding copies.
fn claude_settings_update(
    settings: &Path,
    allow: bool,
    hooks: Option<&[(&str, String); 2]>,
) -> Result<Outcome> {
    let original = match read(settings)? {
        None => None,
        Some(text) if text.trim().is_empty() => None,
        Some(text) => Some(serde_json::from_str::<Value>(&text).map_err(|error| {
            format!(
                "{} is not valid JSON ({error}). Fix it, or run setup without changing Claude Code settings.",
                settings.display()
            )
        })?),
    };
    let invalid = || {
        format!(
            "{} does not have the shape Claude Code uses. Fix it, or run setup without changing Claude Code settings.",
            settings.display()
        )
    };
    let mut root = original
        .clone()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let object = root.as_object_mut().ok_or_else(invalid)?;
    let mut details = Vec::new();
    if allow {
        let allow = object
            .entry("permissions")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(invalid)?
            .entry("allow")
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(invalid)?;
        if !allow.iter().any(|rule| rule.as_str() == Some(CLAUDE_RULE)) {
            allow.push(Value::String(CLAUDE_RULE.to_owned()));
        }
        details.push("lets Claude Code run review-desk without asking");
    }
    if let Some(hooks) = hooks {
        let all = object
            .entry("hooks")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(invalid)?;
        for (event, command) in hooks {
            let groups = all
                .entry(*event)
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .ok_or_else(invalid)?;
            let argument = HOOKS
                .iter()
                .find(|(name, _)| name == event)
                .map_or("", |(_, argument)| argument);
            let ours = |handler: &Value| {
                handler
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|text| {
                        text.contains("review-desk")
                            && (text.ends_with(&format!(" hook {argument}"))
                                || text.contains(&format!(" hook {argument} --db ")))
                    })
            };
            let current = groups.iter().any(|group| {
                group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_some_and(|handlers| {
                        handlers.iter().any(|handler| {
                            handler.get("command").and_then(Value::as_str) == Some(command.as_str())
                        })
                    })
            });
            let count = groups
                .iter()
                .filter_map(|group| group.get("hooks").and_then(Value::as_array))
                .flatten()
                .filter(|handler| ours(handler))
                .count();
            if current && count == 1 {
                continue;
            }
            // Drop older copies (another app location, another database),
            // and groups left empty by that, then add the current command.
            for group in groups.iter_mut() {
                if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    handlers.retain(|handler| !ours(handler));
                }
            }
            groups.retain(|group| {
                group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|handlers| !handlers.is_empty())
            });
            groups.push(serde_json::json!({
                "hooks": [{ "type": "command", "command": command, "timeout": 30 }]
            }));
        }
        details.push("keeps a Claude Code session from finishing until its review is approved");
    }
    let detail = details.join("; ");
    if original.as_ref() == Some(&root) {
        return Ok(Outcome::new(
            Action::Unchanged,
            &format!("already set up: {detail}"),
            None,
        ));
    }
    let mut text = serde_json::to_string_pretty(&root)?;
    text.push('\n');
    Ok(Outcome::new(
        if settings.exists() {
            Action::Updated
        } else {
            Action::Created
        },
        &detail,
        Some(text),
    ))
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display()).into()),
    }
}

/// Replace `path` in one step, so an interrupted write never leaves half a file.
fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
    }
    // Write through a symlink (CLAUDE.md -> AGENTS.md) rather than replace it.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut temporary = target.as_os_str().to_owned();
    temporary.push(format!(
        ".review-desk-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary = PathBuf::from(temporary);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| -> std::io::Result<()> {
        if let Ok(metadata) = fs::metadata(&target) {
            file.set_permissions(metadata.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &target)
    })();
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_file(&temporary) {
            return Err(format!(
                "Cannot write {}: {error}; cannot remove {}: {cleanup}",
                path.display(),
                temporary.display()
            )
            .into());
        }
        return Err(format!("Cannot write {}: {error}. Earlier setup files may already be configured; rerun setup to continue.", path.display()).into());
    }
    Ok(())
}
