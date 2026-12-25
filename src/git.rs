//! Read Git's index and working tree without modifying either.
use crate::Result;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const MAX_GIT_OUTPUT: u64 = 8 * 1024 * 1024;
const MAX_NEW_FILE: u64 = 256 * 1024;
const MAX_FILES: usize = 300;

#[derive(Debug, Serialize)]
pub struct Review {
    pub id: String,
    pub captured_at: u64,
    pub repository: String,
    pub root: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Serialize)]
pub struct ChangedFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflict: bool,
    pub sections: Vec<DiffSection>,
}

#[derive(Debug, Serialize)]
pub struct DiffSection {
    pub title: String,
    pub kind: String,
    pub text: String,
}

fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .args(["--no-pager", "--literal-pathspecs", "-C"])
        .arg(root)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.quotePath=false",
        ])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    // An explicit repository must win over the caller's Git environment.
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(key);
    }
    command
}

pub(crate) fn run(root: &Path, args: &[&OsStr], optional: bool) -> Result<Option<Vec<u8>>> {
    let mut child = command(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if optional {
            Stdio::null()
        } else {
            Stdio::inherit()
        })
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("Git did not provide an output stream")?
        .take(MAX_GIT_OUTPUT + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_GIT_OUTPUT {
        if let Err(error) = child.kill() {
            eprintln!("Could not stop Git after a capture error: {error}");
        }
        if let Err(error) = child.wait() {
            eprintln!("Could not reap Git after a capture error: {error}");
        }
        read?;
        return Err(
            "A Git result exceeds 8 MiB. Narrow the comparison with `--base <rev>` (e.g. `--base HEAD~1`) or review a smaller change set."
                .into(),
        );
    }
    let status = child.wait()?;
    if status.success() {
        Ok(Some(bytes))
    } else if optional && status.code() == Some(1) {
        Ok(None)
    } else {
        Err(format!("Git failed ({status}) while running {:?}", args[0]).into())
    }
}

/// Run Git with `input` on standard input, keeping at most `cap` bytes of
/// output. The input is written from another thread, so a large reply cannot
/// fill the output pipe while Git is still waiting for more input.
pub(crate) fn run_with_input(
    root: &Path,
    args: &[&str],
    input: Vec<u8>,
    cap: u64,
) -> Result<Vec<u8>> {
    let mut child = command(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("Git did not provide an input stream")?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("Git did not provide an output stream")?
        .take(cap + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > cap {
        if let Err(error) = child.kill() {
            eprintln!("Could not stop Git after a capture error: {error}");
        }
        let _ = child.wait();
        let _ = writer.join();
        read?;
        return Err(format!(
            "A Git result exceeds {} MiB. Narrow the comparison with `--base <rev>` (e.g. `--base HEAD~1`) or review a smaller change set.",
            cap / 1024 / 1024
        )
        .into());
    }
    let status = child.wait()?;
    writer.join().map_err(|_| "Could not write to Git")??;
    if !status.success() {
        return Err(format!("Git failed ({status}) while running {:?}", args[0]).into());
    }
    Ok(bytes)
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run(root, &args, false)?.ok_or_else(|| "Git returned no result".into())
}

pub(crate) fn optional_line(root: &Path, args: &[&str]) -> Result<Option<String>> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run(root, &args, true)?.map(line).transpose()
}

pub(crate) fn line(bytes: Vec<u8>) -> Result<String> {
    let text = String::from_utf8(bytes)?;
    Ok(text.strip_suffix('\n').unwrap_or(&text).to_owned())
}

fn status(root: &Path) -> Result<Vec<u8>> {
    git(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
}

fn parse_status(bytes: &[u8]) -> Result<Vec<ChangedFile>> {
    let mut entries = bytes.split(|byte| *byte == 0).peekable();
    let mut files = Vec::new();
    while let Some(record) = entries.next() {
        if record.is_empty() && entries.peek().is_none() {
            break;
        }
        if record.len() < 4 || record[2] != b' ' {
            return Err("Git returned an invalid status record".into());
        }
        let path = std::str::from_utf8(&record[3..])?.to_owned();
        let previous_path = if record[..2].iter().any(|b| matches!(b, b'R' | b'C')) {
            let original = entries.next().ok_or("Missing original path for a rename")?;
            Some(std::str::from_utf8(original)?.to_owned())
        } else {
            None
        };
        let code = std::str::from_utf8(&record[..2])?;
        let untracked = code == "??";
        files.push(ChangedFile {
            path,
            previous_path,
            status: code.to_owned(),
            staged: !untracked && record[0] != b' ',
            unstaged: !untracked && record[1] != b' ',
            untracked,
            conflict: code.contains('U') || matches!(code, "AA" | "DD"),
            sections: Vec::new(),
        });
    }
    if files.len() > MAX_FILES {
        return Err(format!(
            "{} changed files exceed the {MAX_FILES}-file limit. Commit or stash unrelated changes, or use `review-desk submit --base <rev>` to scope the comparison to a smaller range.",
            files.len()
        )
        .into());
    }
    Ok(files)
}

fn diff(root: &Path, file: &ChangedFile, staged: bool) -> Result<DiffSection> {
    let mut args: Vec<OsString> = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-renames",
        "--submodule=short",
        "--unified=3",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    if staged {
        args.push("--cached".into());
    }
    args.push("--".into());
    args.push((&file.path).into());
    if let Some(previous) = &file.previous_path {
        args.push(previous.into());
    }
    let refs: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let bytes = run(root, &refs, false)?.ok_or("Missing diff output")?;
    let (kind, text) = match String::from_utf8(bytes) {
        Ok(text) if text.is_empty() => ("notice", "Git reports a change without a textual patch. This can happen for submodule working-tree changes.".to_owned()),
        Ok(text) => ("patch", text),
        Err(_) => ("notice", "The diff contains non-UTF-8 bytes; textual preview is unavailable.".to_owned()),
    };
    Ok(DiffSection {
        title: if staged {
            "Staged · HEAD → index"
        } else {
            "Unstaged · index → working tree"
        }
        .into(),
        kind: kind.into(),
        text,
    })
}

fn new_file(root: &Path, relative: &str) -> Result<DiffSection> {
    let path = root.join(relative);
    let metadata = fs::symlink_metadata(&path)?;
    let (kind, text) = if metadata.file_type().is_symlink() {
        (
            "notice",
            format!(
                "Symbolic link → {} (target contents are not read)",
                fs::read_link(&path)?.display()
            ),
        )
    } else if !metadata.is_file() {
        (
            "notice",
            "This is not a regular file; content is not read.".into(),
        )
    } else if metadata.len() > MAX_NEW_FILE {
        (
            "notice",
            format!(
                "New file is {} KiB ({} bytes), over the 256 KiB preview limit — content omitted. Inspect it directly in the repository.",
                metadata.len().div_ceil(1024),
                metadata.len()
            ),
        )
    } else {
        // Take a bounded read as the file can grow after metadata was inspected.
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_NEW_FILE + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_NEW_FILE {
            (
                "notice",
                "File grew beyond the 256 KiB preview limit during capture — content omitted. Inspect it directly in the repository."
                    .into(),
            )
        } else if bytes.contains(&0) {
            (
                "notice",
                "Binary file · textual preview unavailable.".into(),
            )
        } else {
            match String::from_utf8(bytes) {
                Ok(text) => ("new", text),
                Err(_) => (
                    "notice",
                    "Non-UTF-8 file · textual preview unavailable.".into(),
                ),
            }
        }
    };
    Ok(DiffSection {
        title: "New file · not yet tracked by Git".into(),
        kind: kind.into(),
        text,
    })
}

pub fn capture(path: &Path) -> Result<Review> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    let root = PathBuf::from(line(git(&path, &["rev-parse", "--show-toplevel"])?)?);
    let head = optional_line(&root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    let branch = optional_line(&root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let before = status(&root)?;
    let mut files = parse_status(&before)?;
    for file in &mut files {
        if file.untracked {
            file.sections.push(new_file(&root, &file.path)?);
        } else if file.conflict {
            file.sections.push(diff(&root, file, false)?);
        } else {
            if file.staged {
                file.sections.push(diff(&root, file, true)?);
            }
            if file.unstaged {
                file.sections.push(diff(&root, file, false)?);
            }
        }
    }
    // Catch structural changes while collecting. Content-only concurrent writes
    // can still race; this is a captured working copy, not an atomic Git snapshot.
    if status(&root)? != before
        || optional_line(&root, &["rev-parse", "--verify", "--quiet", "HEAD"])? != head
    {
        return Err(
            "The repository changed during capture. Pause writes and capture again.".into(),
        );
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(Review {
        id: format!("{}-{}", now.as_nanos(), std::process::id()),
        captured_at: now.as_secs(),
        repository: root
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("Repository")
            .to_owned(),
        root: root
            .to_str()
            .ok_or("Repository path is not UTF-8")?
            .to_owned(),
        branch,
        head,
        files,
    })
}
