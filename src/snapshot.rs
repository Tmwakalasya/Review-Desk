//! Capture an agent's work as one review round: every file that differs between
//! a base commit and the working tree, with its patch and both versions of the
//! text. Like `git::capture`, this only reads the repository.
use crate::Result;
use crate::git::{MAX_GIT_OUTPUT, git, line, optional_line, run_with_input};
use serde::Serialize;
use similar::TextDiff;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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

/// Added and removed line counts, read from a unified diff patch's hunks.
pub fn patch_line_stats(patch: &str) -> (usize, usize) {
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

impl FileChange {
    /// Added and removed line counts, read from the patch's hunks.
    pub fn line_stats(&self) -> (usize, usize) {
        self.patch.as_deref().map_or((0, 0), patch_line_stats)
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

/// Minimal RFC 6234 SHA-256 hasher so snapshot and working-file digests are
/// deterministic across platforms and Rust versions without invoking Git.
struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    total_bytes: u64,
}

impl Sha256 {
    const INITIAL: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    fn new() -> Self {
        Self {
            state: Self::INITIAL,
            buffer: [0; 64],
            buffered: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
        while data.len() >= 64 {
            let block: [u8; 64] = data[..64].try_into().unwrap();
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.buffer[self.buffered] = 0x80;
        self.buffered += 1;
        if self.buffered > 56 {
            self.buffer[self.buffered..64].fill(0);
            let block = self.buffer;
            self.compress(&block);
            self.buffered = 0;
        }
        self.buffer[self.buffered..56].fill(0);
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn finalize_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let bytes = self.finalize();
        let mut out = String::with_capacity(64);
        for byte in bytes {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (word, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k, &word) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }
}

impl Snapshot {
    /// A stable SHA-256 identity for the exact snapshot shown to the reviewer,
    /// computed in-process over a versioned, canonical JSON encoding.
    pub fn digest(&self) -> Result<String> {
        let mut hasher = Sha256::new();
        hasher.update(b"review-desk snapshot v1\0");
        hasher.update(&serde_json::to_vec(self)?);
        Ok(hasher.finalize_hex())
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

/// Short display form of a commit or tree object ID.
pub fn short_rev(revision: &str) -> &str {
    revision.get(..7).unwrap_or(revision)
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
        .ok_or_else(|| {
            format!(
                "Base revision {revision:?} was not found. Pass a valid commit, tag, or branch to `--base <rev>` (e.g. `--base main` or `--base HEAD~1`)."
            )
            .into()
        });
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
    Regular {
        length: u64,
        digest: [u8; 32],
    },
    TooLarge {
        length: u64,
        modified: Option<SystemTime>,
    },
    Other {
        directory: bool,
        length: u64,
    },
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
        "{side} version is {} KiB, over the {} KiB limit — diff omitted. Inspect this file directly in the repository, or narrow the comparison with `--base <rev>`.",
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

#[derive(Debug)]
enum BoundedRead {
    WithinLimit {
        bytes: Vec<u8>,
        length: u64,
        digest: [u8; 32],
    },
    TooLarge {
        length: u64,
    },
}

fn read_bounded_content(
    mut reader: impl Read,
    initial_capacity: usize,
    deadline: Option<Instant>,
) -> Result<BoundedRead> {
    let mut bytes = Vec::with_capacity(initial_capacity.min(MAX_CONTENT as usize));
    let mut hasher = Sha256::new();
    let mut length: u64 = 0;
    let mut keep_bytes = true;
    let mut chunk = [0u8; 64 * 1024];
    let max_read = MAX_CONTENT + 1;
    while length < max_read {
        check_deadline(deadline)?;
        let limit = ((max_read - length) as usize).min(chunk.len());
        let count = reader.read(&mut chunk[..limit])?;
        if count == 0 {
            break;
        }
        hasher.update(&chunk[..count]);
        length += count as u64;
        if keep_bytes {
            if bytes.len() + count <= MAX_CONTENT as usize {
                bytes.extend_from_slice(&chunk[..count]);
            } else {
                bytes.clear();
                bytes.shrink_to_fit();
                keep_bytes = false;
            }
        }
    }
    if length > MAX_CONTENT {
        Ok(BoundedRead::TooLarge { length })
    } else {
        Ok(BoundedRead::WithinLimit {
            bytes,
            length,
            digest: hasher.finalize(),
        })
    }
}

fn read_working_file(
    root: &Path,
    relative: &str,
    deadline: Option<Instant>,
) -> Result<WorkingFile> {
    check_deadline(deadline)?;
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
    if metadata.len() > MAX_CONTENT {
        return Ok(WorkingFile {
            content: too_large("Working tree", metadata.len()),
            identity: WorkingIdentity::TooLarge {
                length: metadata.len(),
                modified: metadata.modified().ok(),
            },
        });
    }
    let file = fs::File::open(&path)?;
    match read_bounded_content(file, metadata.len() as usize, deadline)? {
        BoundedRead::WithinLimit {
            bytes,
            length,
            digest,
        } => Ok(WorkingFile {
            content: classify(bytes, "Working tree"),
            identity: WorkingIdentity::Regular { length, digest },
        }),
        BoundedRead::TooLarge { length } => {
            let fresh = fs::symlink_metadata(&path).ok();
            let reported_len = fresh.as_ref().map_or(length, |m| m.len().max(length));
            Ok(WorkingFile {
                content: too_large("Working tree", reported_len),
                identity: WorkingIdentity::TooLarge {
                    length: reported_len,
                    modified: fresh.and_then(|m| m.modified().ok()),
                },
            })
        }
    }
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
    deadline: Option<Instant>,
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
        let working = read_working_file(root, &entry.path, deadline)?;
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

/// True when the working tree still matches a previously captured round.
/// This is the common review path: Git reports the same changed files and each
/// working copy still equals the stored `after` text. Any uncertainty returns
/// `Ok(false)` so the caller can recapture and compute a fresh digest.
pub fn working_tree_matches_round(
    root: &Path,
    base: &str,
    stored_head: Option<&str>,
    stored_branch: Option<&str>,
    stored_files: &[&FileChange],
) -> Result<bool> {
    let head = optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if head.as_deref() != stored_head {
        return Ok(false);
    }
    let branch = optional_line(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    if branch.as_deref() != stored_branch {
        return Ok(false);
    }

    let tracked = tracked_changes(root, base)?;
    let untracked = untracked_files(root)?;
    let mut entries = parse_raw(&tracked)?;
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
            mode_change: None,
        });
    }
    if entries.len() != stored_files.len() || entries.len() > MAX_FILES {
        return Ok(false);
    }

    let mut stored_by_path = std::collections::HashMap::with_capacity(stored_files.len());
    for file in stored_files {
        if stored_by_path.insert(file.path.as_str(), *file).is_some() {
            return Ok(false);
        }
        // Unavailable sides are compared by notice text during a full capture.
        // Fall back rather than guessing from a partial stored record.
        if file.after.is_none() && file.change != Change::Deleted {
            return Ok(false);
        }
    }

    for entry in &entries {
        if entry.conflict || entry.submodule || entry.mode_change.is_some() {
            return Ok(false);
        }
        let Some(file) = stored_by_path.get(entry.path.as_str()) else {
            return Ok(false);
        };
        if file.change != entry.change || file.previous_path != entry.previous_path {
            return Ok(false);
        }
        if entry.change == Change::Deleted {
            if file.after.is_some() || root.join(&entry.path).exists() {
                return Ok(false);
            }
            continue;
        }
        let working = match read_working_file(root, &entry.path, None) {
            Ok(working) => working,
            Err(_) => return Ok(false),
        };
        match (working.content, file.after.as_deref()) {
            (Content::Text(text), Some(expected)) if text == expected => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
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
    check_deadline(deadline)?;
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
            "{} changed files against base {} exceed the {MAX_FILES}-file limit. Pass `--base <rev>` (e.g. `--base HEAD~1` or `--base origin/main`) to narrow the comparison, or split into smaller reviews.",
            entries.len(),
            short_rev(base)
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
            read_entry(root, entry, &blobs, deadline)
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
    let mut mutated = tracked_changes(root, base)? != tracked;
    check_deadline(deadline)?;
    if !mutated {
        mutated = untracked_files(root)? != untracked;
    }
    check_deadline(deadline)?;
    if !mutated {
        mutated = optional_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])? != head;
    }
    if !mutated {
        for ((_, identity), entry) in captured.iter().zip(entries.iter()) {
            check_deadline(deadline)?;
            let Some(expected) = identity.as_ref() else {
                continue;
            };
            match read_working_file(root, &entry.path, deadline) {
                Ok(working) if working.identity == *expected => {}
                Ok(_) => {
                    mutated = true;
                    break;
                }
                Err(_) => {
                    check_deadline(deadline)?;
                    mutated = true;
                    break;
                }
            }
        }
    }
    if mutated {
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

    #[test]
    fn sha256_matches_nist_test_vectors() {
        let hash = |input: &[u8]| {
            let mut hasher = Sha256::new();
            hasher.update(input);
            hasher.finalize_hex()
        };
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56 bytes: crosses the 56-byte padding boundary into a second block.
        let two_block = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(
            hash(two_block),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Streaming byte-by-byte produces the exact same digest.
        let mut streaming = Sha256::new();
        for chunk in two_block.chunks(7) {
            streaming.update(chunk);
        }
        assert_eq!(
            streaming.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn working_tree_match_reuses_digest_until_files_change() {
        let root = std::env::temp_dir().join(format!(
            "review-desk-live-match-{}-{}",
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
        fs::write(root.join("file.txt"), "changed\n").unwrap();
        let snapshot = capture(&root, &resolve_base(&root, None).unwrap()).unwrap();
        let files: Vec<&FileChange> = snapshot.files.iter().collect();
        assert!(
            working_tree_matches_round(
                &root,
                &snapshot.base,
                snapshot.head.as_deref(),
                snapshot.branch.as_deref(),
                &files,
            )
            .unwrap()
        );
        fs::write(root.join("file.txt"), "changed again\n").unwrap();
        assert!(
            !working_tree_matches_round(
                &root,
                &snapshot.base,
                snapshot.head.as_deref(),
                snapshot.branch.as_deref(),
                &files,
            )
            .unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn snapshot_digest_is_deterministic_without_git_or_existing_repo() {
        let snapshot = Snapshot {
            root: "/definitely/nonexistent/Sample project".into(),
            branch: Some("main".into()),
            head: None,
            base: "tutorial-base".into(),
            files: vec![],
        };
        let first = snapshot.digest().unwrap();
        let second = snapshot.digest().unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        assert!(
            first
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
    }

    #[test]
    fn read_working_file_classifies_oversized_files_without_reading_past_cap() {
        let root = std::env::temp_dir().join(format!(
            "review-desk-oversized-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let big_size = MAX_CONTENT + 64 * 1024;
        let big_path = root.join("huge.bin");
        let file = fs::File::create(&big_path).unwrap();
        file.set_len(big_size).unwrap();
        drop(file);

        let working = read_working_file(&root, "huge.bin", None).unwrap();
        match working.content {
            Content::Unavailable(notice) => {
                assert!(notice.contains("over the 512 KiB limit"), "{notice}");
            }
            Content::Text(_) => panic!("oversized file should be unavailable"),
        }
        assert!(matches!(
            working.identity,
            WorkingIdentity::TooLarge { length, .. } if length == big_size
        ));

        // Even if metadata lied about size and a stream produced unbounded bytes,
        // `read_bounded_content` stops strictly at MAX_CONTENT + 1 bytes.
        struct CountingRepeat {
            reads: u64,
        }
        impl Read for CountingRepeat {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                buf.fill(b'a');
                self.reads += buf.len() as u64;
                Ok(buf.len())
            }
        }
        let mut reader = CountingRepeat { reads: 0 };
        let bounded = read_bounded_content(&mut reader, 0, None).unwrap();
        assert!(matches!(
            bounded,
            BoundedRead::TooLarge { length } if length == MAX_CONTENT + 1
        ));
        assert_eq!(reader.reads, MAX_CONTENT + 1);

        // An expired deadline aborts bounded reading immediately.
        let mut never_read = CountingRepeat { reads: 0 };
        let expired = read_bounded_content(&mut never_read, 0, Some(Instant::now()));
        assert!(expired.unwrap_err().to_string().contains("timeout"));
        assert_eq!(never_read.reads, 0);

        fs::remove_dir_all(root).unwrap();
    }
}
