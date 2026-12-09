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

/// Resolve by filesystem path, not rename record: a rename removes its source
/// and creates its destination. The source's `before` is not the destination's base.
fn at_path<'a>(round: &'a Round, other: &'a Round, path: &str) -> State<'a> {
    if let Some(file) = round.files.iter().find(|f| f.file.path == path) {
        return in_round(file);
    }
    if round
        .files
        .iter()
        .any(|f| f.file.previous_path.as_deref() == Some(path))
    {
        return State::Absent;
    }
    for file in &other.files {
        if file.file.previous_path.as_deref() == Some(path) {
            return file
                .file
                .before
                .as_deref()
                .map_or(State::Unknown, State::Text);
        }
        if file.file.path == path {
            if matches!(file.file.change, Change::Added | Change::Renamed) {
                return State::Absent;
            }
            return file
                .file
                .before
                .as_deref()
                .map_or(State::Unknown, State::Text);
        }
    }
    State::Unknown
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
    let mut paths: Vec<&str> = Vec::new();
    for file in later.files.iter().chain(&earlier.files) {
        for path in
            std::iter::once(file.file.path.as_str()).chain(file.file.previous_path.as_deref())
        {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let (from, to) = (earlier.info.number, later.info.number);
    let mut result = Vec::new();
    for path in paths {
        let new_file = later.files.iter().find(|f| f.file.path == path);
        let old = at_path(earlier, later, path);
        let new = at_path(later, earlier, path);
        let (kind, patch) = match (&old, &new) {
            (State::Text(a), State::Text(b)) if a == b => {
                // Text equality does not imply mode/type equality. Older rounds
                // have no mode notice; keep metadata-only records visible too.
                let old_file = earlier.files.iter().find(|f| f.file.path == path);
                if old_file.map(|f| (&f.file.change, &f.file.notice))
                    != new_file.map(|f| (&f.file.change, &f.file.notice))
                {
                    (Kind::Changed, None)
                } else {
                    continue;
                }
            }
            (State::Absent, State::Absent) => continue,
            (State::Text(a), State::Text(b)) => (Kind::Changed, Some(patch(a, b, path, from, to))),
            (State::Absent, State::Text(b)) => (Kind::Created, Some(patch("", b, path, from, to))),
            (State::Text(a), State::Absent) => (Kind::Removed, Some(patch(a, "", path, from, to))),
            (State::Absent, State::Unknown) => (Kind::Created, None),
            (State::Unknown, State::Absent) => (Kind::Removed, None),
            (State::Unknown, _) | (_, State::Unknown) => {
                // Missing content is not evidence of equality. In particular,
                // binary and oversized files can change with identical notices.
                (Kind::Unreadable, None)
            }
        };
        result.push(FileInterdiff {
            path: path.to_owned(),
            kind,
            patch,
            back_to_base: new_file.is_none()
                && !later
                    .files
                    .iter()
                    .any(|f| f.file.previous_path.as_deref() == Some(path)),
        });
    }
    result
}
