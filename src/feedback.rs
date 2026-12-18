//! The reviewer's decision, written for the agent that has to act on it: as
//! Markdown to read, as JSON to parse, and as an exit status to branch on.
use crate::store::{Comment, Review, Round, Side, Status};
use serde_json::{Value, json};
use std::fmt::Write;

const CONTEXT_LINES: usize = 2;

/// How long an agent should wait per call. Agent tools often stop a command
/// after two minutes; a short wait repeated on exit status 4 always fits.
pub const SUGGESTED_WAIT: u64 = 90;

/// Exit status of `review-desk feedback`, so an agent can branch without
/// parsing text: 0 approved, 3 changes requested, 4 still waiting, 5 closed.
pub fn exit_code(status: Status) -> u8 {
    match status {
        Status::Approved => 0,
        Status::ChangesRequested => 3,
        Status::NeedsReview => 4,
        Status::Closed => 5,
    }
}

fn wait_command(review: &Review) -> String {
    format!("review-desk feedback {} --wait {SUGGESTED_WAIT}", review.id)
}

fn submit_command(review: &Review) -> String {
    format!(
        "review-desk submit --review {} --summary \"What you changed in response\"",
        review.id
    )
}

/// Comments the agent may see: none until the reviewer has decided, so a
/// half-finished review never leaks out early.
fn visible<'a>(review: &Review, round: &'a Round) -> Vec<&'a Comment> {
    match review.status {
        Status::ChangesRequested | Status::Approved => ordered(round),
        Status::NeedsReview | Status::Closed => Vec::new(),
    }
}

/// Markdown an agent can follow without any other context.
pub fn render(review: &Review, round: &Round) -> String {
    let mut out = String::new();
    let number = round.info.number;
    let _ = writeln!(out, "# Review #{} · {}\n", review.id, review.title);
    let _ = writeln!(out, "Repository: {}", review.repo_root);
    if let Some(request) = &review.request {
        let _ = writeln!(out, "Original request: {}", one_line(request));
    }
    out.push('\n');
    match review.status {
        Status::Closed => {
            out.push_str(
                "Status: closed. The reviewer closed this review; no further work is expected.\n",
            );
        }
        Status::NeedsReview => {
            let _ = writeln!(
                out,
                "Status: waiting for review (round {number}). No feedback yet.\n\nCheck again with the same command; exit status 4 means still waiting:\n\n    {}",
                wait_command(review)
            );
        }
        Status::Approved => {
            let _ = writeln!(
                out,
                "Status: approved (round {number}). No changes requested."
            );
            if !round.comments.is_empty() {
                out.push_str("\nNotes from the reviewer:\n");
                write_comments(&mut out, round, &visible(review, round));
            }
        }
        Status::ChangesRequested => {
            let comments = visible(review, round);
            let count = comments.len();
            let _ = writeln!(
                out,
                "Status: changes requested on round {number}. Address {} below, then submit round {}.",
                if count == 1 {
                    "the item".to_owned()
                } else {
                    format!("all {count} items")
                },
                number + 1
            );
            write_comments(&mut out, round, &comments);
            let _ = writeln!(
                out,
                "\nWhen every item is addressed, submit from the repository:\n\n    {}",
                submit_command(review)
            );
        }
    }
    out
}

/// The same decision as structured data.
pub fn json(review: &Review, round: &Round) -> Value {
    let comments: Vec<Value> = visible(review, round)
        .into_iter()
        .map(|comment| {
            let context = context(round, comment).map(|lines| {
                lines
                    .into_iter()
                    .map(|(line, text)| json!({ "line": line, "text": text }))
                    .collect::<Vec<_>>()
            });
            json!({
                "path": comment.path,
                "line": comment.line,
                "end_line": comment.end_line,
                "side": comment.side,
                "body": comment.body,
                "context": context,
            })
        })
        .collect();
    let next = match review.status {
        Status::ChangesRequested => Some(submit_command(review)),
        Status::NeedsReview => Some(wait_command(review)),
        Status::Approved | Status::Closed => None,
    };
    json!({
        "review": review.id,
        "title": review.title,
        "status": review.status,
        "round": round.info.number,
        "request": review.request,
        "comments": comments,
        "next": next,
    })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// General notes first, then comments in file order and line order.
fn ordered(round: &Round) -> Vec<&Comment> {
    let position = |comment: &Comment| {
        comment
            .path
            .as_ref()
            .and_then(|path| round.files.iter().position(|f| &f.file.path == path))
            .map_or(0, |index| index + 1)
    };
    let mut comments: Vec<&Comment> = round.comments.iter().collect();
    comments.sort_by_key(|c| {
        (
            position(c),
            c.line.unwrap_or(0),
            c.end_line.unwrap_or(0),
            c.id,
        )
    });
    comments
}

fn write_comments(out: &mut String, round: &Round, comments: &[&Comment]) {
    for (index, comment) in comments.iter().enumerate() {
        let heading = match (&comment.path, comment.line, comment.end_line, comment.side) {
            (None, _, _, _) => "General".to_owned(),
            (Some(path), None, _, _) => format!("{path} (whole file)"),
            (Some(path), Some(start), Some(end), Some(Side::Old)) if end > start => {
                format!("{path}, lines {start}-{end} of the base version")
            }
            (Some(path), Some(start), Some(end), _) if end > start => {
                format!("{path}:{start}-{end}")
            }
            (Some(path), Some(line), _, Some(Side::Old)) => {
                format!("{path}, line {line} of the base version (a removed line)")
            }
            (Some(path), Some(line), _, _) => format!("{path}:{line}"),
        };
        let _ = writeln!(out, "\n## {}. {heading}\n", index + 1);
        if let Some(excerpt) = excerpt(round, comment) {
            out.push_str(&excerpt);
            out.push('\n');
        }
        let _ = writeln!(out, "{}", comment.body);
    }
}

/// The commented line or range and its neighbours, as captured in this round.
fn context<'a>(round: &'a Round, comment: &Comment) -> Option<Vec<(usize, &'a str)>> {
    let path = comment.path.as_ref()?;
    let start_line = usize::try_from(comment.line?).ok()?;
    let end_line = comment
        .end_line
        .and_then(|end| usize::try_from(end).ok())
        .unwrap_or(start_line)
        .max(start_line);
    let file = round.files.iter().find(|f| &f.file.path == path)?;
    let text = match comment.side {
        Some(Side::Old) => file.file.before.as_deref()?,
        _ => file.file.after.as_deref()?,
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = start_line
        .saturating_sub(CONTEXT_LINES + 1)
        .min(lines.len());
    let end = end_line.saturating_add(CONTEXT_LINES).min(lines.len());
    Some((start..end).map(|i| (i + 1, lines[i])).collect())
}

fn excerpt(round: &Round, comment: &Comment) -> Option<String> {
    let start_line = usize::try_from(comment.line?).ok()?;
    let end_line = comment
        .end_line
        .and_then(|end| usize::try_from(end).ok())
        .unwrap_or(start_line)
        .max(start_line);
    let lines = context(round, comment)?;
    let width = lines
        .last()
        .map_or(1, |(number, _)| number.to_string().len());
    let body: String = lines
        .iter()
        .map(|(number, text)| {
            let marker = if (start_line..=end_line).contains(number) {
                '>'
            } else {
                ' '
            };
            format!("{marker} {number:>width$} | {text}\n")
        })
        .collect();
    let longest = body.split(|c| c != '~').map(str::len).max().unwrap_or(0);
    let fence = "~".repeat(longest.max(2) + 1);
    Some(format!("{fence}\n{body}{fence}\n"))
}
