//! Compare two rounds of one review: what the agent changed since you last looked.
use crate::snapshot::Change;
use crate::store::{Round, RoundFile, RoundInfo};
use serde::Serialize;
use similar::TextDiff;

/// Why a particular earlier round was chosen as the interdiff baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaselineReason {
    /// The most recent earlier round that received a reviewer verdict.
    LastReviewed,
    /// Fallback when no earlier round has a recorded verdict.
    PreviousRound,
    /// Explicitly chosen by the caller.
    Explicit,
}

/// Resolved baseline selection for comparing against a target round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Baseline {
    pub round: i64,
    pub reason: BaselineReason,
    /// True when one or more intermediate unreviewed rounds sit between `round` and the target.
    pub cumulative: bool,
    /// Number of intermediate rounds spanned by this comparison.
    pub skipped_rounds: i64,
}

/// Complete comparison of a target round against its resolved baseline.
#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub earlier: i64,
    pub later: i64,
    pub baseline_reason: BaselineReason,
    pub cumulative: bool,
    pub skipped_rounds: i64,
    pub base_moved: bool,
    pub files: Vec<FileInterdiff>,
}

/// The most recent round strictly before `before_round` that received a reviewer verdict.
pub fn latest_reviewed_round(rounds: &[RoundInfo], before_round: i64) -> Option<i64> {
    rounds
        .iter()
        .filter(|round| round.number < before_round && round.verdict.is_some())
        .map(|round| round.number)
        .max()
}

/// Choose the default comparison baseline for `target_round`:
/// the last reviewed/decided round before `target_round` when one exists
/// (producing a cumulative interdiff across intermediate unreviewed rounds),
/// otherwise the immediately preceding round.
pub fn default_baseline(rounds: &[RoundInfo], target_round: i64) -> Option<Baseline> {
    if target_round <= 1 {
        return None;
    }
    if let Some(reviewed) = latest_reviewed_round(rounds, target_round) {
        let skipped_rounds = (target_round - reviewed - 1).max(0);
        return Some(Baseline {
            round: reviewed,
            reason: BaselineReason::LastReviewed,
            cumulative: skipped_rounds > 0,
            skipped_rounds,
        });
    }
    let previous = rounds
        .iter()
        .filter(|round| round.number < target_round)
        .map(|round| round.number)
        .max()?;
    let skipped_rounds = (target_round - previous - 1).max(0);
    Some(Baseline {
        round: previous,
        reason: BaselineReason::PreviousRound,
        cumulative: skipped_rounds > 0,
        skipped_rounds,
    })
}

/// Build a full interdiff comparison with baseline metadata.
pub fn compare(earlier: &Round, later: &Round, reason: BaselineReason) -> Comparison {
    let skipped_rounds = (later.info.number - earlier.info.number - 1).max(0);
    Comparison {
        earlier: earlier.info.number,
        later: later.info.number,
        baseline_reason: reason,
        cumulative: skipped_rounds > 0,
        skipped_rounds,
        base_moved: earlier.info.base != later.info.base,
        files: between(earlier, later),
    }
}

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
