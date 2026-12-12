//! Repository configuration (`.review-desk.toml`) and network consent resolution.
//!
//! Network opt-in uses a two-layer rule:
//! - User preference (macOS `UserDefaults`, CLI `--allow-network`, or `REVIEW_DESK_ALLOW_NETWORK=1`)
//! - Repository ceiling (`.review-desk.toml`: `[providers.deadcheck] allow_network = false` forces offline-only).
use crate::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

pub const CONFIG_FILE: &str = ".review-desk.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadcheckConfig {
    /// `Some(false)` acts as an offline-only ceiling regardless of user preference.
    pub allow_network: Option<bool>,
    pub binary: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRules {
    pub require_complete_coverage: bool,
    pub block_new_critical_vulnerabilities: bool,
}

impl ApprovalRules {
    pub fn enabled(&self) -> bool {
        self.require_complete_coverage || self.block_new_critical_vulnerabilities
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoConfig {
    pub review_policy: ApprovalRules,
    pub deadcheck: DeadcheckConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkDecision {
    pub allowed: bool,
    pub enforced_offline_by_repo: bool,
    pub user_opted_in: bool,
    pub reason: String,
}

impl RepoConfig {
    // Repository edits can tighten but never weaken a captured restriction.
    pub fn restrict(&mut self, other: &Self) {
        if other.deadcheck.allow_network == Some(false) {
            self.deadcheck.allow_network = Some(false);
        }
        self.review_policy.require_complete_coverage |=
            other.review_policy.require_complete_coverage;
        self.review_policy.block_new_critical_vulnerabilities |=
            other.review_policy.block_new_critical_vulnerabilities;
    }

    /// Load `.review-desk.toml` from `repo_root` if present; missing file yields defaults.
    pub fn load(repo_root: &Path) -> Result<Self> {
        let path = repo_root.join(CONFIG_FILE);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > 64 * 1024 => {
                return Err("Expected a regular .review-desk.toml of at most 64 KiB".into());
            }
            Ok(_) => {}
        }
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        parse_toml(&text).map_err(|error| format!("Invalid {}: {error}", path.display()).into())
    }
}

/// Combine repository policy with user opt-in. `.review-desk.toml` can veto
/// network access (`allow_network = false`), never force it on without opt-in.
pub fn resolve_deadcheck_network(repo: &RepoConfig, user_allow_network: bool) -> NetworkDecision {
    if repo.deadcheck.allow_network == Some(false) {
        return NetworkDecision {
            allowed: false,
            enforced_offline_by_repo: true,
            user_opted_in: user_allow_network,
            reason: "Disabled by repository .review-desk.toml ([providers.deadcheck] allow_network = false).".into(),
        };
    }
    if user_allow_network {
        return NetworkDecision {
            allowed: true,
            enforced_offline_by_repo: false,
            user_opted_in: true,
            reason: "Package metadata lookups are enabled for this scan.".into(),
        };
    }
    NetworkDecision {
        allowed: false,
        enforced_offline_by_repo: false,
        user_opted_in: false,
        reason: "Network lookups for package metadata are off by default. Opt in via Settings → Evidence or --allow-network.".into(),
    }
}

/// Resolve user consent on the CLI: explicit `--allow-network`, `REVIEW_DESK_ALLOW_NETWORK`,
/// or the macOS `UserDefaults` key `deadcheckAllowNetwork`.
pub fn cli_user_allow_network(explicit_flag: bool) -> bool {
    if explicit_flag {
        return true;
    }
    if let Ok(value) = std::env::var("REVIEW_DESK_ALLOW_NETWORK") {
        let trimmed = value.trim();
        if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
            return true;
        }
        if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
            return false;
        }
    }
    if std::env::var_os("REVIEW_DESK_NO_USER_DEFAULTS").is_some() {
        return false;
    }
    read_macos_user_default()
}

#[cfg(target_os = "macos")]
fn read_macos_user_default() -> bool {
    // Only read the production app preference when using the regular database.
    let domain = if std::env::var_os("REVIEW_DESK_DB").is_some() {
        "io.github.tmwakalasya.ReviewDesk.preview"
    } else {
        "io.github.tmwakalasya.ReviewDesk"
    };
    let Ok(output) = Command::new("/usr/bin/defaults")
        .args(["read", domain, "deadcheckAllowNetwork"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    matches!(text.trim(), "1" | "YES" | "true")
}

#[cfg(not(target_os = "macos"))]
fn read_macos_user_default() -> bool {
    false
}

/// Minimal TOML parser supporting `[section]` headers, `#` comments, strings, and booleans.
pub(crate) fn parse_toml(input: &str) -> std::result::Result<RepoConfig, String> {
    let mut config = RepoConfig::default();
    let mut section = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for (index, raw_line) in input.lines().enumerate() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            if !matches!(section.as_str(), "providers.deadcheck" | "review_policy") {
                return Err(format!("line {}: unknown section {section}", index + 1));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: expected key = value", index + 1));
        };
        let key = key.trim();
        let value = value.trim();
        if !seen.insert((section.clone(), key)) {
            return Err(format!("line {}: duplicate key {key}", index + 1));
        }
        match (section.as_str(), key) {
            ("providers.deadcheck", "allow_network") => {
                config.deadcheck.allow_network = Some(parse_bool(value, index + 1)?)
            }
            // Legacy configuration is readable but cannot select a program to execute.
            ("providers.deadcheck", "binary") => {
                config.deadcheck.binary = Some(parse_string(value, index + 1)?)
            }
            ("review_policy", "require_complete_coverage") => {
                config.review_policy.require_complete_coverage = parse_bool(value, index + 1)?
            }
            ("review_policy", "block_new_critical_vulnerabilities") => {
                config.review_policy.block_new_critical_vulnerabilities =
                    parse_bool(value, index + 1)?
            }
            _ => return Err(format!("line {}: unknown setting {key}", index + 1)),
        }
    }
    Ok(config)
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_bool(value: &str, line: usize) -> std::result::Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("line {line}: expected boolean, got {value}")),
    }
}

fn parse_string(value: &str, line: usize) -> std::result::Result<String, String> {
    let inner = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| format!("line {line}: expected quoted string, got {value}"))?;
    Ok(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

/// The submitted repository is never an authority for selecting executable code.
pub fn find_deadcheck_binary(repo: &Path) -> Option<PathBuf> {
    if let Some(env_bin) = std::env::var_os("REVIEW_DESK_DEADCHECK_BIN") {
        let candidate = PathBuf::from(env_bin);
        return (candidate.is_absolute() && candidate.is_file()).then_some(candidate);
    }
    let trusted = |path: &Path| {
        path.is_absolute()
            && path.is_file()
            && path.canonicalize().is_ok_and(|p| !p.starts_with(repo))
    };
    // Both the Swift app and its bundled review-desk CLI live in Contents/MacOS.
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.ends_with("Contents/MacOS")
    {
        let bundled = dir.join(deadcheck_exe_name());
        if trusted(&bundled) {
            return Some(bundled);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(deadcheck_exe_name());
            if trusted(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let go_bin = home.join("go/bin").join(deadcheck_exe_name());
        if trusted(&go_bin) {
            return Some(go_bin);
        }
    }
    let brew = PathBuf::from("/opt/homebrew/bin").join(deadcheck_exe_name());
    if trusted(&brew) {
        return Some(brew);
    }
    None
}

fn deadcheck_exe_name() -> &'static str {
    if cfg!(windows) {
        "deadcheck.exe"
    } else {
        "deadcheck"
    }
}

#[cfg(test)]
mod tests {
    use super::{RepoConfig, parse_toml, resolve_deadcheck_network};

    #[test]
    fn parses_deadcheck_section() {
        let cfg = parse_toml(
            r#"
# Repo settings
[providers.deadcheck]
allow_network = false # offline ceiling
binary = "/usr/local/bin/deadcheck"
"#,
        )
        .unwrap();
        assert_eq!(cfg.deadcheck.allow_network, Some(false));
        assert_eq!(
            cfg.deadcheck.binary.as_deref(),
            Some("/usr/local/bin/deadcheck")
        );
    }

    #[test]
    fn repo_config_acts_as_offline_only_ceiling() {
        let mut cfg = RepoConfig::default();
        cfg.deadcheck.allow_network = Some(false);
        let decision = resolve_deadcheck_network(&cfg, true);
        assert!(!decision.allowed);
        assert!(decision.enforced_offline_by_repo);

        cfg.deadcheck.allow_network = Some(true);
        assert!(!resolve_deadcheck_network(&cfg, false).allowed);
        assert!(resolve_deadcheck_network(&cfg, true).allowed);
    }
}
