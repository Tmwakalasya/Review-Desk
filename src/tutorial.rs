//! A local, scripted agent response against an explicitly isolated tutorial DB.
//! Uses the real review store and diff engine; no repository or agent is needed.
use crate::Result;
use crate::snapshot::{Change, FileChange, Snapshot};
use crate::store::{NewReview, Status, Store};
use similar::TextDiff;
use std::path::Path;

const AGENT: &str = "Simulated agent · tutorial";
const BEFORE: &str = "export function pageItems(items, page, pageSize) {\n  return items;\n}\n";
const FIRST: &str = "export function pageItems(items, page, pageSize) {\n  const start = page * pageSize;\n  return items.slice(start, start + pageSize);\n}\n";
const FIXED: &str = "export function pageItems(items, page, pageSize) {\n  const start = (page - 1) * pageSize;\n  return items.slice(start, start + pageSize);\n}\n";

fn validate_path(db: &Path) -> Result<()> {
    let parent = db
        .parent()
        .ok_or("Tutorial needs its own temporary directory")?;
    let temporary = std::env::temp_dir().canonicalize()?;
    let parent = parent.canonicalize()?;
    if db.file_name().and_then(|s| s.to_str()) != Some("tutorial.db")
        || !parent.starts_with(temporary)
        || !parent
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("review-desk-tutorial-"))
        || db.is_symlink()
    {
        return Err(
            "Tutorial data must live in its own temporary review-desk-tutorial directory".into(),
        );
    }
    Ok(())
}

fn snapshot(db: &Path, after: &str) -> Snapshot {
    Snapshot {
        root: db
            .parent()
            .unwrap()
            .join("Sample project")
            .display()
            .to_string(),
        branch: Some("fix/pagination".into()),
        head: None,
        base: "tutorial-base".into(),
        files: vec![FileChange {
            path: "src/pagination.js".into(),
            previous_path: None,
            change: Change::Modified,
            patch: Some(
                TextDiff::from_lines(BEFORE, after)
                    .unified_diff()
                    .header("a/src/pagination.js", "b/src/pagination.js")
                    .to_string(),
            ),
            notice: None,
            before: Some(BEFORE.into()),
            after: Some(after.into()),
        }],
    }
}

pub fn start(db: &Path) -> Result<i64> {
    validate_path(db)?;
    let mut store = Store::open(db)?;
    if !store.list(true)?.is_empty() {
        return Err("This tutorial already has reviews. Start a new tutorial to replay it.".into());
    }
    store.create_review(&NewReview {
        title: "Paginate a list",
        request: Some("Show 10 items per page. Page 1 must start with the first item."),
        look_for: &["With page = 1 and pageSize = 10, where does the slice start?".into()],
        agent: Some(AGENT), summary: Some("Added a page offset and sliced the list. This first attempt has an off-by-one error for you to review."), session: None,
    }, &snapshot(db, FIRST))
}

pub fn advance(db: &Path, id: i64) -> Result<i64> {
    validate_path(db)?;
    let mut store = Store::open(db)?;
    let review = store.review(id)?;
    if review.agent.as_deref() != Some(AGENT)
        || review.repo_root != snapshot(db, FIRST).root
        || review.rounds.len() != 1
        || review.status != Status::ChangesRequested
    {
        return Err(
            "Add a comment and request changes on the first tutorial round before continuing."
                .into(),
        );
    }
    store.add_round(id, Some("Simulated response: subtracted 1 from the page before calculating the offset. Page 1 now starts at item 0."), None, &snapshot(db, FIXED))
}
