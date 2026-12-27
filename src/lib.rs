pub mod approval_check;
pub mod bridge;
pub mod export;
pub mod feedback;
pub mod git;
pub mod github_actions;
pub mod hook;
pub mod init;
pub mod instant;
pub mod interdiff;
pub mod mcp;
pub mod metrics;
pub mod report;
pub mod snapshot;
pub mod store;
pub mod tutorial;
pub mod web_server;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Instructions for coding agents, shown by `review-desk guide` and the app.
pub const AGENT_GUIDE: &str = "\
Review Desk: guide for coding agents

When you finish a task, submit it for review instead of reporting it as done.
Run this from the repository you changed:

    review-desk submit --title \"Short name for the change\" \\
        --request \"The user's request, word for word\" \\
        --summary \"What you changed and how you checked it\" \\
        --look-for \"Something the reviewer should verify\"

--look-for can be repeated. The command prints a review number. Then wait:

    review-desk feedback <id> --wait 90

The exit status says what happened: 0 approved, 3 changes requested,
4 still waiting (run the same command again), 5 closed. Add --json for
structured output instead of Markdown.

If the reviewer requests changes, the output lists every comment with the
file, line, and surrounding code. Address all of them, then submit a new round:

    review-desk submit --review <id> --summary \"What you changed in response\"

Repeat until the status is approved. Do not commit, push, or merge before
approval unless the user told you to.

The diff compares HEAD at your first submit with the working tree, including
untracked files. If you commit your work, pass --base with the commit or branch
you started from. Later rounds reuse the first round's base.
";
