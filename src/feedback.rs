//! The reviewer's decision, written for the agent that has to act on it.
use crate::store::{Comment, Review, Round, Side, Status};
use std::fmt::Write;

const CONTEXT_LINES: usize = 2;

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
                "Status: waiting for review (round {number}). No feedback yet.\n\nTo wait for a decision:\n\n    review-desk feedback {} --wait 600",
                review.id
            );
        }
        Status::Approved => {
            let _ = writeln!(
                out,
                "Status: approved (round {number}). No changes requested."
            );
            if !round.comments.is_empty() {
                out.push_str("\nNotes from the reviewer:\n");
                write_comments(&mut out, round);
            }
        }
        Status::ChangesRequested => {
            let count = round.comments.len();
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
            write_comments(&mut out, round);
            let _ = writeln!(
                out,
                "\nWhen every item is addressed, submit from the repository:\n\n    review-desk submit --review {} --summary \"What you changed in response\"",
                review.id
            );
        }
    }
    out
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
    comments.sort_by_key(|c| (position(c), c.line.unwrap_or(0), c.id));
    comments
}

fn write_comments(out: &mut String, round: &Round) {
    for (index, comment) in ordered(round).into_iter().enumerate() {
        let heading = match (&comment.path, comment.line, comment.side) {
            (None, _, _) => "General".to_owned(),
            (Some(path), None, _) => format!("{path} (whole file)"),
            (Some(path), Some(line), Some(Side::Old)) => {
                format!("{path}, line {line} of the base version (a removed line)")
            }
            (Some(path), Some(line), _) => format!("{path}:{line}"),
        };
        let _ = writeln!(out, "\n## {}. {heading}\n", index + 1);
        if let Some(excerpt) = excerpt(round, comment) {
            out.push_str(&excerpt);
            out.push('\n');
        }
        let _ = writeln!(out, "{}", comment.body);
    }
}

/// The commented line with a little context, as captured in this round.
fn excerpt(round: &Round, comment: &Comment) -> Option<String> {
    let (path, line) = (comment.path.as_ref()?, comment.line? as usize);
    let file = round.files.iter().find(|f| &f.file.path == path)?;
    let text = match comment.side {
        Some(Side::Old) => file.file.before.as_deref()?,
        _ => file.file.after.as_deref()?,
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = line.saturating_sub(CONTEXT_LINES + 1);
    let end = (line + CONTEXT_LINES).min(lines.len());
    let width = end.to_string().len();
    let body: String = (start..end)
        .map(|i| {
            let marker = if i + 1 == line { '>' } else { ' ' };
            format!("{marker} {:>width$} | {}\n", i + 1, lines[i])
        })
        .collect();
    let longest = body.split(|c| c != '~').map(str::len).max().unwrap_or(0);
    let fence = "~".repeat(longest.max(2) + 1);
    Some(format!("{fence}\n{body}{fence}\n"))
}
