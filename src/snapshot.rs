//! Capture an agent's work as one review round: every file that differs between
//! a base commit and the working tree, with its patch and both versions of the
//! text. Like `git::capture`, this only reads the repository.
use crate::Result;
use crate::git::{git, line, optional_line, run};
use serde::Serialize;
use similar::TextDiff;
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Each side of a file is kept up to this size so a viewer can show full context.
pub const MAX_CONTENT: u64 = 512 * 1024;
pub const MAX_FILES: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
}

impl Change {
    pub fn as_str(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Modified => "modified",
            Change::Deleted => "deleted",
            Change::Renamed => "renamed",
            Change::TypeChanged => "type_changed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "added" => Change::Added,
            "modified" => Change::Modified,
            "deleted" => Change::Deleted,
            "renamed" => Change::Renamed,
            "type_changed" => Change::TypeChanged,
            _ => return None,
        })
    }

    /// One-letter code in the style of `git status`.
    pub fn letter(self) -> char {
        match self {
            Change::Added => 'A',
            Change::Modified => 'M',
            Change::Deleted => 'D',
            Change::Renamed => 'R',
            Change::TypeChanged => 'T',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    pub previous_path: Option<String>,
    pub change: Change,
    /// Unified diff from the base to the working tree, when Git can show one.
    pub patch: Option<String>,
    /// Why some content is missing: binary, too large, a symlink, a submodule…
    pub notice: Option<String>,
    /// Text at the base commit, when the file existed there and is readable text.
    pub before: Option<String>,
    /// Text in the working tree, when the file exists and is readable text.
    pub after: Option<String>,
}

impl FileChange {
    /// Added and removed line counts, read from the patch's hunks.
    pub fn line_stats(&self) -> (usize, usize) {
        let Some(patch) = &self.patch else {
            return (0, 0);
        };
        let (mut added, mut removed, mut in_hunk) = (0, 0, false);
        for text in patch.lines() {
            if text.starts_with("@@ ") {
                in_hunk = true;
            } else if text.starts_with("diff --git ") {
                in_hunk = false;
            } else if in_hunk && text.starts_with('+') {
                added += 1;
            } else if in_hunk && text.starts_with('-') {
                removed += 1;
            }
        }
        (added, removed)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub root: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub base: String,
    pub files: Vec<FileChange>,
}

/// The top-level directory of the repository that contains `path`.
pub fn repository_root(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    Ok(PathBuf::from(line(git(
        &path,
        &["rev-parse", "--show-toplevel"],
    )?)?))
}

/// Resolve `base` to a full object ID. Without one, HEAD is used; a repository
/// with no commits yet is compared against the empty tree.
pub fn resolve_base(root: &Path, base: Option<&str>) -> Result<String> {
    if let Some(revision) = base {
        let spec = format!("{revision}^{{commit}}");
        return optional_line(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &spec,
            ],
        )?
        .ok_or_else(|| format!("Base revision {revision:?} was not found").into());
    }
    match optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])? {
        Some(head) => Ok(head),
        None => line(git(root, &["hash-object", "-t", "tree", "/dev/null"])?),
    }
}

/// One line of `git diff --raw`, or an untracked file.
struct Entry {
    path: String,
    previous_path: Option<String>,
    change: Change,
    old_blob: Option<String>,
    submodule: bool,
    conflict: bool,
    untracked: bool,
}

fn tracked_changes(root: &Path, base: &str) -> Result<Vec<u8>> {
    git(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--raw",
            "-z",
            "--no-abbrev",
            "--find-renames",
            base,
            "--",
        ],
    )
}

fn untracked_files(root: &Path) -> Result<Vec<u8>> {
    git(root, &["ls-files", "--others", "--exclude-standard", "-z"])
}

fn next_text<'a>(fields: &mut impl Iterator<Item = &'a [u8]>) -> Result<String> {
    let field = fields
        .next()
        .ok_or("Git returned a diff record without a path")?;
    Ok(std::str::from_utf8(field)?.to_owned())
}

fn parse_raw(bytes: &[u8]) -> Result<Vec<Entry>> {
    let mut fields = bytes.split(|byte| *byte == 0);
    let mut entries: Vec<Entry> = Vec::new();
    while let Some(header) = fields.next() {
        if header.is_empty() {
            continue;
        }
        let header = std::str::from_utf8(header)?;
        let parts: Vec<&str> = header
            .strip_prefix(':')
            .ok_or("Git returned an invalid diff record")?
            .split(' ')
            .collect();
        let [old_mode, new_mode, old_id, _new_id, status] = parts[..] else {
            return Err("Git returned an invalid diff record".into());
        };
        let first = next_text(&mut fields)?;
        let (path, previous_path, change) = match status.as_bytes().first() {
            Some(b'A') => (first, None, Change::Added),
            Some(b'D') => (first, None, Change::Deleted),
            Some(b'M' | b'U') => (first, None, Change::Modified),
            Some(b'T') => (first, None, Change::TypeChanged),
            Some(b'R') => (next_text(&mut fields)?, Some(first), Change::Renamed),
            // Copies appear only when a user config enables copy detection.
            Some(b'C') => (next_text(&mut fields)?, None, Change::Added),
            _ => return Err(format!("Unexpected Git change type {status:?}").into()),
        };
        let conflict = status.starts_with('U');
        // An unmerged path can be listed more than once; keep a single entry.
        if let Some(existing) = entries.iter_mut().find(|entry| entry.path == path) {
            existing.conflict |= conflict;
            continue;
        }
        entries.push(Entry {
            path,
            previous_path,
            change,
            old_blob: (!old_id.bytes().all(|byte| byte == b'0')).then(|| old_id.to_owned()),
            submodule: old_mode == "160000" || new_mode == "160000",
            conflict,
            untracked: false,
        });
    }
    Ok(entries)
}

enum Content {
    Text(String),
    Unavailable(String),
}

fn classify(bytes: Vec<u8>, side: &str) -> Content {
    if bytes.contains(&0) {
        return Content::Unavailable(format!("{side} version is binary."));
    }
    match String::from_utf8(bytes) {
        Ok(text) => Content::Text(text),
        Err(_) => Content::Unavailable(format!("{side} version is not UTF-8 text.")),
    }
}

fn too_large(side: &str, bytes: u64) -> Content {
    Content::Unavailable(format!(
        "{side} version is {} KiB, over the {} KiB limit.",
        bytes.div_ceil(1024),
        MAX_CONTENT / 1024
    ))
}

fn read_blob(root: &Path, id: &str) -> Result<Content> {
    let size: u64 = line(git(root, &["cat-file", "-s", id])?)?.parse()?;
    if size > MAX_CONTENT {
        return Ok(too_large("Base", size));
    }
    Ok(classify(git(root, &["cat-file", "blob", id])?, "Base"))
}

fn read_working_file(root: &Path, relative: &str) -> Result<Content> {
    let path = root.join(relative);
    let metadata =
        fs::symlink_metadata(&path).map_err(|error| format!("Cannot read {relative}: {error}"))?;
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(&path)?;
        return Ok(Content::Unavailable(format!(
            "Symbolic link to {} (target not read).",
            target.display()
        )));
    }
    if !metadata.is_file() {
        return Ok(Content::Unavailable(
            "Not a regular file; content not read.".into(),
        ));
    }
    if metadata.len() > MAX_CONTENT {
        return Ok(too_large("Working tree", metadata.len()));
    }
    // Bounded read: the file can grow after its metadata was inspected.
    let mut bytes = Vec::new();
    fs::File::open(&path)?
        .take(MAX_CONTENT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONTENT {
        return Ok(too_large("Working tree", bytes.len() as u64));
    }
    Ok(classify(bytes, "Working tree"))
}

fn keep_text(content: Content, notices: &mut Vec<String>) -> Option<String> {
    match content {
        Content::Text(text) => Some(text),
        Content::Unavailable(notice) => {
            notices.push(notice);
            None
        }
    }
}

fn tracked_patch(root: &Path, base: &str, entry: &Entry) -> Result<Option<String>> {
    let mut args: Vec<&OsStr> = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--find-renames",
        "--submodule=short",
        "--unified=3",
        base,
        "--",
        entry.path.as_str(),
    ]
    .into_iter()
    .map(OsStr::new)
    .collect();
    if let Some(previous) = &entry.previous_path {
        args.push(OsStr::new(previous));
    }
    let bytes = run(root, &args, false)?.ok_or("Missing diff output")?;
    Ok(String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.is_empty()))
}

fn new_file_patch(path: &str, text: &str) -> String {
    let diff = TextDiff::from_lines("", text)
        .unified_diff()
        .context_radius(3)
        .header("/dev/null", &format!("b/{path}"))
        .to_string();
    format!("diff --git a/{path} b/{path}\nnew file, not tracked by Git yet\n{diff}")
}

fn read_entry(root: &Path, base: &str, entry: &Entry) -> Result<FileChange> {
    let mut notices = Vec::new();
    let before = match (&entry.old_blob, entry.submodule) {
        (Some(id), false) => keep_text(read_blob(root, id)?, &mut notices),
        _ => None,
    };
    let after = if entry.change == Change::Deleted || entry.submodule {
        None
    } else {
        keep_text(read_working_file(root, &entry.path)?, &mut notices)
    };
    if entry.submodule {
        notices
            .push("Submodule: only the recorded commit changed; its files are not shown.".into());
    }
    if entry.conflict {
        notices.push("Unresolved merge conflict.".into());
    }
    let patch = if entry.untracked {
        match after.as_deref() {
            Some("") => {
                notices.push("Empty file.".into());
                None
            }
            Some(text) => Some(new_file_patch(&entry.path, text)),
            None => None,
        }
    } else {
        tracked_patch(root, base, entry)?
    };
    Ok(FileChange {
        path: entry.path.clone(),
        previous_path: entry.previous_path.clone(),
        change: entry.change,
        patch,
        notice: (!notices.is_empty()).then(|| notices.join(" ")),
        before,
        after,
    })
}

/// Paths with unresolved merge conflicts in the index.
fn unmerged_paths(root: &Path) -> Result<Vec<String>> {
    let bytes = git(root, &["ls-files", "--unmerged", "-z"])?;
    bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .map(|record| {
            // Each record is "<mode> <object> <stage>\t<path>".
            let tab = record
                .iter()
                .position(|byte| *byte == b'\t')
                .ok_or("Git returned an invalid unmerged entry")?;
            Ok(std::str::from_utf8(&record[tab + 1..])?.to_owned())
        })
        .collect()
}

/// Capture every difference between `base` and the working tree, including
/// staged, unstaged, committed-since-base, and untracked (not ignored) files.
pub fn capture(root: &Path, base: &str) -> Result<Snapshot> {
    let head = optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    let branch = optional_line(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let tracked = tracked_changes(root, base)?;
    let untracked = untracked_files(root)?;
    let mut entries = parse_raw(&tracked)?;
    // `git diff <commit>` reports conflicted paths as plain modifications.
    let unmerged = unmerged_paths(root)?;
    for entry in &mut entries {
        entry.conflict |= unmerged.contains(&entry.path);
    }
    for path in untracked
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        entries.push(Entry {
            path: std::str::from_utf8(path)?.to_owned(),
            previous_path: None,
            change: Change::Added,
            old_blob: None,
            submodule: false,
            conflict: false,
            untracked: true,
        });
    }
    if entries.len() > MAX_FILES {
        return Err(format!(
            "{} changed files exceed the {MAX_FILES}-file limit. Review a smaller change.",
            entries.len()
        )
        .into());
    }
    let files = entries
        .iter()
        .map(|entry| read_entry(root, base, entry))
        .collect::<Result<Vec<_>>>()?;
    // Catch files appearing, disappearing or HEAD moving mid-capture. Content-only
    // writes to already-changed files can still race: pause agents while submitting.
    if tracked_changes(root, base)? != tracked
        || untracked_files(root)? != untracked
        || optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])? != head
    {
        return Err("The repository changed during capture. Pause writes and submit again.".into());
    }
    Ok(Snapshot {
        root: root
            .to_str()
            .ok_or("Repository path is not UTF-8")?
            .to_owned(),
        branch,
        head,
        base: base.to_owned(),
        files,
    })
}
