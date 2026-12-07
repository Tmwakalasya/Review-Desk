//! Compare two rounds of one review: what the agent changed since you last looked.
use crate::snapshot::Change;
use crate::store::{Round, RoundFile};
use serde::Serialize;
use similar::TextDiff;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The file's text differs between the two rounds.
    Changed,
    /// The file did not exist in the earlier round.
    Created,
    /// The file existed in the earlier round and is now gone.
    Removed,
    /// Something changed, but one side is binary or too large to compare.
    Unreadable,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileInterdiff {
    pub path: String,
    pub kind: Kind,
    /// Unified diff from the earlier round's version to the later one's.
    pub patch: Option<String>,
    /// Set when the later round no longer changes the file at all.
    pub back_to_base: bool,
}

/// A file's content as of one round.
#[derive(PartialEq)]
enum State<'a> {
    Text(&'a str),
    Absent,
    Unknown,
}

fn in_round(file: &RoundFile) -> State<'_> {
    if file.file.change == Change::Deleted {
        return State::Absent;
    }
    file.file
        .after
        .as_deref()
        .map_or(State::Unknown, State::Text)
}

/// A file a round does not touch matches the base, which the other round recorded.
fn at_base(other: &RoundFile) -> State<'_> {
    if other.file.change == Change::Added {
        return State::Absent;
    }
    other
        .file
        .before
        .as_deref()
        .map_or(State::Unknown, State::Text)
}

fn find<'a>(round: &'a Round, path: &str) -> Option<&'a RoundFile> {
    round.files.iter().find(|file| file.file.path == path)
}

fn patch(old: &str, new: &str, path: &str, from: i64, to: i64) -> String {
    TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(
            &format!("round {from}/{path}"),
            &format!("round {to}/{path}"),
        )
        .to_string()
}

/// Files whose content differs between `earlier` and `later`, in `later`'s order.
/// Rounds are assumed to share a base; a moved base can surface as changes.
pub fn between(earlier: &Round, later: &Round) -> Vec<FileInterdiff> {
    let mut paths: Vec<&str> = later.files.iter().map(|f| f.file.path.as_str()).collect();
    for file in &earlier.files {
        if !paths.contains(&file.file.path.as_str()) {
            paths.push(&file.file.path);
        }
    }
    let (from, to) = (earlier.info.number, later.info.number);
    let mut result = Vec::new();
    for path in paths {
        let (old_file, new_file) = (find(earlier, path), find(later, path));
        let old = match (old_file, new_file) {
            (Some(file), _) => in_round(file),
            (None, Some(file)) => at_base(file),
            (None, None) => continue,
        };
        let new = match (new_file, old_file) {
            (Some(file), _) => in_round(file),
            (None, Some(file)) => at_base(file),
            (None, None) => continue,
        };
        let (kind, patch) = match (&old, &new) {
            (State::Text(a), State::Text(b)) if a == b => continue,
            (State::Absent, State::Absent) => continue,
            (State::Text(a), State::Text(b)) => (Kind::Changed, Some(patch(a, b, path, from, to))),
            (State::Absent, State::Text(b)) => (Kind::Created, Some(patch("", b, path, from, to))),
            (State::Text(a), State::Absent) => (Kind::Removed, Some(patch(a, "", path, from, to))),
            (State::Absent, State::Unknown) => (Kind::Created, None),
            (State::Unknown, State::Absent) => (Kind::Removed, None),
            (State::Unknown, _) | (_, State::Unknown) => {
                // Without both texts, an identical patch is the best evidence of no change.
                let same = matches!((old_file, new_file), (Some(a), Some(b)) if a.file == b.file);
                if same {
                    continue;
                }
                (Kind::Unreadable, None)
            }
        };
        result.push(FileInterdiff {
            path: path.to_owned(),
            kind,
            patch,
            back_to_base: new_file.is_none(),
        });
    }
    result
}
