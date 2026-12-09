mod common;
use common::Repository;
use review_desk::init::{self, Agent};
use std::{fs, process::Command};

#[test]
fn cli_preview_writes_nothing_and_apply_is_repeatable() {
    let repo = Repository::new();
    repo.write("AGENTS.md", "# My rules\nKeep this.\n");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--json"])
            .args(extra)
            .current_dir(&repo.0)
            .env("CLAUDE_CONFIG_DIR", repo.0.join("private-settings"))
            .output()
            .unwrap()
    };
    let preview = run(&["--preview"]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert!(!repo.0.join("CLAUDE.md").exists());
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        "# My rules\nKeep this.\n"
    );
    assert!(run(&[]).status.success());
    let first = fs::read(repo.0.join("AGENTS.md")).unwrap();
    assert!(String::from_utf8_lossy(&first).starts_with("# My rules\nKeep this.\n"));
    assert_eq!(
        fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    assert!(run(&[]).status.success());
    assert_eq!(fs::read(repo.0.join("AGENTS.md")).unwrap(), first);
    assert!(!repo.0.join("private-settings").exists());
}

#[test]
fn both_agents_are_configured_for_every_existing_file_combination() {
    for existing in [
        &[][..],
        &["CLAUDE.md"],
        &["AGENTS.md"],
        &["CLAUDE.md", "AGENTS.md"],
    ] {
        let repo = Repository::new();
        for name in existing {
            repo.write(name, "Keep my existing rules.\n");
        }
        let plan = init::preview(&repo.0, Agent::Both, "review-desk", false).unwrap();
        init::apply(&plan).unwrap();
        let agents = fs::read_to_string(repo.0.join("AGENTS.md")).unwrap();
        let claude = fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap();
        assert!(agents.contains("review-desk submit"));
        assert!(claude.contains("review-desk submit") || claude.contains("@AGENTS.md"));
        for name in existing {
            assert!(
                fs::read_to_string(repo.0.join(name))
                    .unwrap()
                    .starts_with("Keep my existing rules.")
            );
        }
    }
}

#[test]
fn existing_review_desk_references_are_preserved_and_setup_is_repeatable() {
    for agent in ["codex", "both"] {
        for original in [
            "# Project overview\nAn agent runs `review-desk submit` when it finishes a task; the reviewer reads the diff in a native Mac app.\nKeep the project rules below.\n",
            "My own review-desk submit instructions\n",
        ] {
            let repo = Repository::new();
            repo.write("AGENTS.md", original);
            let run = |extra: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_review-desk"))
                    .args(["init", "--agent", agent, "--json"])
                    .args(extra)
                    .current_dir(&repo.0)
                    .output()
                    .unwrap()
            };
            let preview = run(&["--preview"]);
            assert!(
                preview.status.success(),
                "{}",
                String::from_utf8_lossy(&preview.stderr)
            );
            let plan: init::Setup = serde_json::from_slice(&preview.stdout).unwrap();
            let instructions = plan
                .steps
                .iter()
                .find(|step| {
                    std::path::Path::new(&step.path)
                        .file_name()
                        .is_some_and(|name| name == "AGENTS.md")
                })
                .unwrap();
            let expected = instructions.after.as_ref().unwrap();
            assert!(expected.starts_with(original));
            assert!(expected.contains("<!-- review-desk:"));
            assert!(expected.contains("<!-- /review-desk -->"));
            assert_eq!(
                fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
                original
            );
            assert!(!repo.0.join("CLAUDE.md").exists());

            let applied = run(&[]);
            assert!(
                applied.status.success(),
                "{}",
                String::from_utf8_lossy(&applied.stderr)
            );
            assert_eq!(
                fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
                *expected
            );
            assert!(run(&[]).status.success());
            assert_eq!(
                fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
                *expected
            );
            assert_eq!(repo.0.join("CLAUDE.md").exists(), agent == "both");
        }
    }
}

#[test]
fn stale_previews_and_broken_markers_are_not_overwritten() {
    let repo = Repository::new();
    let plan = init::preview(&repo.0, Agent::Both, "review-desk", false).unwrap();
    repo.write("AGENTS.md", "A concurrent edit\n");
    assert!(
        init::apply(&plan)
            .unwrap_err()
            .to_string()
            .contains("changed since the preview")
    );
    assert!(!repo.0.join("CLAUDE.md").exists());
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        "A concurrent edit\n"
    );
    repo.write("AGENTS.md", "<!-- /review-desk -->\n");
    assert!(init::preview(&repo.0, Agent::Both, "review-desk", false).is_err());
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        "<!-- /review-desk -->\n"
    );
    assert!(!repo.0.join("CLAUDE.md").exists());
}

#[test]
fn bundled_cli_path_is_quoted_and_only_the_selected_agent_file_is_changed() {
    let repo = Repository::new();
    let command = repo.0.join("Review Desk's CLI");
    fs::write(&command, "placeholder").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert!(init::preview(&repo.0, Agent::Claude, command.to_str().unwrap(), false).is_err());
        fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let plan = init::preview(&repo.0, Agent::Claude, command.to_str().unwrap(), false).unwrap();
    init::apply(&plan).unwrap();
    let text = fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap();
    #[cfg(unix)]
    assert!(text.contains("Review Desk'\"'\"'s CLI' submit"));
    #[cfg(windows)]
    assert!(text.contains(&format!(
        "& '{}' submit",
        command.to_str().unwrap().replace('\'', "''")
    )));
    assert!(!repo.0.join("AGENTS.md").exists());
    let again = init::preview(&repo.0, Agent::Claude, command.to_str().unwrap(), false).unwrap();
    assert!(again.steps.iter().all(|s| s.after.is_none()));
}

#[test]
fn app_generated_command_submits_to_the_same_inbox_even_without_agent_environment() {
    let repo = Repository::new();
    let db = repo.0.join(".git/inbox with spaces.db");
    let plan = init::preview_for_database(
        &repo.0,
        Agent::Claude,
        env!("CARGO_BIN_EXE_review-desk"),
        false,
        Some(db.to_str().unwrap()),
    )
    .unwrap();
    init::apply(&plan).unwrap();
    let instructions = std::fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap();
    let command = instructions
        .lines()
        .find(|line| line.contains(" submit --title"))
        .unwrap()
        .split(" submit --title")
        .next()
        .unwrap()
        .trim();
    #[cfg(unix)]
    let output = Command::new("/bin/sh")
        .args([
            "-c",
            &format!("{command} submit --title 'First connected review'"),
        ])
        .current_dir(&repo.0)
        .env_remove("REVIEW_DESK_DB")
        .output()
        .unwrap();
    #[cfg(windows)]
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!("{command} submit --title 'First connected review'"),
        ])
        .current_dir(&repo.0)
        .env_remove("REVIEW_DESK_DB")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reviews = review_desk::store::Store::open(&db)
        .unwrap()
        .list(true)
        .unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].title, "First connected review");
}

#[test]
fn mcp_preview_is_exact_repeatable_and_removes_only_review_desk_entry() {
    let repo = Repository::new();
    let config = repo.0.join(".mcp.json");
    fs::write(
        &config,
        r#"{"mcpServers":{"other":{"command":"other"}},"name":"keep"}
"#,
    )
    .unwrap();
    let command = env!("CARGO_BIN_EXE_review-desk");
    let plan = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(
        plan.steps
            .iter()
            .any(|step| step.path.ends_with(".mcp.json")),
        "paths: {:?}",
        plan.steps.iter().map(|step| &step.path).collect::<Vec<_>>()
    );
    assert!(fs::read_to_string(&config).unwrap().contains("\"other\""));
    init::apply(&plan).unwrap();
    let installed = fs::read_to_string(&config).unwrap();
    assert!(installed.contains("\"review-desk\""));
    assert!(installed.contains("\"other\""));
    let again = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(
        again.steps.iter().all(|step| step.after.is_none()),
        "steps: {:?}",
        again.steps
    );
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    init::apply(&remove).unwrap();
    let removed = fs::read_to_string(&config).unwrap();
    assert!(!removed.contains("\"review-desk\""));
    assert!(removed.contains("\"other\""));
    assert!(removed.contains("\"name\""));
}

#[test]
fn mcp_setup_does_not_overwrite_or_remove_a_foreign_review_desk_entry() {
    let repo = Repository::new();
    let config = repo.0.join(".mcp.json");
    fs::write(
        &config,
        r#"{"mcpServers":{"review-desk":{"command":"user-owned","args":[]}}}
"#,
    )
    .unwrap();
    let command = env!("CARGO_BIN_EXE_review-desk");
    let install = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        false,
    );
    assert!(install.is_err());
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        true,
    );
    assert!(remove.is_err());
    assert!(fs::read_to_string(config).unwrap().contains("user-owned"));
}

#[test]
fn claude_permissions_are_opt_in_and_bad_settings_prevent_all_writes() {
    let repo = Repository::new();
    let settings = repo.0.join("settings");
    fs::create_dir(&settings).unwrap();
    fs::write(settings.join("settings.json"), "invalid json").unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--allow-claude"])
            .current_dir(&repo.0)
            .env("CLAUDE_CONFIG_DIR", &settings)
            .output()
            .unwrap()
    };
    assert!(!run().status.success());
    assert!(!repo.0.join("AGENTS.md").exists());
    fs::write(
        settings.join("settings.json"),
        "{\"theme\":\"dark\",\"permissions\":{\"deny\":[\"Bash(rm:*)\"]}}\n",
    )
    .unwrap();
    assert!(run().status.success());
    assert!(run().status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(settings.join("settings.json")).unwrap()).unwrap();
    assert_eq!(value["theme"], "dark");
    assert_eq!(value["permissions"]["deny"][0], "Bash(rm:*)");
    assert_eq!(value["permissions"]["allow"].as_array().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn internal_instruction_symlink_and_file_permissions_are_preserved() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let repo = Repository::new();
    repo.write("AGENTS.md", "Keep this.\n");
    fs::set_permissions(repo.0.join("AGENTS.md"), fs::Permissions::from_mode(0o600)).unwrap();
    symlink("AGENTS.md", repo.0.join("CLAUDE.md")).unwrap();
    init::apply(&init::preview(&repo.0, Agent::Both, "review-desk", false).unwrap()).unwrap();
    assert!(repo.0.join("CLAUDE.md").is_symlink());
    assert_eq!(
        fs::metadata(repo.0.join("AGENTS.md"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}
