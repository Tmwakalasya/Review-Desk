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

/// Extract fenced `suggestion` code blocks (```` ```suggestion ```` or `~~~suggestion`)
/// from a comment body, in the order they appear.
pub fn extract_suggestions(body: &str) -> Vec<String> {
    let mut suggestions = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut current: Vec<&str> = Vec::new();

    for raw in body.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed_start = trim_up_to_three_spaces(line);
        if let Some((fence_char, fence_len)) = active_fence {
            if is_closing_fence(trimmed_start, fence_char, fence_len) {
                suggestions.push(current.join("\n"));
                current.clear();
                active_fence = None;
            } else {
                current.push(line);
            }
        } else if let Some(fence) = parse_suggestion_fence(trimmed_start) {
            active_fence = Some(fence);
            current.clear();
        }
    }
    suggestions
}

fn trim_up_to_three_spaces(line: &str) -> &str {
    let mut rest = line;
    for _ in 0..3 {
        if let Some(stripped) = rest.strip_prefix(' ') {
            rest = stripped;
        } else {
            break;
        }
    }
    rest
}

fn parse_suggestion_fence(line: &str) -> Option<(char, usize)> {
    let first = line.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = line.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let info = line[count..].trim();
    if info.eq_ignore_ascii_case("suggestion") {
        Some((first, count))
    } else {
        None
    }
}

fn is_closing_fence(line: &str, fence_char: char, min_len: usize) -> bool {
    let count = line.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && line[count..].trim().is_empty()
}

/// Format all comments on `round` (regardless of review status) as clean Markdown
/// ready to paste into any coding agent.
pub fn render_comments_markdown(review: &Review, round: &Round) -> String {
    let mut out = String::new();
    let number = round.info.number;
    let short_base = round.info.base.get(..7).unwrap_or(&round.info.base);
    let _ = writeln!(out, "# Review #{} · {}\n", review.id, review.title);
    let _ = writeln!(out, "Repository: {}", review.repo_root);
    if let Some(branch) = &round.info.branch {
        let _ = writeln!(out, "Branch: {branch}");
    }
    let _ = writeln!(out, "Base: {short_base} (round {number})");
    if let Some(request) = &review.request {
        let _ = writeln!(out, "Original request: {}", one_line(request));
    }
    let comments = ordered(round);
    if comments.is_empty() {
        out.push_str("\nNo comments on this round.\n");
        return out;
    }
    write_comments(&mut out, round, &comments);
    if comments
        .iter()
        .any(|comment| !extract_suggestions(&comment.body).is_empty())
    {
        out.push_str(
            "\nNote: fenced `suggestion` blocks contain concrete replacement code for the referenced lines.\n",
        );
    }
    out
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
            if comments
                .iter()
                .any(|comment| !extract_suggestions(&comment.body).is_empty())
            {
                out.push_str(
                    "\nNote: fenced `suggestion` blocks contain concrete replacement code for the referenced lines.\n",
                );
            }
            let _ = writeln!(
                out,
                "\nWhen every item is addressed, submit from the repository:\n\n    {}",
                submit_command(review)
            );
        }
    }
    out
}

/// Agent-ready Markdown prompt for pasting comments straight into any coding
/// agent (Claude Code, Cursor, Codex, OpenCode, Gemini CLI, web chat), whether
/// or not a formal verdict has been submitted yet.
///
/// Reuses [`render_comments_markdown`] (and [`extract_suggestions`]) and adds
/// an explicit closing instruction for the receiving agent.
pub fn prompt(review: &Review, round: &Round) -> String {
    let mut out = render_comments_markdown(review, round);
    if !round.comments.is_empty() {
        out.push_str(
            "\n---\nPlease address each item above carefully and keep unrelated code unchanged.\n",
        );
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
            let suggestions = extract_suggestions(&comment.body);
            json!({
                "path": comment.path,
                "line": comment.line,
                "end_line": comment.end_line,
                "side": comment.side,
                "body": comment.body,
                "suggestions": suggestions,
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

/// General notes first, then comments grouped by file in file order and line order.
fn ordered(round: &Round) -> Vec<&Comment> {
    let position = |comment: &Comment| match comment.path.as_deref() {
        None => 0,
        Some(path) => round
            .files
            .iter()
            .position(|f| f.file.path == path)
            .map_or(round.files.len() + 1, |index| index + 1),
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
