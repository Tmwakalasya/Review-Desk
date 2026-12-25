//! `review-desk init`: set a repository up for coding agents in one step.
//!
//! The one command that writes outside the database, and only these files:
//! the agent instructions in the repository (`AGENTS.md`, `CLAUDE.md`,
//! `.cursor/rules/review-desk.mdc`, `GEMINI.md`), optional opt-in MCP configs
//! (`.mcp.json`, `~/.codex/config.toml`, `.cursor/mcp.json`, `opencode.json`,
//! `.gemini/settings.json`), and, when asked, Claude Code's user settings (one
//! permission rule, and the hooks that hold a session until its review is
//! approved). Everything else in the repository is left alone, as always.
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
const CURSOR_RULE_FRONTMATTER: &str = "\
---
description: Review Desk workflow for submitting work and reading reviewer feedback
alwaysApply: true
---";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Created,
    Updated,
    Removed,
    Unchanged,
    Skipped,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::Updated => "updated",
            Action::Removed => "removed",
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
    /// Agents auto-detected when `agent == Agent::Auto`. Empty when an
    /// explicit agent was selected or when no agent markers were found
    /// (defaulting to portable `AGENTS.md` + `CLAUDE.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detected_agents: Vec<Agent>,
}

/// Claude Code's user settings: `$CLAUDE_CONFIG_DIR/settings.json`, else
/// `~/.claude/settings.json`.
pub fn claude_settings() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join("settings.json"));
    }
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE")
        .filter(|dir| !dir.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|dir| !dir.is_empty()))
        .ok_or("USERPROFILE is not set.")?;
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME")
        .filter(|dir| !dir.is_empty())
        .ok_or("HOME is not set.")?;
    Ok(PathBuf::from(home).join(".claude").join("settings.json"))
}

/// Codex's user configuration: `$CODEX_HOME/config.toml`, else
/// `~/.codex/config.toml` (`HOME` on Unix, `USERPROFILE` on Windows).
pub fn codex_config() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join("config.toml"));
    }
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE")
        .filter(|dir| !dir.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|dir| !dir.is_empty()))
        .ok_or("USERPROFILE is not set; cannot locate Codex config")?;
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME")
        .filter(|dir| !dir.is_empty())
        .ok_or("HOME is not set; cannot locate Codex config")?;
    Ok(PathBuf::from(home).join(".codex").join("config.toml"))
}

/// Agent choice determines which instruction and MCP files setup owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Auto,
    Claude,
    Codex,
    Cursor,
    Opencode,
    Gemini,
    Both,
    All,
}

impl Agent {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "cursor" => Ok(Self::Cursor),
            "opencode" => Ok(Self::Opencode),
            "gemini" => Ok(Self::Gemini),
            "both" => Ok(Self::Both),
            "all" => Ok(Self::All),
            _ => Err(
                "Choose --agent auto, claude, codex, cursor, opencode, gemini, both, or all".into(),
            ),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Opencode => "opencode",
            Self::Gemini => "gemini",
            Self::Both => "both",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SelectedAgents {
    claude: bool,
    codex: bool,
    cursor: bool,
    opencode: bool,
    gemini: bool,
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        non_empty_env("USERPROFILE").or_else(|| non_empty_env("HOME"))
    }
    #[cfg(not(windows))]
    {
        non_empty_env("HOME")
    }
}

fn repo_marker_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Inspect the repository and user home directory for existing coding-agent
/// markers and return every detected agent in canonical order.
pub fn detect_agents(root: &Path) -> Vec<Agent> {
    let home = user_home_dir();
    let mut detected = Vec::new();

    let has_claude = repo_marker_exists(&root.join("CLAUDE.md"))
        || repo_marker_exists(&root.join(".claude"))
        || repo_marker_exists(&root.join(".mcp.json"))
        || match non_empty_env("CLAUDE_CONFIG_DIR") {
            Some(dir) => dir.exists(),
            None => home.as_ref().is_some_and(|h| h.join(".claude").exists()),
        };
    if has_claude {
        detected.push(Agent::Claude);
    }

    let has_codex = repo_marker_exists(&root.join("AGENTS.md"))
        || repo_marker_exists(&root.join(".codex"))
        || match non_empty_env("CODEX_HOME") {
            Some(dir) => dir.exists(),
            None => home.as_ref().is_some_and(|h| h.join(".codex").exists()),
        };
    if has_codex {
        detected.push(Agent::Codex);
    }

    let has_cursor = repo_marker_exists(&root.join(".cursor"))
        || repo_marker_exists(&root.join(".cursorrules"))
        || home.as_ref().is_some_and(|h| h.join(".cursor").exists());
    if has_cursor {
        detected.push(Agent::Cursor);
    }

    let has_opencode = repo_marker_exists(&root.join("opencode.json"))
        || repo_marker_exists(&root.join("opencode.jsonc"))
        || repo_marker_exists(&root.join(".opencode"))
        || match non_empty_env("OPENCODE_CONFIG_DIR") {
            Some(dir) => dir.exists(),
            None => match non_empty_env("XDG_CONFIG_HOME") {
                Some(xdg) => xdg.join("opencode").exists(),
                None => home
                    .as_ref()
                    .is_some_and(|h| h.join(".config").join("opencode").exists()),
            },
        };
    if has_opencode {
        detected.push(Agent::Opencode);
    }

    let has_gemini = repo_marker_exists(&root.join("GEMINI.md"))
        || repo_marker_exists(&root.join(".gemini"))
        || home.as_ref().is_some_and(|h| h.join(".gemini").exists());
    if has_gemini {
        detected.push(Agent::Gemini);
    }

    detected
}

fn resolve_agents(root: &Path, agent: Agent) -> (SelectedAgents, Vec<Agent>) {
    match agent {
        Agent::Auto => {
            let detected = detect_agents(root);
            if detected.is_empty() {
                (
                    SelectedAgents {
                        claude: true,
                        codex: true,
                        ..Default::default()
                    },
                    detected,
                )
            } else {
                let mut selected = SelectedAgents::default();
                for item in &detected {
                    match item {
                        Agent::Claude => selected.claude = true,
                        Agent::Codex => selected.codex = true,
                        Agent::Cursor => selected.cursor = true,
                        Agent::Opencode => selected.opencode = true,
                        Agent::Gemini => selected.gemini = true,
                        Agent::Auto | Agent::Both | Agent::All => {}
                    }
                }
                (selected, detected)
            }
        }
        Agent::Claude => (
            SelectedAgents {
                claude: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::Codex => (
            SelectedAgents {
                codex: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::Cursor => (
            SelectedAgents {
                cursor: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::Opencode => (
            SelectedAgents {
                opencode: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::Gemini => (
            SelectedAgents {
                gemini: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::Both => (
            SelectedAgents {
                claude: true,
                codex: true,
                ..Default::default()
            },
            Vec::new(),
        ),
        Agent::All => (
            SelectedAgents {
                claude: true,
                codex: true,
                cursor: true,
                opencode: true,
                gemini: true,
            },
            Vec::new(),
        ),
    }
}

/// Inspect everything before writing. The app shows these exact contents.
pub fn preview(path: &Path, agent: Agent, command: &str, allow_claude: bool) -> Result<Setup> {
    preview_for_database(path, agent, command, allow_claude, None)
}

/// Preview the project instructions and, when requested, the exact MCP files
/// owned by Review Desk. MCP setup is opt-in so existing init callers keep the
/// v0.6.0 behavior. When `remove_mcp` is true, only MCP removal steps are
/// planned so instruction files and hooks are left untouched.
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
    if remove_mcp {
        let root = validate_common_inputs(path, command, database)?;
        let (selected, detected_agents) = resolve_agents(&root, agent);
        let mut steps = Vec::new();
        push_mcp_steps(&mut steps, &root, selected, command, database, true)?;
        return Ok(Setup {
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
            mcp,
            remove_mcp,
            detected_agents,
        });
    }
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
    if mcp {
        let root = Path::new(&setup.repo_root);
        let (selected, _) = resolve_agents(root, agent);
        push_mcp_steps(&mut setup.steps, root, selected, command, database, false)?;
    }
    Ok(setup)
}

fn push_mcp_steps(
    steps: &mut Vec<Step>,
    root: &Path,
    selected: SelectedAgents,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<()> {
    let files = mcp_files(root, selected, command, database, remove)?;
    for (file, outcome) in files {
        if outcome.action == Action::Skipped {
            return Err(format!("{}: {}", file.display(), outcome.detail).into());
        }
        steps.push(Step {
            path: file.to_str().ok_or("Setup path is not UTF-8")?.to_owned(),
            before: read(&file)?,
            after: outcome.text,
            action: outcome.action,
            detail: outcome.detail,
        });
    }
    Ok(())
}

fn validate_common_inputs(path: &Path, command: &str, database: Option<&str>) -> Result<PathBuf> {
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
    Ok(root)
}

/// Validate a repository-local file (including every intermediate parent
/// directory inside `root`) before reading or planning writes. Symlinks must
/// resolve strictly inside `root`, and leaf targets must be regular files.
fn validate_repo_file(root: &Path, file: &Path) -> Result<PathBuf> {
    use std::path::Component;

    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let rel = file
        .strip_prefix(root)
        .or_else(|_| file.strip_prefix(&canonical_root))
        .map_err(|_| {
            format!(
                "{} links outside this project; update it manually",
                file.display()
            )
        })?;

    let mut components: Vec<&std::ffi::OsStr> = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => components.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "{} links outside this project; update it manually",
                    file.display()
                )
                .into());
            }
        }
    }
    let Some((leaf, parents)) = components.split_last() else {
        return Err(format!("{} is not a regular file", file.display()).into());
    };

    let mut current = canonical_root.clone();
    let mut traversed_symlink = false;
    for (index, part) in parents.iter().enumerate() {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = fs::canonicalize(&current).map_err(|_| {
                    format!(
                        "{} links outside this project or to a missing target; update it manually",
                        file.display()
                    )
                })?;
                if !target.starts_with(&canonical_root) {
                    return Err(format!(
                        "{} links outside this project; update it manually",
                        file.display()
                    )
                    .into());
                }
                if !fs::metadata(&target)?.is_dir() {
                    return Err(format!("{} is not a directory", current.display()).into());
                }
                current = target;
                traversed_symlink = true;
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(format!("{} is not a directory", current.display()).into());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if traversed_symlink {
                    for remaining in &parents[index + 1..] {
                        current.push(remaining);
                    }
                    current.push(leaf);
                    return Ok(current);
                }
                return Ok(file.to_path_buf());
            }
            Err(error) => return Err(error.into()),
        }
    }

    current.push(leaf);
    match fs::symlink_metadata(&current) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = fs::canonicalize(&current).map_err(|_| {
                format!(
                    "{} links outside this project or to a missing target; update it manually",
                    file.display()
                )
            })?;
            if !target.starts_with(&canonical_root) {
                return Err(format!(
                    "{} links outside this project; update it manually",
                    file.display()
                )
                .into());
            }
            if !fs::metadata(&target)?.is_file() {
                return Err(format!("{} is not a regular file", file.display()).into());
            }
            Ok(target)
        }
        Ok(meta) if meta.is_file() => Ok(if traversed_symlink {
            current
        } else {
            file.to_path_buf()
        }),
        Ok(_) => Err(format!("{} is not a regular file", file.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(if traversed_symlink {
            current
        } else {
            file.to_path_buf()
        }),
        Err(error) => Err(error.into()),
    }
}

/// Validate a user-level configuration file outside the repository (such as
/// `~/.codex/config.toml`). Rejects broken symlinks and non-regular files while
/// allowing normal user-owned files and valid symlinks to regular files.
fn validate_config_file(file: &Path) -> Result<PathBuf> {
    match fs::symlink_metadata(file) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = fs::canonicalize(file).map_err(|_| {
                format!("{} is a broken symlink; update it manually", file.display())
            })?;
            if !fs::metadata(&target)?.is_file() {
                return Err(format!("{} does not point to a regular file", file.display()).into());
            }
            Ok(target)
        }
        Ok(meta) if meta.is_file() => Ok(file.to_path_buf()),
        Ok(_) => Err(format!("{} is not a regular file", file.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = file.parent() {
                match fs::symlink_metadata(parent) {
                    Ok(_) => {
                        let parent_meta = fs::metadata(parent).map_err(|_| {
                            format!("{} is not an accessible directory", parent.display())
                        })?;
                        if !parent_meta.is_dir() {
                            return Err(format!("{} is not a directory", parent.display()).into());
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(file.to_path_buf())
        }
        Err(error) => Err(error.into()),
    }
}

fn validate_step_path(repo_root: &Path, path: &Path) -> Result<()> {
    let canonical_root = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    if path.starts_with(repo_root) || path.starts_with(&canonical_root) {
        validate_repo_file(repo_root, path)?;
    } else {
        validate_config_file(path)?;
    }
    Ok(())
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
    let root = validate_common_inputs(path, command, database)?;
    let (selected, detected_agents) = resolve_agents(&root, agent);
    if allow_claude && (!selected.claude || command != "review-desk" || database.is_some()) {
        return Err(
            "--allow-claude requires Claude instructions, the review-desk command on PATH, and the default database"
                .into(),
        );
    }
    if require_approval && !selected.claude {
        return Err(
            "--require-approval installs Claude Code hooks; choose --agent claude, both, all, or a repo/environment with Claude detected"
                .into(),
        );
    }
    if require_approval && cfg!(windows) {
        return Err("--require-approval is not available on Windows yet".into());
    }
    let shell_command = setup_command(command, database);
    let guide = AGENT_GUIDE.replace("review-desk ", &format!("{shell_command} "));
    #[cfg(windows)]
    let guide = guide.replace(" \\\n", " `\n");
    let mut files = instruction_files(&root, selected, &guide)?;
    if allow_claude || require_approval {
        let settings = validate_config_file(&claude_settings()?)?;
        let hooks = require_approval.then(|| approval_hooks(command, database));
        let outcome = claude_settings_update(&settings, allow_claude, hooks.as_ref())?;
        files.push((settings, outcome));
    }
    let canonical_root = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    let mut steps = Vec::new();
    for (file, outcome) in files {
        if outcome.action == Action::Skipped {
            return Err(format!("{}: {}", file.display(), outcome.detail).into());
        }
        let target = if file.starts_with(&root) || file.starts_with(&canonical_root) {
            validate_repo_file(&root, &file)?
        } else {
            validate_config_file(&file)?
        };
        let target_canonical = fs::canonicalize(&target).ok();
        if steps.iter().any(|step: &Step| {
            step.path == target.to_string_lossy()
                || (target_canonical.is_some()
                    && fs::canonicalize(&step.path).ok() == target_canonical)
        }) {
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
        detected_agents,
    })
}

const MCP_START: &str = "# review-desk: MCP configuration";
const MCP_END: &str = "# /review-desk MCP configuration";

fn mcp_files(
    root: &Path,
    selected: SelectedAgents,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<Vec<(PathBuf, Outcome)>> {
    let mut files = Vec::new();
    if selected.claude {
        let path = validate_repo_file(root, &root.join(".mcp.json"))?;
        let outcome = json_mcp_servers_update(
            &path,
            root,
            command,
            database,
            remove,
            "Claude Code",
            ".mcp.json",
        )?;
        files.push((path, outcome));
    }
    if selected.codex {
        let path = validate_config_file(&codex_config()?)?;
        let outcome = codex_mcp_update(&path, root, command, database, remove)?;
        files.push((path, outcome));
    }
    if selected.cursor {
        let path = validate_repo_file(root, &root.join(".cursor").join("mcp.json"))?;
        let outcome = json_mcp_servers_update(
            &path,
            root,
            command,
            database,
            remove,
            "Cursor",
            ".cursor/mcp.json",
        )?;
        files.push((path, outcome));
    }
    if selected.opencode {
        let path = validate_repo_file(root, &root.join("opencode.json"))?;
        let outcome = opencode_mcp_update(&path, root, command, database, remove)?;
        files.push((path, outcome));
    }
    if selected.gemini {
        let path = validate_repo_file(root, &root.join(".gemini").join("settings.json"))?;
        let outcome = json_mcp_servers_update(
            &path,
            root,
            command,
            database,
            remove,
            "Gemini CLI",
            ".gemini/settings.json",
        )?;
        files.push((path, outcome));
    }
    Ok(files)
}

fn mcp_command_args(
    roots: &[String],
    command: &str,
    database: Option<&str>,
) -> (String, Vec<String>) {
    let mut args = vec!["mcp".to_owned()];
    for root in roots {
        args.push("--repo-root".to_owned());
        args.push(root.clone());
    }
    if let Some(database) = database {
        args.push("--db".to_owned());
        args.push(database.to_owned());
    }
    (command.to_owned(), args)
}

fn is_review_desk_mcp_args(args: &[&str]) -> bool {
    if args.first().copied() != Some("mcp") {
        return false;
    }
    let mut has_repo_root = false;
    let mut index = 1;
    while index < args.len() {
        match args[index] {
            "--repo-root" => {
                if index + 1 >= args.len() {
                    return false;
                }
                has_repo_root = true;
                index += 2;
            }
            "--db" => {
                if index + 1 >= args.len() {
                    return false;
                }
                index += 2;
            }
            _ => return false,
        }
    }
    has_repo_root
}

/// Returns true only when an existing JSON `mcpServers.review-desk` entry
/// has the exact shape produced by Review Desk (`command` + `args` starting
/// with `"mcp"` and containing at least one `--repo-root <path>`, plus optional
/// `--db <path>`, and no unexpected extra keys).
fn is_review_desk_mcp_entry(entry: &Value) -> bool {
    let Some(map) = entry.as_object() else {
        return false;
    };
    if map.len() != 2 {
        return false;
    }
    let Some(command) = map.get("command").and_then(Value::as_str) else {
        return false;
    };
    if command.trim().is_empty() {
        return false;
    }
    let Some(args) = map.get("args").and_then(Value::as_array) else {
        return false;
    };
    let Some(args) = args.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
        return false;
    };
    is_review_desk_mcp_args(&args)
}

/// Returns true only when an existing OpenCode `opencode.json` `review-desk`
/// MCP entry has the exact shape produced by Review Desk (`type: "local"` +
/// `command: [<program>, "mcp", "--repo-root", <path>, ...]` with no extra keys).
fn is_review_desk_opencode_mcp_entry(entry: &Value) -> bool {
    let Some(map) = entry.as_object() else {
        return false;
    };
    if map.len() != 2 {
        return false;
    }
    if map.get("type").and_then(Value::as_str) != Some("local") {
        return false;
    }
    let Some(command) = map.get("command").and_then(Value::as_array) else {
        return false;
    };
    let Some(parts) = command
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let Some((program, args)) = parts.split_first() else {
        return false;
    };
    if program.trim().is_empty() {
        return false;
    }
    is_review_desk_mcp_args(args)
}

fn json_mcp_servers_update(
    path: &Path,
    root: &Path,
    command: &str,
    database: Option<&str>,
    remove: bool,
    agent_label: &str,
    file_label: &str,
) -> Result<Outcome> {
    let original_opt = read(path)?;
    let exists = original_opt.is_some();
    let original = original_opt.unwrap_or_default();
    if remove && original.trim().is_empty() {
        return Ok(Outcome::new(
            Action::Unchanged,
            "no Review Desk MCP configuration",
            None,
        ));
    }
    let mut value = if original.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str::<Value>(&original)
            .map_err(|error| format!("{} is not valid JSON ({error})", path.display()))?
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| format!("{} must contain a JSON object", path.display()))?;
    let existing = object
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("review-desk"))
        .cloned();
    if remove {
        let Some(existing) = existing.as_ref() else {
            return Ok(Outcome::new(
                Action::Unchanged,
                "no Review Desk MCP configuration",
                None,
            ));
        };
        if !is_review_desk_mcp_entry(existing) {
            return Ok(Outcome::new(
                Action::Skipped,
                &format!(
                    "existing {agent_label} review-desk MCP entry is not the Review Desk setup; left unchanged"
                ),
                None,
            ));
        }
        if let Some(servers) = object.get_mut("mcpServers").and_then(Value::as_object_mut) {
            servers.remove("review-desk");
            if servers.is_empty() {
                object.remove("mcpServers");
            }
        }
        if object.is_empty() {
            return Ok(Outcome::new(
                Action::Removed,
                &format!("remove empty {file_label}"),
                None,
            ));
        }
        let mut text = serde_json::to_string_pretty(&value)?;
        text.push('\n');
        return Ok(Outcome::new(
            Action::Updated,
            "removed Review Desk MCP configuration",
            Some(text),
        ));
    }

    let root_str = root
        .to_str()
        .ok_or("Repository path is not UTF-8")?
        .to_owned();
    let (program, args) = mcp_command_args(&[root_str], command, database);
    let expected = serde_json::json!({"command": program, "args": args});
    if let Some(existing) = existing.as_ref() {
        if existing == &expected {
            return Ok(Outcome::new(
                Action::Unchanged,
                &format!("{agent_label} MCP is configured"),
                None,
            ));
        }
        if !is_review_desk_mcp_entry(existing) {
            return Ok(Outcome::new(
                Action::Skipped,
                &format!(
                    "existing {agent_label} review-desk MCP entry is not owned by Review Desk; update it manually"
                ),
                None,
            ));
        }
    }
    let servers = object
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("mcpServers must be an object")?;
    servers.insert("review-desk".to_owned(), expected);
    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    if text == original {
        return Ok(Outcome::new(
            Action::Unchanged,
            &format!("{agent_label} MCP is configured"),
            None,
        ));
    }
    Ok(Outcome::new(
        if exists {
            Action::Updated
        } else {
            Action::Created
        },
        &format!("configured {agent_label} MCP"),
        Some(text),
    ))
}

fn opencode_mcp_update(
    path: &Path,
    root: &Path,
    command: &str,
    database: Option<&str>,
    remove: bool,
) -> Result<Outcome> {
    let original_opt = read(path)?;
    let exists = original_opt.is_some();
    let original = original_opt.unwrap_or_default();
    if remove && original.trim().is_empty() {
        return Ok(Outcome::new(
            Action::Unchanged,
            "no Review Desk MCP configuration",
            None,
        ));
    }
    let mut value = if original.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str::<Value>(&original)
            .map_err(|error| format!("{} is not valid JSON ({error})", path.display()))?
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| format!("{} must contain a JSON object", path.display()))?;

    let mcp_obj = match object.get("mcp") {
        Some(Value::Object(map)) => Some(map),
        Some(_) => return Err(format!("{} mcp must be a JSON object", path.display()).into()),
        None => None,
    };
    let direct_existing = mcp_obj.and_then(|mcp| mcp.get("review-desk")).cloned();
    let nested_existing = mcp_obj
        .and_then(|mcp| mcp.get("servers"))
        .and_then(Value::as_object)
        .and_then(|servers| servers.get("review-desk"))
        .cloned();
    let has_servers_container = mcp_obj
        .and_then(|mcp| mcp.get("servers"))
        .is_some_and(Value::is_object);

    if remove {
        if direct_existing.is_none() && nested_existing.is_none() {
            return Ok(Outcome::new(
                Action::Unchanged,
                "no Review Desk MCP configuration",
                None,
            ));
        }
        if direct_existing
            .as_ref()
            .is_some_and(|entry| !is_review_desk_opencode_mcp_entry(entry))
            || nested_existing
                .as_ref()
                .is_some_and(|entry| !is_review_desk_opencode_mcp_entry(entry))
        {
            return Ok(Outcome::new(
                Action::Skipped,
                "existing OpenCode review-desk MCP entry is not the Review Desk setup; left unchanged",
                None,
            ));
        }
        if let Some(mcp) = object.get_mut("mcp").and_then(Value::as_object_mut) {
            mcp.remove("review-desk");
            if let Some(servers) = mcp.get_mut("servers").and_then(Value::as_object_mut) {
                servers.remove("review-desk");
                if servers.is_empty() {
                    mcp.remove("servers");
                }
            }
            if mcp.is_empty() {
                object.remove("mcp");
            }
        }
        if object.is_empty() {
            return Ok(Outcome::new(
                Action::Removed,
                "remove empty opencode.json",
                None,
            ));
        }
        let mut text = serde_json::to_string_pretty(&value)?;
        text.push('\n');
        return Ok(Outcome::new(
            Action::Updated,
            "removed Review Desk MCP configuration",
            Some(text),
        ));
    }

    if direct_existing.is_some() && nested_existing.is_some() {
        return Ok(Outcome::new(
            Action::Skipped,
            "opencode.json defines review-desk under both mcp and mcp.servers; update it manually",
            None,
        ));
    }

    let root_str = root
        .to_str()
        .ok_or("Repository path is not UTF-8")?
        .to_owned();
    let (program, args) = mcp_command_args(&[root_str], command, database);
    let mut full_command = Vec::with_capacity(args.len() + 1);
    full_command.push(program);
    full_command.extend(args);
    let expected = serde_json::json!({"type": "local", "command": full_command});

    let use_servers_container = has_servers_container && direct_existing.is_none();
    let existing = if use_servers_container {
        nested_existing.as_ref()
    } else {
        direct_existing.as_ref()
    };
    if let Some(existing) = existing {
        if existing == &expected {
            return Ok(Outcome::new(
                Action::Unchanged,
                "OpenCode MCP is configured",
                None,
            ));
        }
        if !is_review_desk_opencode_mcp_entry(existing) {
            return Ok(Outcome::new(
                Action::Skipped,
                "existing OpenCode review-desk MCP entry is not owned by Review Desk; update it manually",
                None,
            ));
        }
    }

    let mcp = object
        .entry("mcp")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("mcp must be an object")?;
    if use_servers_container {
        let servers = mcp
            .entry("servers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or("mcp.servers must be an object")?;
        servers.insert("review-desk".to_owned(), expected);
    } else {
        mcp.insert("review-desk".to_owned(), expected);
    }

    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    if text == original {
        return Ok(Outcome::new(
            Action::Unchanged,
            "OpenCode MCP is configured",
            None,
        ));
    }
    Ok(Outcome::new(
        if exists {
            Action::Updated
        } else {
            Action::Created
        },
        "configured OpenCode MCP",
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
    let original_opt = read(path)?;
    let exists = original_opt.is_some();
    let original = original_opt.unwrap_or_default();
    let starts = original.matches(MCP_START).count();
    let ends = original.matches(MCP_END).count();
    if starts > 1 || ends > 1 || starts != ends {
        return Ok(Outcome::new(
            Action::Skipped,
            "has incomplete or duplicate Review Desk MCP markers; repair it before setup",
            None,
        ));
    }
    let block_range = match (original.find(MCP_START), original.find(MCP_END)) {
        (Some(s), Some(e_start)) => {
            if e_start < s + MCP_START.len() {
                return Ok(Outcome::new(
                    Action::Skipped,
                    "has a malformed Review Desk MCP block; repair it before setup",
                    None,
                ));
            }
            let mut e = e_start + MCP_END.len();
            if original[e..].starts_with("\r\n") {
                e += 2;
            } else if original[e..].starts_with('\n') {
                e += 1;
            }
            Some((s, e_start, e))
        }
        (None, None) => None,
        _ => unreachable!("checked starts == ends above"),
    };

    let (outside, existing) = match block_range {
        Some((s, e_start, e)) => {
            let inner = &original[s + MCP_START.len()..e_start];
            let Some(parsed) = parse_codex_managed_block(inner) else {
                return Ok(Outcome::new(
                    Action::Skipped,
                    "has an unreadable Review Desk MCP block; repair it before setup",
                    None,
                ));
            };
            let outside = format!("{}{}", &original[..s], &original[e..]);
            (outside, Some(parsed))
        }
        None => (original.clone(), None),
    };

    if has_manual_codex_review_desk_server(&outside) {
        return Ok(Outcome::new(
            Action::Skipped,
            if remove {
                "existing Codex review-desk MCP entry is not managed by Review Desk; left unchanged"
            } else {
                "existing Codex review-desk MCP entry is not managed by Review Desk; update it manually"
            },
            None,
        ));
    }

    let root_str = root
        .to_str()
        .ok_or("Repository path is not UTF-8")?
        .to_owned();
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());

    if remove {
        let Some(existing) = existing else {
            return Ok(Outcome::new(
                Action::Unchanged,
                "no Review Desk MCP configuration",
                None,
            ));
        };
        let removed_any = existing
            .roots
            .iter()
            .any(|stored| same_repo_root(stored, &root_str, &canonical_root));
        if !removed_any {
            return Ok(Outcome::new(
                Action::Unchanged,
                "no Review Desk MCP configuration for this repository",
                None,
            ));
        }
        let remaining_roots = dedup_roots(
            existing
                .roots
                .into_iter()
                .filter(|stored| !same_repo_root(stored, &root_str, &canonical_root)),
        );
        if remaining_roots.is_empty() {
            return Ok(if outside == original {
                Outcome::new(Action::Unchanged, "no Review Desk MCP configuration", None)
            } else {
                Outcome::new(
                    Action::Updated,
                    "removed Review Desk MCP configuration",
                    Some(outside),
                )
            });
        }
        let (program, args) = mcp_command_args(
            &remaining_roots,
            &existing.command,
            existing.database.as_deref(),
        );
        let block = render_codex_mcp_block(&program, &args);
        let (s, _, e) = block_range.expect("existing implies block_range");
        let updated = format!("{}{block}{}", &original[..s], &original[e..]);
        return Ok(if updated == original {
            Outcome::new(Action::Unchanged, "Codex MCP is configured", None)
        } else {
            Outcome::new(
                Action::Updated,
                "removed this repository from Codex MCP configuration",
                Some(updated),
            )
        });
    }

    let mut merged_roots = match existing {
        Some(existing) => dedup_roots(existing.roots),
        None => Vec::new(),
    };
    if !merged_roots
        .iter()
        .any(|stored| same_repo_root(stored, &root_str, &canonical_root))
    {
        merged_roots.push(root_str);
    }
    let (program, args) = mcp_command_args(&merged_roots, command, database);
    let block = render_codex_mcp_block(&program, &args);
    let updated = match block_range {
        Some((s, _, e)) => format!("{}{block}{}", &original[..s], &original[e..]),
        None => {
            let mut out = original.clone();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&block);
            out
        }
    };
    if updated == original {
        return Ok(Outcome::new(
            Action::Unchanged,
            "Codex MCP is configured",
            None,
        ));
    }
    Ok(Outcome::new(
        if exists {
            Action::Updated
        } else {
            Action::Created
        },
        "configured Codex MCP",
        Some(updated),
    ))
}

struct ManagedCodexConfig {
    command: String,
    roots: Vec<String>,
    database: Option<String>,
}

fn same_repo_root(stored: &str, target_str: &str, canonical_target: &Path) -> bool {
    if stored == target_str {
        return true;
    }
    fs::canonicalize(stored).is_ok_and(|path| path == canonical_target)
}

fn dedup_roots(roots: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for root in roots {
        let canonical = fs::canonicalize(&root).ok();
        let duplicate = out.iter().any(|existing| {
            existing == &root
                || (canonical.is_some() && fs::canonicalize(existing).ok() == canonical)
        });
        if !duplicate {
            out.push(root);
        }
    }
    out
}

fn render_codex_mcp_block(program: &str, args: &[String]) -> String {
    format!(
        "{MCP_START}\n[mcp_servers.review-desk]\ncommand = {}\nargs = {}\n{MCP_END}\n",
        toml_string(program),
        toml_string_array(args),
    )
}

/// Encode `value` as a valid TOML v1.0.0 basic string (`"..."`).
/// Passes valid non-ASCII UTF-8 directly without Rust `{:?}`'s invalid `\u{...}` escapes.
fn toml_string(value: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\u{0008}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{000C}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) <= 0x1F || c == '\u{007F}' => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn toml_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&toml_string(item));
    }
    out.push(']');
    out
}

fn skip_inline_ws(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while matches!(chars.peek(), Some(' ' | '\t')) {
        chars.next();
    }
}

fn skip_ws_and_comments(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    loop {
        while matches!(chars.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            chars.next();
        }
        if chars.peek() == Some(&'#') {
            for ch in chars.by_ref() {
                if ch == '\n' {
                    break;
                }
            }
        } else {
            break;
        }
    }
}

fn parse_hex_scalar(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    digits: usize,
) -> Option<char> {
    let mut hex = String::with_capacity(digits);
    for _ in 0..digits {
        hex.push(chars.next()?);
    }
    let code = u32::from_str_radix(&hex, 16).ok()?;
    char::from_u32(code)
}

fn parse_toml_basic_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'b' => out.push('\u{0008}'),
                't' => out.push('\t'),
                'n' => out.push('\n'),
                'f' => out.push('\u{000C}'),
                'r' => out.push('\r'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                // Accept escapes written by older v0.7.0 Rust `{:?}` formatting.
                '\'' => out.push('\''),
                '0' => out.push('\0'),
                'u' => {
                    if chars.peek() == Some(&'{') {
                        chars.next();
                        let mut hex = String::new();
                        loop {
                            let c = chars.next()?;
                            if c == '}' {
                                break;
                            }
                            hex.push(c);
                        }
                        if hex.is_empty() || hex.len() > 6 {
                            return None;
                        }
                        let code = u32::from_str_radix(&hex, 16).ok()?;
                        out.push(char::from_u32(code)?);
                    } else {
                        out.push(parse_hex_scalar(chars, 4)?);
                    }
                }
                'U' => out.push(parse_hex_scalar(chars, 8)?),
                _ => return None,
            },
            '\n' | '\r' => return None,
            other => out.push(other),
        }
    }
    None
}

fn parse_toml_literal_string(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<String> {
    if chars.next()? != '\'' {
        return None;
    }
    let mut out = String::new();
    for ch in chars.by_ref() {
        match ch {
            '\'' => return Some(out),
            '\n' | '\r' => return None,
            other => out.push(other),
        }
    }
    None
}

fn parse_toml_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    match chars.peek()? {
        '"' => parse_toml_basic_string(chars),
        '\'' => parse_toml_literal_string(chars),
        _ => None,
    }
}

fn parse_toml_string_array(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<Vec<String>> {
    skip_ws_and_comments(chars);
    if chars.next()? != '[' {
        return None;
    }
    let mut items = Vec::new();
    loop {
        skip_ws_and_comments(chars);
        if chars.peek() == Some(&']') {
            chars.next();
            return Some(items);
        }
        items.push(parse_toml_string(chars)?);
        skip_ws_and_comments(chars);
        match chars.peek() {
            Some(&',') => {
                chars.next();
            }
            Some(&']') => {
                chars.next();
                return Some(items);
            }
            _ => return None,
        }
    }
}

fn parse_toml_key_path(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<Vec<String>> {
    let mut keys = Vec::new();
    loop {
        skip_inline_ws(chars);
        let key = match chars.peek()? {
            '"' => parse_toml_basic_string(chars)?,
            '\'' => parse_toml_literal_string(chars)?,
            _ => {
                let mut bare = String::new();
                while let Some(&ch) = chars.peek() {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                        bare.push(ch);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if bare.is_empty() {
                    return None;
                }
                bare
            }
        };
        keys.push(key);
        skip_inline_ws(chars);
        if chars.peek() == Some(&'.') {
            chars.next();
        } else {
            break;
        }
    }
    Some(keys)
}

fn parse_codex_managed_block(inner: &str) -> Option<ManagedCodexConfig> {
    let mut chars = inner.chars().peekable();
    skip_ws_and_comments(&mut chars);
    if chars.next()? != '[' {
        return None;
    }
    let header = parse_toml_key_path(&mut chars)?;
    skip_inline_ws(&mut chars);
    if chars.next()? != ']' {
        return None;
    }
    if header.len() != 2 || header[0] != "mcp_servers" || header[1] != "review-desk" {
        return None;
    }
    skip_inline_ws(&mut chars);
    if chars.peek() == Some(&'#') {
        for ch in chars.by_ref() {
            if ch == '\n' {
                break;
            }
        }
    } else if !matches!(chars.peek(), Some('\r' | '\n') | None) {
        return None;
    }

    let mut command: Option<String> = None;
    let mut args: Option<Vec<String>> = None;
    loop {
        skip_ws_and_comments(&mut chars);
        if chars.peek().is_none() {
            break;
        }
        let key = parse_toml_key_path(&mut chars)?;
        if key.len() != 1 {
            return None;
        }
        skip_inline_ws(&mut chars);
        if chars.next()? != '=' {
            return None;
        }
        skip_inline_ws(&mut chars);
        match key[0].as_str() {
            "command" if command.is_none() => {
                command = Some(parse_toml_string(&mut chars)?);
            }
            "args" if args.is_none() => {
                args = Some(parse_toml_string_array(&mut chars)?);
            }
            _ => return None,
        }
        skip_inline_ws(&mut chars);
        if chars.peek() == Some(&'#') {
            for ch in chars.by_ref() {
                if ch == '\n' {
                    break;
                }
            }
        } else if matches!(chars.peek(), Some('\r' | '\n') | None) {
            if chars.peek() == Some(&'\r') {
                chars.next();
            }
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
        } else {
            return None;
        }
    }

    let command = command?;
    let args = args?;
    if command.trim().is_empty() || args.first().map(String::as_str) != Some("mcp") {
        return None;
    }
    let mut roots = Vec::new();
    let mut database = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--repo-root" => {
                let value = args.get(index + 1)?;
                roots.push(value.clone());
                index += 2;
            }
            "--db" => {
                let value = args.get(index + 1)?;
                database = Some(value.clone());
                index += 2;
            }
            _ => return None,
        }
    }
    if roots.is_empty() {
        return None;
    }
    Some(ManagedCodexConfig {
        command,
        roots,
        database,
    })
}

fn is_codex_review_desk_path(keys: &[String]) -> bool {
    keys.len() >= 2 && keys[0] == "mcp_servers" && keys[1] == "review-desk"
}

fn scan_toml_multiline_state(line: &str, mut state: Option<&'static str>) -> Option<&'static str> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(delim) = state {
            if delim == "\"\"\"" && bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i..].starts_with(delim.as_bytes()) {
                let quote = delim.as_bytes()[0];
                i += 3;
                while i < bytes.len() && bytes[i] == quote {
                    i += 1;
                }
                state = None;
            } else {
                i += 1;
            }
            continue;
        }
        match bytes[i] {
            b'#' => break,
            b'"' => {
                if bytes[i..].starts_with(b"\"\"\"") {
                    state = Some("\"\"\"");
                    i += 3;
                } else {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\\' {
                            i += 2;
                        } else if bytes[i] == b'"' {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                }
            }
            b'\'' => {
                if bytes[i..].starts_with(b"'''") {
                    state = Some("'''");
                    i += 3;
                } else {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\'' {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                }
            }
            _ => i += 1,
        }
    }
    state
}

/// Detect any pre-existing `[mcp_servers.review-desk]`, `[mcp_servers."review-desk"]`,
/// `[mcp_servers.'review-desk']`, subtable, or dotted/inline key defining
/// `mcp_servers.review-desk` outside Review Desk's managed markers.
fn has_manual_codex_review_desk_server(text: &str) -> bool {
    let mut multiline: Option<&'static str> = None;
    let mut current_table: Vec<String> = Vec::new();
    for line in text.lines() {
        if multiline.is_some() {
            multiline = scan_toml_multiline_state(line, multiline);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(after_open) = trimmed.strip_prefix('[') {
            let (is_array, rest) = match after_open.strip_prefix('[') {
                Some(rest) => (true, rest),
                None => (false, after_open),
            };
            let mut chars = rest.chars().peekable();
            if let Some(keys) = parse_toml_key_path(&mut chars) {
                skip_inline_ws(&mut chars);
                let closed = if is_array {
                    chars.next() == Some(']') && chars.next() == Some(']')
                } else {
                    chars.next() == Some(']')
                };
                if closed {
                    if is_codex_review_desk_path(&keys) {
                        return true;
                    }
                    current_table = keys;
                    continue;
                }
            }
        }
        let mut chars = trimmed.chars().peekable();
        if let Some(keys) = parse_toml_key_path(&mut chars) {
            skip_inline_ws(&mut chars);
            if chars.peek() == Some(&'=') {
                let mut full = current_table.clone();
                full.extend(keys);
                if is_codex_review_desk_path(&full) {
                    return true;
                }
            }
        }
        multiline = scan_toml_multiline_state(line, multiline);
    }
    false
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
    let repo_root = Path::new(&current.repo_root);
    for step in &current.steps {
        let path = Path::new(&step.path);
        if step.action == Action::Removed {
            validate_step_path(repo_root, path)?;
            if read(path)? != step.before {
                return Err(format!(
                    "{} changed during setup. Preview again; earlier files may already be configured.",
                    step.path
                )
                .into());
            }
            fs::remove_file(path).map_err(|error| {
                format!(
                    "Cannot remove {}: {error}. Earlier setup files may already be configured; rerun setup to continue.",
                    step.path
                )
            })?;
        } else if let Some(text) = &step.after {
            validate_step_path(repo_root, path)?;
            if read(path)? != step.before {
                return Err(format!(
                    "{} changed during setup. Preview again; earlier files may already be configured.",
                    step.path
                )
                .into());
            }
            write(path, text)?;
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

fn instruction_files(
    root: &Path,
    selected: SelectedAgents,
    guide: &str,
) -> Result<Vec<(PathBuf, Outcome)>> {
    let claude = root.join("CLAUDE.md");
    let agents = root.join("AGENTS.md");
    let wants_agents_md = selected.codex || selected.opencode;
    let mut out = Vec::new();
    let mut configured_agents_path: Option<PathBuf> = None;

    match (selected.claude, wants_agents_md) {
        (false, true) => {
            let agents = validate_repo_file(root, &agents)?;
            let agents_text = read(&agents)?;
            configured_agents_path = Some(agents.clone());
            out.push((agents, instruction(agents_text.as_deref(), guide)));
        }
        (true, false) => {
            let claude = validate_repo_file(root, &claude)?;
            let claude_text = read(&claude)?;
            out.push((claude, instruction(claude_text.as_deref(), guide)));
        }
        (true, true) => {
            let claude = validate_repo_file(root, &claude)?;
            let agents = validate_repo_file(root, &agents)?;
            let claude_text = read(&claude)?;
            let agents_text = read(&agents)?;
            configured_agents_path = Some(agents.clone());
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
        }
        (false, false) => {}
    }

    if selected.cursor {
        let cursor_rule = validate_repo_file(
            root,
            &root.join(".cursor").join("rules").join("review-desk.mdc"),
        )?;
        let cursor_text = read(&cursor_rule)?;
        out.push((
            cursor_rule,
            cursor_rule_outcome(cursor_text.as_deref(), guide),
        ));
    }

    if selected.gemini {
        let gemini = validate_repo_file(root, &root.join("GEMINI.md"))?;
        let gemini_text = read(&gemini)?;
        let outcome = match (gemini_text.as_deref(), configured_agents_path.as_ref()) {
            (Some(text), Some(agents_path)) => {
                let same_file = fs::canonicalize(&gemini).ok()
                    == fs::canonicalize(agents_path).ok()
                    && fs::canonicalize(&gemini).is_ok();
                let imports = text.lines().any(|line| line.trim() == IMPORT);
                if imports || same_file {
                    let detail = if same_file {
                        "same file as AGENTS.md"
                    } else {
                        "imports AGENTS.md"
                    };
                    Outcome::new(Action::Unchanged, detail, None)
                } else {
                    with_instructions(text, guide)
                }
            }
            (text, _) => instruction(text, guide),
        };
        out.push((gemini, outcome));
    }

    Ok(out)
}

fn cursor_rule_outcome(text: Option<&str>, guide: &str) -> Outcome {
    match text {
        Some(text) => with_instructions(text, guide),
        None => Outcome::new(
            Action::Created,
            "Cursor project rule",
            Some(format!("{CURSOR_RULE_FRONTMATTER}\n{}", block(guide))),
        ),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn toml_string_escapes_control_chars_and_preserves_utf8() {
        let input = "/Users/josé/日本語/a\"b\\c\td\ne\rf\u{0008}g\u{000C}h\u{0007}i\u{007F}";
        let encoded = toml_string(input);
        assert!(
            !encoded.contains("\\u{"),
            "must not emit Rust debug escapes: {encoded}"
        );
        assert!(encoded.contains("josé/日本語"), "encoded: {encoded}");
        assert!(encoded.contains("\\\""), "encoded: {encoded}");
        assert!(encoded.contains("\\\\"), "encoded: {encoded}");
        assert!(encoded.contains("\\t"), "encoded: {encoded}");
        assert!(encoded.contains("\\n"), "encoded: {encoded}");
        assert!(encoded.contains("\\r"), "encoded: {encoded}");
        assert!(encoded.contains("\\b"), "encoded: {encoded}");
        assert!(encoded.contains("\\f"), "encoded: {encoded}");
        assert!(encoded.contains("\\u0007"), "encoded: {encoded}");
        assert!(encoded.contains("\\u007F"), "encoded: {encoded}");

        let mut chars = encoded.chars().peekable();
        let decoded = parse_toml_basic_string(&mut chars).expect("valid TOML string");
        assert_eq!(decoded, input);
        assert_eq!(chars.next(), None);
    }

    #[test]
    fn action_removed_serializes_and_labels_as_removed() {
        assert_eq!(Action::Removed.label(), "removed");
        assert_eq!(
            serde_json::to_string(&Action::Removed).unwrap(),
            "\"removed\""
        );
        assert_eq!(
            serde_json::from_str::<Action>("\"removed\"").unwrap(),
            Action::Removed
        );
    }

    #[test]
    fn ownership_check_accepts_review_desk_entries_and_rejects_foreign_ones() {
        assert!(is_review_desk_mcp_entry(&json!({
            "command": "review-desk",
            "args": ["mcp", "--repo-root", "/repo"]
        })));
        assert!(is_review_desk_mcp_entry(&json!({
            "command": "/Applications/Review Desk.app/Contents/MacOS/review-desk",
            "args": ["mcp", "--repo-root", "/repo", "--db", "/tmp/reviews.db"]
        })));
        assert!(!is_review_desk_mcp_entry(&json!({
            "command": "user-owned",
            "args": []
        })));
        assert!(!is_review_desk_mcp_entry(&json!({
            "command": "review-desk",
            "args": ["mcp"]
        })));
        assert!(!is_review_desk_mcp_entry(&json!({
            "command": "review-desk",
            "args": ["mcp", "--repo-root"]
        })));
        assert!(!is_review_desk_mcp_entry(&json!({
            "command": "review-desk",
            "args": ["mcp", "--repo-root", "/repo"],
            "env": {"CUSTOM": "1"}
        })));
        assert!(!is_review_desk_mcp_entry(&json!({
            "command": "review-desk",
            "args": ["mcp", "--repo-root", "/repo", "--timeout-ms", "60000"]
        })));

        assert!(is_review_desk_opencode_mcp_entry(&json!({
            "type": "local",
            "command": ["review-desk", "mcp", "--repo-root", "/repo"]
        })));
        assert!(is_review_desk_opencode_mcp_entry(&json!({
            "type": "local",
            "command": ["/usr/local/bin/review-desk", "mcp", "--repo-root", "/repo", "--db", "/tmp/reviews.db"]
        })));
        assert!(!is_review_desk_opencode_mcp_entry(&json!({
            "type": "remote",
            "command": ["review-desk", "mcp", "--repo-root", "/repo"]
        })));
        assert!(!is_review_desk_opencode_mcp_entry(&json!({
            "type": "local",
            "command": ["review-desk", "mcp", "--repo-root", "/repo"],
            "environment": {"CUSTOM": "1"}
        })));
        assert!(!is_review_desk_opencode_mcp_entry(&json!({
            "type": "local",
            "command": ["user-owned"]
        })));
    }

    #[test]
    fn detects_manual_codex_review_desk_server_variants_without_false_positives() {
        assert!(has_manual_codex_review_desk_server(
            "[mcp_servers.review-desk]\ncommand = \"custom\"\n"
        ));
        assert!(has_manual_codex_review_desk_server(
            "[mcp_servers.\"review-desk\"]\ncommand = \"custom\"\n"
        ));
        assert!(has_manual_codex_review_desk_server(
            "[mcp_servers.'review-desk'] # manual\ncommand = \"custom\"\n"
        ));
        assert!(has_manual_codex_review_desk_server(
            "[mcp_servers.review-desk.env]\nFOO = \"bar\"\n"
        ));
        assert!(has_manual_codex_review_desk_server(
            "[mcp_servers]\nreview-desk = { command = \"custom\" }\n"
        ));
        assert!(has_manual_codex_review_desk_server(
            "mcp_servers.\"review-desk\".command = \"custom\"\n"
        ));

        assert!(!has_manual_codex_review_desk_server(
            "# [mcp_servers.review-desk]\n[mcp_servers.other]\ncommand = \"other\"\n"
        ));
        assert!(!has_manual_codex_review_desk_server(
            "prompt = \"\"\"\n[mcp_servers.review-desk]\n\"\"\"\n[mcp_servers.other]\ncommand = \"other\"\n"
        ));
    }

    #[test]
    fn codex_managed_block_parser_handles_legacy_rust_debug_escapes() {
        let legacy = "\n[mcp_servers.review-desk]\ncommand = \"review-desk\"\nargs = [\"mcp\", \"--repo-root\", \"/tmp/caf\\u{e9}\"]\n";
        let parsed = parse_codex_managed_block(legacy).expect("parse legacy block");
        assert_eq!(parsed.command, "review-desk");
        assert_eq!(parsed.roots, vec!["/tmp/café"]);
        assert_eq!(parsed.database, None);
    }

    #[test]
    fn codex_reversed_markers_are_skipped_without_panicking() {
        let dir =
            std::env::temp_dir().join(format!("review-desk-codex-reversed-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let config = dir.join("config.toml");
        fs::write(&config, format!("{MCP_END}\n{MCP_START}\n")).unwrap();
        let outcome = codex_mcp_update(&config, &dir, "review-desk", None, false).unwrap();
        assert_eq!(outcome.action, Action::Skipped);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_step_path_accepts_both_raw_and_canonical_repo_paths() {
        let base = std::env::temp_dir().join(format!(
            "review-desk-validate-step-path-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let real_repo = base.join("real-repo");
        fs::create_dir_all(real_repo.join(".cursor/rules")).unwrap();
        fs::write(real_repo.join("AGENTS.md"), "# agents\n").unwrap();

        #[cfg(unix)]
        let repo_root = {
            let link_repo = base.join("link-repo");
            std::os::unix::fs::symlink(&real_repo, &link_repo).unwrap();
            link_repo
        };
        #[cfg(not(unix))]
        let repo_root = real_repo.clone();

        let canonical_root = fs::canonicalize(&repo_root).unwrap();

        // Both non-canonical (e.g. symlinked Unix root or non-verbatim Windows drive path)
        // and canonicalized paths must pass validation for existing and new nested files.
        validate_step_path(&repo_root, &repo_root.join("AGENTS.md")).unwrap();
        validate_step_path(&repo_root, &repo_root.join(".cursor/rules/review-desk.mdc")).unwrap();
        validate_step_path(&repo_root, &canonical_root.join("AGENTS.md")).unwrap();
        validate_step_path(
            &repo_root,
            &canonical_root.join(".cursor/rules/review-desk.mdc"),
        )
        .unwrap();

        let _ = fs::remove_dir_all(&base);
    }
}
