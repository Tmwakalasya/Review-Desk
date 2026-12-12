//! Snapshot data for the external scanner. Only known filenames can be materialized.
//! A companion omitted from the diff comes from the pinned base, never a later checkout.
use super::ManifestDetector;
use crate::Result;
use crate::config::{CONFIG_FILE, RepoConfig, parse_toml};
use crate::git::{MAX_GIT_OUTPUT, git};
use crate::snapshot::{Change, FileChange};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Text(String),
    Absent,
    Unavailable,
}

pub type Files = BTreeMap<String, Input>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Inputs {
    pub base: Files,
    pub candidate: Files,
    pub config: RepoConfig,
}

pub fn family(name: &str) -> &'static [&'static str] {
    match name {
        "package.json" | "package-lock.json" | "npm-shrinkwrap.json" => {
            &["package.json", "package-lock.json", "npm-shrinkwrap.json"]
        }
        "go.mod" | "go.sum" => &["go.mod", "go.sum"],
        "requirements.txt" => &["requirements.txt"],
        _ => &[],
    }
}

fn base_inputs(root: &Path, base: &str, paths: &BTreeSet<String>) -> Result<Files> {
    let mut inputs: Files = paths.iter().map(|p| (p.clone(), Input::Absent)).collect();
    let mut args = vec!["ls-tree", "-z", base, "--"];
    args.extend(paths.iter().map(String::as_str));
    let mut remaining = 64 * 1024 * 1024;
    for record in git(root, &args)?
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
    {
        let (header, path) = std::str::from_utf8(record)?
            .split_once('\t')
            .ok_or("Invalid Git tree entry")?;
        let Some(item) = inputs.get_mut(path) else {
            continue;
        };
        let mut fields = header.split_whitespace();
        let mode = fields.next();
        if !matches!(mode, Some("100644" | "100755")) || fields.next() != Some("blob") {
            *item = Input::Unavailable;
            continue;
        }
        let oid = fields.next().ok_or("Missing Git object")?;
        let bytes = String::from_utf8(git(root, &["cat-file", "-s", oid])?)?
            .trim()
            .parse::<usize>()?;
        if bytes > remaining || bytes > crate::git::MAX_GIT_OUTPUT as usize {
            *item = Input::Unavailable;
            continue;
        }
        remaining -= bytes;
        *item = match String::from_utf8(git(root, &["cat-file", "blob", oid])?) {
            Ok(text) if !text.contains('\0') => Input::Text(text),
            _ => Input::Unavailable,
        };
    }
    Ok(inputs)
}

fn large_lock(path: &Path, remaining: &mut u64) -> Result<Input> {
    let metadata = std::fs::symlink_metadata(path)?;
    let limit = (*remaining).min(MAX_GIT_OUTPUT);
    if !metadata.is_file()
        || metadata.len() <= crate::snapshot::MAX_CONTENT
        || metadata.len() > limit
    {
        return Ok(Input::Unavailable);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != metadata.len() || bytes.contains(&0) {
        return Ok(Input::Unavailable);
    }
    *remaining -= metadata.len();
    Ok(String::from_utf8(bytes)
        .map(Input::Text)
        .unwrap_or(Input::Unavailable))
}

impl Inputs {
    pub fn capture(root: &Path, base: &str, changes: &[FileChange]) -> Result<Self> {
        let mut paths = BTreeSet::from([CONFIG_FILE.to_owned()]);
        for change in changes {
            for path in std::iter::once(&change.path).chain(change.previous_path.iter()) {
                if ManifestDetector::classify(path).is_none() {
                    continue;
                }
                let (prefix, name) = split(path);
                paths.insert(path.clone());
                for companion in family(name) {
                    paths.insert(format!("{prefix}{companion}"));
                }
            }
        }
        let mut original = base_inputs(root, base, &paths)?;
        let mut config = RepoConfig::load(root)?;
        if let Some(change) = changes.iter().find(|file| file.path == CONFIG_FILE)
            && let Some(text) = change.after.as_deref()
        {
            config.restrict(&parse_toml(text)?);
        }
        match original.remove(CONFIG_FILE) {
            Some(Input::Text(text)) => config.restrict(
                &parse_toml(&text).map_err(|e| format!("Invalid base {CONFIG_FILE}: {e}"))?,
            ),
            Some(Input::Unavailable) => return Err("Cannot verify base .review-desk.toml".into()),
            _ => {}
        }
        let mut candidate = original.clone();
        let mut remaining = 64 * 1024 * 1024u64;
        // Apply removals before additions, so a rename cannot erase a replacement.
        for file in changes {
            if let Some(old) = &file.previous_path
                && let Some(slot) = candidate.get_mut(old)
            {
                *slot = Input::Absent;
            }
        }
        for file in changes {
            if let Some(slot) = candidate.get_mut(&file.path) {
                *slot = if file.change == Change::Deleted {
                    Input::Absent
                } else if file
                    .notice
                    .as_deref()
                    .is_some_and(|s| s.contains("Unresolved merge conflict"))
                {
                    Input::Unavailable
                } else if let Some(text) = &file.after {
                    Input::Text(text.clone())
                } else if matches!(
                    split(&file.path).1,
                    "package-lock.json" | "npm-shrinkwrap.json"
                ) {
                    // The diff viewer deliberately elides text over 512 KiB. Capture
                    // larger npm locks separately, then verify them again below.
                    large_lock(root.join(&file.path).as_path(), &mut remaining)?
                } else {
                    Input::Unavailable
                };
            }
        }
        // Detect ignored companions, files changed during capture and unsafe files.
        // Never include ignored file contents in a round or a registry lookup.
        for (path, input) in &mut candidate {
            if family(split(path).1).is_empty() {
                continue;
            }
            let full = root.join(path);
            match std::fs::symlink_metadata(&full) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && *input == Input::Absent => {}
                Ok(m) if m.is_file() && matches!(input, Input::Text(_)) => {
                    if let Input::Text(text) = input
                        && (m.len() != text.len() as u64
                            || std::fs::read(&full)? != text.as_bytes())
                    {
                        return Err(format!(
                            "{path} changed while capturing dependency evidence. Retry submission."
                        )
                        .into());
                    }
                }
                _ => *input = Input::Unavailable,
            }
        }
        Ok(Self {
            base: original,
            candidate,
            config,
        })
    }
}

pub fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |i| i + 1))
}
