//! Claude Code hooks that hold a session until the review it submitted is
//! decided. `review-desk init --require-approval` installs them in Claude
//! Code's user settings:
//!
//! - `hook session-start` reads the session ID Claude Code passes on stdin and
//!   exports it as `REVIEW_DESK_SESSION` through `CLAUDE_ENV_FILE`, so the
//!   session's `review-desk submit` records which session sent each round.
//! - `hook stop` blocks the session from finishing while the latest round of
//!   an open review is one it submitted, and tells it exactly what to run.
//!
//! Both fail open: a problem reading the input or the database lets the agent
//! stop rather than trapping it. Claude Code does not run Stop hooks when the
//! user interrupts, so the person can always take over.
use crate::Result;
use crate::store::{Status, Store};
use serde::Deserialize;
use serde_json::json;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

/// The environment variable `submit` reads the session ID from.
pub const SESSION_VAR: &str = "REVIEW_DESK_SESSION";

#[derive(Deserialize)]
struct HookInput {
    session_id: Option<String>,
}

/// Session IDs are stored and written into a shell file, so only plain IDs
/// (Claude Code uses UUIDs) are accepted.
pub fn valid_session(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

/// `REVIEW_DESK_SESSION`, if it is set to a valid session ID.
pub fn session_from_env() -> Option<String> {
    std::env::var(SESSION_VAR)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| valid_session(value))
}

fn session_id(input: &str) -> Result<String> {
    let input: HookInput = serde_json::from_str(input)
        .map_err(|error| format!("The hook input is not the JSON Claude Code sends: {error}"))?;
    let id = input.session_id.ok_or("The hook input has no session_id")?;
    if !valid_session(&id) {
        return Err(format!("Unexpected session ID {id:?}").into());
    }
    Ok(id)
}

/// SessionStart: append `export REVIEW_DESK_SESSION=...` to `env_file`
/// (Claude Code's `CLAUDE_ENV_FILE`), which Claude Code runs before each of
/// the session's shell commands. Without an env file there is nothing to do.
pub fn session_start(input: &str, env_file: Option<&Path>) -> Result<()> {
    let id = session_id(input)?;
    let Some(env_file) = env_file else {
        return Ok(());
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(env_file)
        .map_err(|error| format!("Cannot open {}: {error}", env_file.display()))?;
    writeln!(file, "export {SESSION_VAR}='{id}'")?;
    Ok(())
}

/// Stop: the JSON that keeps the session going, or `None` to let it finish.
/// `command` is how the agent should run review-desk in the instructions.
pub fn stop(input: &str, database: &Path, command: &str) -> Result<Option<String>> {
    let Ok(id) = session_id(input) else {
        return Ok(None);
    };
    // Never create a database just because a session ended.
    if !database.is_file() {
        return Ok(None);
    }
    let waiting = Store::open(database)?.waiting_on_session(&id)?;
    if waiting.is_empty() {
        return Ok(None);
    }
    let reasons: Vec<String> = waiting
        .iter()
        .map(|(review, round)| {
            let id = review.id;
            let title = &review.title;
            if review.status == Status::ChangesRequested {
                format!(
                    "Review Desk: the reviewer requested changes on review #{id} \"{title}\" (round {round}), so this task is not finished. \
Run `{command} feedback {id}` to read every comment and address all of them. Then submit the next round from the repository with \
`{command} submit --review {id} --summary \"What you changed in response\"` and wait for the decision with `{command} feedback {id} --wait 90`."
                )
            } else {
                format!(
                    "Review Desk: review #{id} \"{title}\" (round {round}) is waiting for the reviewer's decision, so this task is not finished. \
Run `{command} feedback {id} --wait 90`, and run it again each time it exits with status 4 (still waiting). \
Exit status 0 means approved, and then you may finish."
                )
            }
        })
        .collect();
    Ok(Some(
        json!({ "decision": "block", "reason": reasons.join("\n\n") }).to_string(),
    ))
}
