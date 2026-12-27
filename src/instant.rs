//! Zero-config instant local review capture, smart default titles, and
//! duplicate-free review reuse/round appending.
use crate::Result;
use crate::snapshot::{self, Snapshot};
use crate::store::{NewReview, Store};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What happened when capturing a local repository for instant review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Started a brand-new local review (round 1).
    Created,
    /// Reused an existing open local review whose latest round matches the
    /// exact working-tree snapshot digest.
    Reused,
    /// Appended a fresh round to an existing open local review because the
    /// working tree changed since its last captured round.
    Updated,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::Reused => "reused",
            Action::Updated => "updated",
        }
    }
}

/// Parameters for zero-config instant review capture.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    pub path: &'a Path,
    pub base: Option<&'a str>,
    pub title: Option<&'a str>,
}

/// Outcome of preparing a local review for `review-desk review` / `open` /
/// `capture_folder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstantReview {
    pub id: i64,
    pub round: i64,
    pub files: usize,
    pub title: String,
    pub root: PathBuf,
    pub base: String,
    pub branch: Option<String>,
    pub action: Action,
}

/// Resolve the Git repository root for `path` with a clear error when `path`
/// does not exist or is outside any Git repository.
pub fn resolve_repo_root(path: &Path) -> Result<PathBuf> {
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!(
            "{} is not a directory. Pass a Git repository directory.",
            canonical.display()
        )
        .into());
    }
    snapshot::repository_root(&canonical).map_err(|_| {
        format!(
            "{} is not inside a Git repository. Run `review-desk review` inside a Git repository or pass a repository path.",
            canonical.display()
        )
        .into()
    })
}

fn is_default_branch(branch: &str) -> bool {
    let trimmed = branch.trim();
    trimmed.is_empty() || matches!(trimmed, "main" | "master" | "HEAD")
}

/// Derive a clean default review title when `--title` is omitted:
/// - Feature/topic branch (e.g. `feat/auth-flow`): `"Review feat/auth-flow"`
/// - On `main` / `master` / detached HEAD: `"<repo>: <changed file summary>"`
pub fn default_title(root: &Path, snapshot: &Snapshot) -> String {
    if let Some(branch) = snapshot
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|branch| !is_default_branch(branch))
    {
        return format!("Review {branch}");
    }
    let repo_name = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("repository");
    match snapshot.files.as_slice() {
        [] => format!("Local review · {repo_name}"),
        [only] => format!("{repo_name}: {}", only.path),
        [first, second] => format!("{repo_name}: {}, {}", first.path, second.path),
        [first, rest @ ..] => format!("{repo_name}: {} (+{} more)", first.path, rest.len()),
    }
}

/// Capture the working tree (or branch changes since `--base`) and reuse an
/// identical open local review, append a fresh round when edited, or create a
/// new local review when none is open for this repository and base.
pub fn capture_or_reuse(store: &mut Store, options: &Options<'_>) -> Result<InstantReview> {
    let root = resolve_repo_root(options.path)?;
    let base_arg = options.base.map(str::trim).filter(|rev| !rev.is_empty());
    let resolved_base = snapshot::resolve_base(&root, base_arg)?;
    let captured = snapshot::capture(&root, &resolved_base)?;
    if captured.files.is_empty() {
        let short = snapshot::short_rev(&resolved_base);
        return Err(match base_arg {
            Some(rev) => format!("Nothing to review: the working tree matches {rev} ({short})."),
            None => format!(
                "Nothing to review: the working tree matches {short}. If your changes are committed, pass --base <rev> (for example --base main), or run `review-desk ui` to browse existing reviews."
            ),
        }
        .into());
    }
    store_or_reuse(store, &root, captured, options.title)
}

/// Store an already-captured non-empty snapshot using the same smart reuse /
/// round-append / create semantics as [`capture_or_reuse`].
pub fn store_or_reuse(
    store: &mut Store,
    root: &Path,
    captured: Snapshot,
    title: Option<&str>,
) -> Result<InstantReview> {
    let explicit_title = title.map(str::trim).filter(|text| !text.is_empty());
    let digest = captured.digest()?;
    let file_count = captured.files.len();

    // Only reuse/append open local reviews (agent == "local") so agent-managed
    // reviews (and any Claude Code Stop hooks bound to their session) are never
    // mutated or handed off unexpectedly.
    let mut most_recent_match: Option<(i64, String)> = None;
    for summary in store.list(false)? {
        if summary.repo_root != captured.root || summary.agent.as_deref() != Some("local") {
            continue;
        }
        if let Some(wanted) = explicit_title
            && summary.title != wanted
        {
            continue;
        }
        let review = store.review(summary.id)?;
        let latest = review.latest()?;
        if latest.base != captured.base {
            continue;
        }
        if latest.snapshot_digest.as_deref() == Some(digest.as_str()) {
            return Ok(InstantReview {
                id: review.id,
                round: latest.number,
                files: file_count,
                title: review.title,
                root: root.to_path_buf(),
                base: captured.base,
                branch: captured.branch,
                action: Action::Reused,
            });
        }
        if most_recent_match.is_none() {
            most_recent_match = Some((review.id, review.title));
        }
    }

    if let Some((review_id, existing_title)) = most_recent_match {
        let round = store.add_round(
            review_id,
            Some("Captured updated working tree snapshot."),
            None,
            &captured,
        )?;
        return Ok(InstantReview {
            id: review_id,
            round,
            files: file_count,
            title: existing_title,
            root: root.to_path_buf(),
            base: captured.base,
            branch: captured.branch,
            action: Action::Updated,
        });
    }

    let computed_title = explicit_title
        .map(str::to_owned)
        .unwrap_or_else(|| default_title(root, &captured));
    let id = store.create_review(
        &NewReview {
            title: &computed_title,
            request: None,
            look_for: &[],
            agent: Some("local"),
            summary: Some("Captured directly from the local working tree."),
            session: None,
        },
        &captured,
    )?;
    Ok(InstantReview {
        id,
        round: 1,
        files: file_count,
        title: computed_title,
        root: root.to_path_buf(),
        base: captured.base,
        branch: captured.branch,
        action: Action::Created,
    })
}

#[cfg(test)]
mod tests {
    use super::default_title;
    use crate::snapshot::{Change, FileChange, Snapshot};
    use std::path::Path;

    fn file(path: &str) -> FileChange {
        FileChange {
            path: path.to_owned(),
            previous_path: None,
            change: Change::Modified,
            patch: None,
            notice: None,
            before: None,
            after: None,
        }
    }

    fn snap(branch: Option<&str>, paths: &[&str]) -> Snapshot {
        Snapshot {
            root: "/tmp/demo-app".to_owned(),
            branch: branch.map(str::to_owned),
            head: Some("abc1234".to_owned()),
            base: "abc1234".to_owned(),
            files: paths.iter().map(|p| file(p)).collect(),
        }
    }

    #[test]
    fn derives_clean_default_titles_for_branches_main_and_detached_head() {
        let root = Path::new("/tmp/demo-app");
        assert_eq!(
            default_title(root, &snap(Some("feat/auth-flow"), &["src/auth.rs"])),
            "Review feat/auth-flow"
        );
        assert_eq!(
            default_title(root, &snap(Some("main"), &["src/auth.rs"])),
            "demo-app: src/auth.rs"
        );
        assert_eq!(
            default_title(root, &snap(Some("master"), &["a.rs", "b.rs"])),
            "demo-app: a.rs, b.rs"
        );
        assert_eq!(
            default_title(root, &snap(None, &["a.rs", "b.rs", "c.rs", "d.rs"])),
            "demo-app: a.rs (+3 more)"
        );
    }
}
