//! Capture an agent's work as one review round: every file that differs between
//! a base commit and the working tree, with its patch and both versions of the
//! text. Like `git::capture`, this only reads the repository.
use crate::Result;
use crate::git::{MAX_GIT_OUTPUT, git, line, optional_line, run_with_input};
use serde::Serialize;
use similar::TextDiff;
use std::collections::HashMap;
use std::fs;
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

impl Snapshot {
    /// A stable identity for the exact snapshot shown to the reviewer.
    /// Git's object hash is used over a versioned, canonical JSON encoding;
    /// this does not write anything to the repository.
    pub fn digest(&self) -> Result<String> {
        let mut encoded = b"review-desk snapshot v1\0".to_vec();
        encoded.extend(serde_json::to_vec(self)?);
        let root = Path::new(&self.root);
        match run_with_input(
            root,
            &["hash-object", "--stdin"],
            encoded.clone(),
            MAX_GIT_OUTPUT,
        ) {
            Ok(output) => line(output),
            // The built-in tutorial deliberately uses a synthetic repository
            // path. Keep its deterministic identity without invoking Git.
            Err(_error) if !root.exists() => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                hasher.write(&encoded);
                Ok(format!("{:016x}", hasher.finish()))
            }
            Err(error) => Err(error),
        }
    }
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
        None => line(run_with_input(
            root,
            &["hash-object", "-t", "tree", "--stdin"],
            Vec::new(),
            MAX_GIT_OUTPUT,
        )?),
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
    mode_change: Option<String>,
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
    // Finder metadata is never part of anyone's change, but few repositories ignore it.
    git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--exclude=.DS_Store",
            "-z",
        ],
    )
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
            mode_change: (old_mode != new_mode)
                .then(|| format!("File mode: {old_mode} → {new_mode}.")),
            submodule: old_mode == "160000" || new_mode == "160000",
            conflict,
        });
    }
    Ok(entries)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WorkingIdentity {
    Symlink(String),
    Regular { length: u64, digest: u64 },
    Other { directory: bool, length: u64 },
}

struct WorkingFile {
    content: Content,
    identity: WorkingIdentity,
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

/// Every base version by object ID, read through two `git cat-file` processes
/// however many files changed: one for sizes, one for the contents worth keeping.
fn read_blobs(
    root: &Path,
    ids: &[&str],
    deadline: Option<Instant>,
) -> Result<HashMap<String, Content>> {
    let mut contents = HashMap::new();
    if ids.is_empty() {
        return Ok(contents);
    }
    let request = |ids: &[&str]| {
        ids.iter()
            .flat_map(|id| format!("{id}\n").into_bytes())
            .collect()
    };
    let sizes = run_with_input(
        root,
        &["cat-file", "--batch-check"],
        request(ids),
        MAX_GIT_OUTPUT,
    )?;
    let mut wanted = Vec::new();
    for line in String::from_utf8(sizes)?.lines() {
        check_deadline(deadline)?;
        match line.split(' ').collect::<Vec<_>>()[..] {
            [id, "blob", size] => {
                let size: u64 = size.parse()?;
                if size > MAX_CONTENT {
                    contents.insert(id.to_owned(), too_large("Base", size));
                } else {
                    wanted.push(id.to_owned());
                }
            }
            [id, kind, _] => {
                contents.insert(
                    id.to_owned(),
                    Content::Unavailable(format!("Base version is a Git {kind}, not a file.")),
                );
            }
            _ => return Err(format!("Git could not read a base version: {line}").into()),
        }
    }
    if wanted.is_empty() {
        return Ok(contents);
    }
    let wanted_refs: Vec<&str> = wanted.iter().map(String::as_str).collect();
    let cap = wanted.len() as u64 * (MAX_CONTENT + 128);
    let output = run_with_input(root, &["cat-file", "--batch"], request(&wanted_refs), cap)?;
    // Each object is "<id> <type> <size>\n<content>\n", in request order.
    let mut rest = &output[..];
    for id in wanted {
        check_deadline(deadline)?;
        let newline = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("Git returned truncated batch output")?;
        let header = std::str::from_utf8(&rest[..newline])?;
        let size: usize = header
            .rsplit(' ')
            .next()
            .ok_or("Git returned an invalid batch header")?
            .parse()?;
        let (start, end) = (newline + 1, newline + 1 + size);
        if rest.len() <= end {
            return Err("Git returned truncated batch output".into());
        }
        contents.insert(id, classify(rest[start..end].to_vec(), "Base"));
        rest = &rest[end + 1..];
    }
    Ok(contents)
}

fn read_working_file(root: &Path, relative: &str) -> Result<WorkingFile> {
    let path = root.join(relative);
    let metadata =
        fs::symlink_metadata(&path).map_err(|error| format!("Cannot read {relative}: {error}"))?;
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(&path)?;
        return Ok(WorkingFile {
            content: Content::Unavailable(format!(
                "Symbolic link to {} (target not read).",
                target.display()
            )),
            identity: WorkingIdentity::Symlink(target.display().to_string()),
        });
    }
    if !metadata.is_file() {
        return Ok(WorkingFile {
            content: Content::Unavailable("Not a regular file; content not read.".into()),
            identity: WorkingIdentity::Other {
                directory: metadata.is_dir(),
                length: metadata.len(),
            },
        });
    }
    let mut file = fs::File::open(&path)?;
    let mut bytes = Vec::new();
    let mut digest = std::collections::hash_map::DefaultHasher::new();
    let mut length = 0;
    let mut chunk = [0; 64 * 1024];
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        digest.write(&chunk[..count]);
        length += count as u64;
        if bytes.len() <= MAX_CONTENT as usize {
            bytes.extend_from_slice(&chunk[..count]);
            if bytes.len() > MAX_CONTENT as usize {
                bytes.clear();
            }
        }
    }
    let content = if length > MAX_CONTENT {
        too_large("Working tree", length)
    } else {
        classify(bytes, "Working tree")
    };
    Ok(WorkingFile {
        content,
        identity: WorkingIdentity::Regular {
            length,
            digest: digest.finish(),
        },
    })
}

/// Each side of a file: missing (added or deleted), text, or not comparable.
enum Version {
    Absent,
    Text(String),
    Unreadable,
}

impl Version {
    fn from(content: Content, notices: &mut Vec<String>) -> Self {
        match content {
            Content::Text(text) => Version::Text(text),
            Content::Unavailable(notice) => {
                notices.push(notice);
                Version::Unreadable
            }
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Version::Text(text) => Some(text),
            Version::Absent | Version::Unreadable => None,
        }
    }
}

/// A unified diff built from exactly the two texts that are stored, so the
/// patch and the before/after versions can never disagree.
fn build_patch(
    old_path: &str,
    new_path: &str,
    before: &Version,
    after: &Version,
) -> Option<String> {
    let label = |version: &Version, prefix: &str, path: &str| match version {
        Version::Absent => "/dev/null".to_owned(),
        _ => format!("{prefix}/{path}"),
    };
    if matches!(before, Version::Unreadable) || matches!(after, Version::Unreadable) {
        return None;
    }
    let diff = TextDiff::configure()
        .timeout(Duration::from_secs(2))
        .diff_lines(before.text().unwrap_or(""), after.text().unwrap_or(""));
    let body = diff
        .unified_diff()
        .context_radius(3)
        .header(&label(before, "a", old_path), &label(after, "b", new_path))
        .to_string();
    (!body.is_empty()).then(|| format!("diff --git a/{old_path} b/{new_path}\n{body}"))
}

fn read_entry(
    root: &Path,
    entry: &Entry,
    blobs: &HashMap<String, Content>,
) -> Result<(FileChange, Option<WorkingIdentity>)> {
    let mut notices: Vec<String> = entry.mode_change.iter().cloned().collect();
    let before = match (&entry.old_blob, entry.submodule) {
        (_, true) => Version::Unreadable,
        (None, false) => Version::Absent,
        (Some(id), false) => match blobs.get(id) {
            Some(Content::Text(text)) => Version::Text(text.clone()),
            Some(Content::Unavailable(notice)) => {
                notices.push(notice.clone());
                Version::Unreadable
            }
            None => {
                return Err(
                    format!("Git did not return the base version of {}", entry.path).into(),
                );
            }
        },
    };
    // The working file is read once; its patch is built from this same text.
    let (after, identity) = if entry.submodule {
        (Version::Unreadable, None)
    } else if entry.change == Change::Deleted {
        (Version::Absent, None)
    } else {
        let working = read_working_file(root, &entry.path)?;
        (
            Version::from(working.content, &mut notices),
            Some(working.identity),
        )
    };
    let old_path = entry.previous_path.as_deref().unwrap_or(&entry.path);
    let patch = build_patch(old_path, &entry.path, &before, &after);
    if entry.submodule {
        notices
            .push("Submodule: only the recorded commit changed; its files are not shown.".into());
    } else if patch.is_none()
        && !matches!(before, Version::Unreadable)
        && !matches!(after, Version::Unreadable)
    {
        notices.push(
            match entry.change {
                Change::Renamed => "Renamed with no content changes.",
                _ if after.text() == Some("") => "Empty file.",
                _ => "No content changes.",
            }
            .into(),
        );
    }
    if entry.conflict {
        notices.push("Unresolved merge conflict.".into());
    }
    Ok((
        FileChange {
            path: entry.path.clone(),
            previous_path: entry.previous_path.clone(),
            change: entry.change,
            patch,
            notice: (!notices.is_empty()).then(|| notices.join(" ")),
            before: before.text().map(str::to_owned),
            after: after.text().map(str::to_owned),
        },
        identity,
    ))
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
    capture_inner(root, base, None, || {})
}

/// Capture with a caller-owned deadline. The normal CLI has no deadline; MCP
/// uses this form so oversized or unexpectedly slow working-tree reads are
/// rejected before a write is persisted.
pub fn capture_with_deadline(root: &Path, base: &str, deadline: Instant) -> Result<Snapshot> {
    capture_inner(root, base, Some(deadline), || {})
}

fn capture_inner(
    root: &Path,
    base: &str,
    deadline: Option<Instant>,
    after_files: impl FnOnce(),
) -> Result<Snapshot> {
    check_deadline(deadline)?;
    let head = optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    check_deadline(deadline)?;
    let branch = optional_line(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let tracked = tracked_changes(root, base)?;
    check_deadline(deadline)?;
    let untracked = untracked_files(root)?;
    check_deadline(deadline)?;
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
        check_deadline(deadline)?;
        entries.push(Entry {
            path: std::str::from_utf8(path)?.to_owned(),
            previous_path: None,
            change: Change::Added,
            old_blob: None,
            submodule: false,
            conflict: false,
            mode_change: None,
        });
    }
    if entries.len() > MAX_FILES {
        return Err(format!(
            "{} changed files exceed the {MAX_FILES}-file limit. Review a smaller change.",
            entries.len()
        )
        .into());
    }
    let ids: Vec<&str> = entries
        .iter()
        .filter(|entry| !entry.submodule)
        .filter_map(|entry| entry.old_blob.as_deref())
        .collect();
    let blobs = read_blobs(root, &ids, deadline)?;
    let captured = entries
        .iter()
        .map(|entry| {
            check_deadline(deadline)?;
            read_entry(root, entry, &blobs)
        })
        .collect::<Result<Vec<_>>>()?;
    let files = captured
        .iter()
        .map(|(file, _)| file.clone())
        .collect::<Vec<_>>();
    after_files();
    check_deadline(deadline)?;
    // Catch files appearing, disappearing or HEAD moving mid-capture. Content-only
    // writes to already-changed files are checked independently of Git's stat cache.
    if tracked_changes(root, base)? != tracked
        || untracked_files(root)? != untracked
        || optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])? != head
        || captured
            .iter()
            .zip(entries.iter())
            .any(|((_, identity), entry)| {
                identity.as_ref().is_some_and(|expected| {
                    read_working_file(root, &entry.path)
                        .map(|working| working.identity != *expected)
                        .unwrap_or(true)
                })
            })
    {
        return Err("The repository changed during capture. Pause writes and submit again.".into());
    }
    check_deadline(deadline)?;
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

fn check_deadline(deadline: Option<Instant>) -> Result<()> {
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        return Err("MCP request exceeded its timeout while capturing the repository.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(root: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-C", root.to_str().unwrap()])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn detects_mutation_of_an_already_changed_file_mid_capture() {
        let root = std::env::temp_dir().join(format!(
            "review-desk-snapshot-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "--quiet", "--initial-branch=main"]);
        git(&root, &["config", "user.name", "Review Desk Test"]);
        git(&root, &["config", "user.email", "tests@example.invalid"]);
        fs::write(root.join("file.txt"), "base\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "--quiet", "-m", "base"]);
        fs::write(root.join("file.txt"), "already changed\n").unwrap();
        let base = resolve_base(&root, None).unwrap();
        let result = capture_inner(&root, &base, None, || {
            fs::write(root.join("file.txt"), "changed during capture\n").unwrap();
        });
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("changed during capture")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
