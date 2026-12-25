mod common;
use common::Repository;
use review_desk::init::{self, Action, Agent};
use std::{fs, process::Command};

#[test]
fn cli_preview_writes_nothing_and_apply_is_repeatable() {
    let repo = Repository::new();
    repo.write("AGENTS.md", "# My rules\nKeep this.\n");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--agent", "both", "--json"])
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

#[cfg(unix)]
#[test]
fn mcp_json_symlink_escape_is_rejected_and_outside_file_is_untouched() {
    use std::os::unix::fs::symlink;
    let repo = Repository::new();
    let outside = Repository::new_named("outside");
    let victim = outside.0.join("victim.json");
    let original = "{\"sentinel\":\"do-not-touch\"}\n";
    fs::write(&victim, original).unwrap();
    let link = repo.0.join(".mcp.json");
    symlink(&victim, &link).unwrap();

    let command = env!("CARGO_BIN_EXE_review-desk");
    let install_err = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap_err();
    assert!(
        install_err
            .to_string()
            .contains("links outside this project"),
        "unexpected error: {install_err}"
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), original);

    let remove_err = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap_err();
    assert!(
        remove_err
            .to_string()
            .contains("links outside this project"),
        "unexpected error: {remove_err}"
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), original);

    // Also verify apply() refuses if .mcp.json is swapped to an outside symlink after preview.
    fs::remove_file(&link).unwrap();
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
    symlink(&victim, &link).unwrap();
    let apply_err = init::apply(&plan).unwrap_err();
    assert!(
        apply_err.to_string().contains("links outside this project"),
        "unexpected error: {apply_err}"
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), original);

    // Dangling symlink pointing outside the repository must also be rejected without creating target.
    fs::remove_file(&link).unwrap();
    let missing_outside = outside.0.join("should-not-be-created.json");
    symlink(&missing_outside, &link).unwrap();
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Claude,
            command,
            false,
            false,
            None,
            true,
            false,
        )
        .is_err()
    );
    assert!(!missing_outside.exists());
}

#[test]
fn remove_mcp_deletes_empty_mcp_json_preserves_siblings_and_leaves_instructions_untouched() {
    let repo = Repository::new();
    let codex_home = Repository::new_named("codex-home");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(args)
            .current_dir(&repo.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap()
    };

    // Set up --agent both --mcp first (CLAUDE.md imports @AGENTS.md).
    let install = run(&["init", "--agent", "both", "--mcp", "--json"]);
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    let claude_before = fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap();
    let agents_before = fs::read_to_string(repo.0.join("AGENTS.md")).unwrap();
    assert_eq!(claude_before, "@AGENTS.md\n");
    assert!(repo.0.join(".mcp.json").exists());

    // Preview --agent claude --remove-mcp: must only plan deleting .mcp.json.
    let preview = run(&[
        "init",
        "--agent",
        "claude",
        "--remove-mcp",
        "--preview",
        "--json",
    ]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let plan: init::Setup = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan.steps.len(), 1, "steps: {:?}", plan.steps);
    assert!(plan.steps[0].path.ends_with(".mcp.json"));
    assert_eq!(plan.steps[0].action, Action::Removed);
    assert_eq!(plan.steps[0].action.label(), "removed");
    assert!(plan.steps[0].before.is_some());
    assert!(plan.steps[0].after.is_none());
    assert!(repo.0.join(".mcp.json").exists());

    // Stale preview protection must refuse deleting .mcp.json if it changed since preview.
    let saved_mcp = fs::read_to_string(repo.0.join(".mcp.json")).unwrap();
    fs::write(repo.0.join(".mcp.json"), format!("{saved_mcp}\n")).unwrap();
    assert!(
        init::apply(&plan)
            .unwrap_err()
            .to_string()
            .contains("changed since the preview")
    );
    assert!(repo.0.join(".mcp.json").exists());
    fs::write(repo.0.join(".mcp.json"), &saved_mcp).unwrap();

    // Apply --agent claude --remove-mcp: deletes .mcp.json and leaves CLAUDE.md/AGENTS.md untouched.
    let applied = run(&["init", "--agent", "claude", "--remove-mcp", "--json"]);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let applied_plan: init::Setup = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(applied_plan.steps.len(), 1);
    assert_eq!(applied_plan.steps[0].action, Action::Removed);
    assert!(!repo.0.join(".mcp.json").exists());
    assert_eq!(
        fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap(),
        claude_before
    );
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        agents_before
    );

    // Repeating --remove-mcp is Unchanged and creates no file.
    let repeat = run(&["init", "--agent", "claude", "--remove-mcp", "--json"]);
    assert!(repeat.status.success());
    let repeat_plan: init::Setup = serde_json::from_slice(&repeat.stdout).unwrap();
    assert_eq!(repeat_plan.steps.len(), 1);
    assert_eq!(repeat_plan.steps[0].action, Action::Unchanged);
    assert!(!repo.0.join(".mcp.json").exists());

    // When a sibling MCP server exists, --remove-mcp updates .mcp.json and preserves siblings.
    fs::write(
        repo.0.join(".mcp.json"),
        "{\"mcpServers\":{\"sibling\":{\"command\":\"sibling-mcp\",\"args\":[]}}}\n",
    )
    .unwrap();
    assert!(
        run(&["init", "--agent", "claude", "--mcp"])
            .status
            .success()
    );
    let updated_remove = run(&["init", "--agent", "claude", "--remove-mcp", "--json"]);
    assert!(
        updated_remove.status.success(),
        "{}",
        String::from_utf8_lossy(&updated_remove.stderr)
    );
    let updated_plan: init::Setup = serde_json::from_slice(&updated_remove.stdout).unwrap();
    assert_eq!(updated_plan.steps.len(), 1);
    assert_eq!(updated_plan.steps[0].action, Action::Updated);
    let remaining = fs::read_to_string(repo.0.join(".mcp.json")).unwrap();
    assert!(!remaining.contains("\"review-desk\""));
    assert!(remaining.contains("\"sibling\""));
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        agents_before
    );
}

#[test]
fn claude_mcp_updates_existing_review_desk_entry_when_cli_path_or_db_changes() {
    let repo = Repository::new();
    let initial = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        "review-desk",
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    init::apply(&initial).unwrap();

    // Update to a bundled executable path + explicit database.
    let bundled = env!("CARGO_BIN_EXE_review-desk");
    let db = repo.0.join(".git/custom.db");
    let update = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        bundled,
        false,
        false,
        Some(db.to_str().unwrap()),
        true,
        false,
    )
    .unwrap();
    let mcp_step = update
        .steps
        .iter()
        .find(|step| step.path.ends_with(".mcp.json"))
        .unwrap();
    assert_eq!(mcp_step.action, Action::Updated);
    init::apply(&update).unwrap();

    let updated: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(updated["mcpServers"]["review-desk"]["command"], bundled);
    let args = updated["mcpServers"]["review-desk"]["args"]
        .as_array()
        .unwrap();
    assert!(args.iter().any(|arg| arg == "--db"));
    assert!(args.iter().any(|arg| arg == db.to_str().unwrap()));

    // Removing via default CLI command still recognizes and removes the Review Desk entry.
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Claude,
        "review-desk",
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    assert_eq!(remove.steps.len(), 1);
    assert_eq!(remove.steps[0].action, Action::Removed);
    init::apply(&remove).unwrap();
    assert!(!repo.0.join(".mcp.json").exists());

    // Entries with unexpected extra keys (e.g. custom env) are not overwritten.
    fs::write(
        repo.0.join(".mcp.json"),
        serde_json::json!({
            "mcpServers": {
                "review-desk": {
                    "command": "review-desk",
                    "args": ["mcp", "--repo-root", repo.0.to_str().unwrap()],
                    "env": { "CUSTOM": "1" }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Claude,
            bundled,
            false,
            false,
            None,
            true,
            false,
        )
        .is_err()
    );
}

#[test]
fn codex_mcp_repeat_is_unchanged_without_blank_line_growth() {
    let repo = Repository::new();
    let codex_home = Repository::new_named("codex-home");
    let config = codex_home.0.join("config.toml");
    fs::write(&config, "model = \"o3\"\n").unwrap();

    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--agent", "codex", "--mcp", "--json"])
            .current_dir(&repo.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<init::Setup>(&output.stdout).unwrap()
    };

    let first_plan = run();
    let first_step = first_plan
        .steps
        .iter()
        .find(|step| step.path.ends_with("config.toml"))
        .unwrap();
    assert_eq!(first_step.action, Action::Updated);
    let after_first = fs::read_to_string(&config).unwrap();

    for _ in 0..3 {
        let repeat_plan = run();
        assert!(
            repeat_plan
                .steps
                .iter()
                .all(|step| step.action == Action::Unchanged && step.after.is_none()),
            "expected all steps unchanged, got: {:?}",
            repeat_plan.steps
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), after_first);
    }
}

#[test]
fn codex_mcp_preserves_multiple_repos_and_removes_one_at_a_time() {
    let repo_a = Repository::new_named("repo-a");
    let repo_b = Repository::new_named("repo-b");
    let codex_home = Repository::new_named("codex-home");
    let config = codex_home.0.join("config.toml");
    fs::write(&config, "model = \"o3\"\n").unwrap();

    let run = |repo: &Repository, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(args)
            .current_dir(&repo.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<init::Setup>(&output.stdout).unwrap()
    };

    let plan_a = run(&repo_a, &["init", "--agent", "codex", "--mcp", "--json"]);
    let root_a = plan_a.repo_root.clone();
    let plan_b = run(&repo_b, &["init", "--agent", "codex", "--mcp", "--json"]);
    let root_b = plan_b.repo_root.clone();

    let both_text = fs::read_to_string(&config).unwrap();
    assert!(both_text.contains("model = \"o3\""));
    assert!(
        both_text.contains(&root_a),
        "missing repo A in:\n{both_text}"
    );
    assert!(
        both_text.contains(&root_b),
        "missing repo B in:\n{both_text}"
    );

    // Repeating install on repo A is unchanged and keeps repo B.
    let repeat_a = run(&repo_a, &["init", "--agent", "codex", "--mcp", "--json"]);
    let repeat_step = repeat_a
        .steps
        .iter()
        .find(|step| step.path.ends_with("config.toml"))
        .unwrap();
    assert_eq!(repeat_step.action, Action::Unchanged);
    assert_eq!(fs::read_to_string(&config).unwrap(), both_text);

    // Removing repo A keeps repo B intact and leaves repo A's AGENTS.md untouched.
    let agents_a_before = fs::read_to_string(repo_a.0.join("AGENTS.md")).unwrap();
    let remove_a = run(
        &repo_a,
        &["init", "--agent", "codex", "--remove-mcp", "--json"],
    );
    assert_eq!(remove_a.steps.len(), 1);
    assert_eq!(remove_a.steps[0].action, Action::Updated);
    assert_eq!(
        fs::read_to_string(repo_a.0.join("AGENTS.md")).unwrap(),
        agents_a_before
    );
    let only_b = fs::read_to_string(&config).unwrap();
    assert!(!only_b.contains(&root_a), "repo A still in:\n{only_b}");
    assert!(only_b.contains(&root_b), "repo B missing from:\n{only_b}");

    // Removing repo B removes the entire managed block cleanly.
    let remove_b = run(
        &repo_b,
        &["init", "--agent", "codex", "--remove-mcp", "--json"],
    );
    assert_eq!(remove_b.steps.len(), 1);
    assert_eq!(remove_b.steps[0].action, Action::Updated);
    assert_eq!(fs::read_to_string(&config).unwrap(), "model = \"o3\"\n");

    // Repeating remove on repo B is a no-op.
    let repeat_remove_b = run(
        &repo_b,
        &["init", "--agent", "codex", "--remove-mcp", "--json"],
    );
    assert_eq!(repeat_remove_b.steps.len(), 1);
    assert_eq!(repeat_remove_b.steps[0].action, Action::Unchanged);
}

#[test]
fn codex_mcp_rejects_preexisting_manual_review_desk_table() {
    for manual in [
        "[mcp_servers.review-desk]\ncommand = \"custom\"\nargs = [\"serve\"]\n",
        "[mcp_servers.\"review-desk\"]\ncommand = \"custom\"\nargs = [\"serve\"]\n",
    ] {
        let repo = Repository::new();
        let codex_home = Repository::new_named("codex-home");
        let config = codex_home.0.join("config.toml");
        fs::write(&config, manual).unwrap();

        let install = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--agent", "codex", "--mcp"])
            .current_dir(&repo.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap();
        assert!(
            !install.status.success(),
            "expected manual table to be rejected for:\n{manual}"
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), manual);

        let remove = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--agent", "codex", "--remove-mcp"])
            .current_dir(&repo.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap();
        assert!(!remove.status.success());
        assert_eq!(fs::read_to_string(&config).unwrap(), manual);
    }
}

#[test]
fn codex_mcp_non_ascii_repo_path_writes_valid_toml_without_rust_escapes() {
    let repo = Repository::new_named("café-日本語");
    let repo_b = Repository::new_named("über-repo");
    let codex_home = Repository::new_named("codex-home");
    let config = codex_home.0.join("config.toml");

    let run = |target: &Repository| {
        let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["init", "--agent", "codex", "--mcp", "--json"])
            .current_dir(&target.0)
            .env("CODEX_HOME", &codex_home.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<init::Setup>(&output.stdout).unwrap()
    };

    let first = run(&repo);
    let content = fs::read_to_string(&config).unwrap();
    assert!(
        !content.contains("\\u{"),
        "TOML must not contain Rust debug escapes:\n{content}"
    );
    assert!(content.contains(&first.repo_root), "content:\n{content}");
    assert!(content.contains("café-日本語"), "content:\n{content}");

    // Repeat is idempotent.
    let again = run(&repo);
    assert!(
        again
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        again.steps
    );

    // Adding a second non-ASCII repo preserves both cleanly.
    let second = run(&repo_b);
    let both = fs::read_to_string(&config).unwrap();
    assert!(!both.contains("\\u{"), "content:\n{both}");
    assert!(both.contains(&first.repo_root), "content:\n{both}");
    assert!(both.contains(&second.repo_root), "content:\n{both}");
}

#[cfg(unix)]
#[test]
fn codex_config_rejects_broken_symlink_and_non_regular_file() {
    use std::os::unix::fs::symlink;
    let repo = Repository::new();

    // Broken symlink at $CODEX_HOME/config.toml
    let codex_home_broken = Repository::new_named("codex-broken");
    symlink(
        "/definitely/missing/codex-config.toml",
        codex_home_broken.0.join("config.toml"),
    )
    .unwrap();
    let broken = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["init", "--agent", "codex", "--mcp"])
        .current_dir(&repo.0)
        .env("CODEX_HOME", &codex_home_broken.0)
        .output()
        .unwrap();
    assert!(!broken.status.success());

    // Directory instead of regular file at $CODEX_HOME/config.toml
    let codex_home_dir = Repository::new_named("codex-dir");
    fs::create_dir(codex_home_dir.0.join("config.toml")).unwrap();
    let dir_out = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["init", "--agent", "codex", "--mcp"])
        .current_dir(&repo.0)
        .env("CODEX_HOME", &codex_home_dir.0)
        .output()
        .unwrap();
    assert!(!dir_out.status.success());

    // HOME fallback works when CODEX_HOME is unset.
    let fake_home = Repository::new_named("fake-home");
    let fallback = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["init", "--agent", "codex", "--mcp"])
        .current_dir(&repo.0)
        .env_remove("CODEX_HOME")
        .env("HOME", &fake_home.0)
        .output()
        .unwrap();
    assert!(
        fallback.status.success(),
        "{}",
        String::from_utf8_lossy(&fallback.stderr)
    );
    assert!(fake_home.0.join(".codex/config.toml").is_file());
}

fn isolated_cli(repo: &Repository, home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(args)
        .current_dir(&repo.0)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("OPENCODE_CONFIG_DIR")
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap()
}

#[test]
fn auto_detection_defaults_to_portable_agents_and_claude_when_no_markers_exist() {
    let repo = Repository::new();
    let empty_home = Repository::new_named("empty-home");

    // Default init omits --agent (uses auto); --preview writes nothing and prints fallback notice.
    let preview_text = isolated_cli(&repo, &empty_home.0, &["init", "--preview"]);
    assert!(
        preview_text.status.success(),
        "{}",
        String::from_utf8_lossy(&preview_text.stderr)
    );
    let stdout = String::from_utf8_lossy(&preview_text.stdout);
    assert!(
        stdout.contains("detected: none (defaulting to portable AGENTS.md + CLAUDE.md)"),
        "stdout:\n{stdout}"
    );
    assert!(!repo.0.join("AGENTS.md").exists());
    assert!(!repo.0.join("CLAUDE.md").exists());
    assert!(!repo.0.join(".cursor").exists());
    assert!(!repo.0.join("GEMINI.md").exists());

    // Applying default init creates AGENTS.md + CLAUDE.md (@AGENTS.md) and is idempotent.
    let applied = isolated_cli(&repo, &empty_home.0, &["init", "--json"]);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let plan: init::Setup = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(plan.agent, Agent::Auto);
    assert!(plan.detected_agents.is_empty());
    assert!(
        fs::read_to_string(repo.0.join("AGENTS.md"))
            .unwrap()
            .contains("review-desk submit")
    );
    assert_eq!(
        fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );

    let repeat = isolated_cli(&repo, &empty_home.0, &["init", "--json"]);
    assert!(repeat.status.success());
    let repeat_plan: init::Setup = serde_json::from_slice(&repeat.stdout).unwrap();
    assert_eq!(
        repeat_plan.detected_agents,
        vec![Agent::Claude, Agent::Codex]
    );
    assert!(
        repeat_plan
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        repeat_plan.steps
    );
}

#[test]
fn auto_detection_selects_detected_repo_and_home_agents() {
    let repo = Repository::new();
    let home = Repository::new_named("detected-home");
    fs::create_dir(repo.0.join(".cursor")).unwrap();
    fs::create_dir(home.0.join(".gemini")).unwrap();

    // Text preview clearly prints detected agents and writes nothing.
    let preview = isolated_cli(&repo, &home.0, &["init", "--preview"]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let stdout = String::from_utf8_lossy(&preview.stdout);
    assert!(
        stdout.contains("detected: cursor, gemini"),
        "stdout:\n{stdout}"
    );
    assert!(!repo.0.join(".cursor/rules/review-desk.mdc").exists());
    assert!(!repo.0.join("GEMINI.md").exists());

    // Apply default init with --mcp: only Cursor and Gemini are configured.
    let applied = isolated_cli(&repo, &home.0, &["init", "--mcp", "--json"]);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let plan: init::Setup = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(plan.agent, Agent::Auto);
    assert_eq!(plan.detected_agents, vec![Agent::Cursor, Agent::Gemini]);
    assert!(repo.0.join(".cursor/rules/review-desk.mdc").is_file());
    assert!(repo.0.join(".cursor/mcp.json").is_file());
    assert!(repo.0.join("GEMINI.md").is_file());
    assert!(repo.0.join(".gemini/settings.json").is_file());
    assert!(!repo.0.join("CLAUDE.md").exists());
    assert!(!repo.0.join("AGENTS.md").exists());
    assert!(!repo.0.join(".mcp.json").exists());
    assert!(!repo.0.join("opencode.json").exists());
    assert!(!home.0.join(".codex/config.toml").exists());

    // --remove-mcp with auto removes Cursor and Gemini MCP files cleanly.
    let removed = isolated_cli(&repo, &home.0, &["init", "--remove-mcp", "--json"]);
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(!repo.0.join(".cursor/mcp.json").exists());
    assert!(!repo.0.join(".gemini/settings.json").exists());
    assert!(repo.0.join(".cursor/rules/review-desk.mdc").is_file());
    assert!(repo.0.join("GEMINI.md").is_file());

    // Home marker detection for OpenCode via ~/.config/opencode.
    let opencode_repo = Repository::new_named("opencode-auto");
    let opencode_home = Repository::new_named("opencode-home");
    fs::create_dir_all(opencode_home.0.join(".config/opencode")).unwrap();
    let opencode_out = isolated_cli(
        &opencode_repo,
        &opencode_home.0,
        &["init", "--mcp", "--json"],
    );
    assert!(
        opencode_out.status.success(),
        "{}",
        String::from_utf8_lossy(&opencode_out.stderr)
    );
    let opencode_plan: init::Setup = serde_json::from_slice(&opencode_out.stdout).unwrap();
    assert_eq!(opencode_plan.detected_agents, vec![Agent::Opencode]);
    assert!(opencode_repo.0.join("AGENTS.md").is_file());
    assert!(opencode_repo.0.join("opencode.json").is_file());
    assert!(!opencode_repo.0.join("CLAUDE.md").exists());
}

#[test]
fn cursor_setup_rules_mcp_idempotency_foreign_preservation_and_removal() {
    let repo = Repository::new();
    let command = env!("CARGO_BIN_EXE_review-desk");

    // Preview writes nothing (does not even create .cursor directory).
    let preview = init::preview_with_mcp(
        &repo.0,
        Agent::Cursor,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(!repo.0.join(".cursor").exists());
    assert_eq!(preview.steps.len(), 2);

    // Pre-populate .cursor/mcp.json with a sibling server and foreign top-level key.
    fs::create_dir_all(repo.0.join(".cursor")).unwrap();
    fs::write(
        repo.0.join(".cursor/mcp.json"),
        "{\"mcpServers\":{\"other\":{\"command\":\"other-mcp\",\"args\":[]}},\"custom\":true}\n",
    )
    .unwrap();

    let plan = init::preview_with_mcp(
        &repo.0,
        Agent::Cursor,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    init::apply(&plan).unwrap();

    let rule = fs::read_to_string(repo.0.join(".cursor/rules/review-desk.mdc")).unwrap();
    assert!(rule.starts_with("---\n"));
    assert!(rule.contains("alwaysApply: true"));
    assert!(rule.contains("submit --title"));
    assert!(!repo.0.join("AGENTS.md").exists());
    assert!(!repo.0.join("CLAUDE.md").exists());

    let mcp_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join(".cursor/mcp.json")).unwrap())
            .unwrap();
    assert_eq!(mcp_json["custom"], true);
    assert_eq!(mcp_json["mcpServers"]["other"]["command"], "other-mcp");
    assert_eq!(mcp_json["mcpServers"]["review-desk"]["command"], command);

    // Repeating is strictly idempotent.
    let again = init::preview_with_mcp(
        &repo.0,
        Agent::Cursor,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(
        again
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        again.steps
    );

    // User notes added outside markers in review-desk.mdc are preserved on update.
    let with_note = format!("{rule}\nTeam note: keep this line.\n");
    fs::write(repo.0.join(".cursor/rules/review-desk.mdc"), &with_note).unwrap();
    let updated = init::preview_with_mcp(
        &repo.0,
        Agent::Cursor,
        "review-desk",
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    init::apply(&updated).unwrap();
    let rule_after = fs::read_to_string(repo.0.join(".cursor/rules/review-desk.mdc")).unwrap();
    assert!(rule_after.contains("Team note: keep this line."));
    assert!(rule_after.contains("review-desk submit"));

    // --remove-mcp removes only review-desk, keeps foreign keys, and leaves rule untouched.
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Cursor,
        "review-desk",
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    assert_eq!(remove.steps.len(), 1);
    assert_eq!(remove.steps[0].action, Action::Updated);
    init::apply(&remove).unwrap();
    let remaining: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join(".cursor/mcp.json")).unwrap())
            .unwrap();
    assert!(remaining["mcpServers"].get("review-desk").is_none());
    assert_eq!(remaining["mcpServers"]["other"]["command"], "other-mcp");
    assert_eq!(remaining["custom"], true);
    assert_eq!(
        fs::read_to_string(repo.0.join(".cursor/rules/review-desk.mdc")).unwrap(),
        rule_after
    );

    // Foreign review-desk entry in .cursor/mcp.json fails closed on both install and remove.
    fs::write(
        repo.0.join(".cursor/mcp.json"),
        "{\"mcpServers\":{\"review-desk\":{\"command\":\"user-owned\",\"args\":[]}}}\n",
    )
    .unwrap();
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Cursor,
            "review-desk",
            false,
            false,
            None,
            true,
            false,
        )
        .is_err()
    );
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Cursor,
            "review-desk",
            false,
            false,
            None,
            true,
            true,
        )
        .is_err()
    );
    assert!(
        fs::read_to_string(repo.0.join(".cursor/mcp.json"))
            .unwrap()
            .contains("user-owned")
    );
}

#[test]
fn opencode_setup_instructions_mcp_idempotency_foreign_preservation_and_removal() {
    let repo = Repository::new();
    let command = env!("CARGO_BIN_EXE_review-desk");
    repo.write(
        "opencode.json",
        "{\"$schema\":\"https://opencode.ai/config.json\",\"model\":\"anthropic/claude-sonnet-4-5\",\"mcp\":{\"other\":{\"type\":\"remote\",\"url\":\"https://example.com\"}}}\n",
    );

    // Preview writes nothing.
    let preview = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(!repo.0.join("AGENTS.md").exists());
    assert!(
        !fs::read_to_string(repo.0.join("opencode.json"))
            .unwrap()
            .contains("review-desk")
    );

    init::apply(&preview).unwrap();
    assert!(
        fs::read_to_string(repo.0.join("AGENTS.md"))
            .unwrap()
            .contains("submit --title")
    );
    let installed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join("opencode.json")).unwrap()).unwrap();
    assert_eq!(installed["$schema"], "https://opencode.ai/config.json");
    assert_eq!(installed["model"], "anthropic/claude-sonnet-4-5");
    assert_eq!(installed["mcp"]["other"]["url"], "https://example.com");
    assert_eq!(installed["mcp"]["review-desk"]["type"], "local");
    let cmd = installed["mcp"]["review-desk"]["command"]
        .as_array()
        .unwrap();
    assert_eq!(cmd[0], command);
    assert_eq!(cmd[1], "mcp");
    assert_eq!(cmd[2], "--repo-root");

    // Repeating is strictly idempotent.
    let again = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(
        again
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        again.steps
    );

    // --remove-mcp removes only review-desk and preserves all foreign keys.
    let agents_before = fs::read_to_string(repo.0.join("AGENTS.md")).unwrap();
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    assert_eq!(remove.steps.len(), 1);
    assert_eq!(remove.steps[0].action, Action::Updated);
    init::apply(&remove).unwrap();
    let after_remove: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join("opencode.json")).unwrap()).unwrap();
    assert!(after_remove["mcp"].get("review-desk").is_none());
    assert_eq!(after_remove["mcp"]["other"]["url"], "https://example.com");
    assert_eq!(after_remove["model"], "anthropic/claude-sonnet-4-5");
    assert_eq!(
        fs::read_to_string(repo.0.join("AGENTS.md")).unwrap(),
        agents_before
    );

    // When opencode.json contains only Review Desk's entry, --remove-mcp removes the file.
    fs::remove_file(repo.0.join("opencode.json")).unwrap();
    let fresh = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    init::apply(&fresh).unwrap();
    assert!(repo.0.join("opencode.json").is_file());
    let remove_empty = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    assert_eq!(remove_empty.steps[0].action, Action::Removed);
    init::apply(&remove_empty).unwrap();
    assert!(!repo.0.join("opencode.json").exists());

    // Existing mcp.servers layout is also supported cleanly.
    repo.write(
        "opencode.json",
        "{\"mcp\":{\"servers\":{\"other\":{\"type\":\"local\",\"command\":[\"other\"]}}}}\n",
    );
    let nested = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    init::apply(&nested).unwrap();
    let nested_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join("opencode.json")).unwrap()).unwrap();
    assert_eq!(nested_val["mcp"]["servers"]["review-desk"]["type"], "local");
    assert_eq!(nested_val["mcp"]["servers"]["other"]["command"][0], "other");
    let nested_rm = init::preview_with_mcp(
        &repo.0,
        Agent::Opencode,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    init::apply(&nested_rm).unwrap();
    let nested_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join("opencode.json")).unwrap()).unwrap();
    assert!(nested_after["mcp"]["servers"].get("review-desk").is_none());
    assert_eq!(
        nested_after["mcp"]["servers"]["other"]["command"][0],
        "other"
    );

    // Foreign review-desk entry in opencode.json fails closed.
    repo.write(
        "opencode.json",
        "{\"mcp\":{\"review-desk\":{\"type\":\"local\",\"command\":[\"custom-tool\"]}}}\n",
    );
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Opencode,
            command,
            false,
            false,
            None,
            true,
            false,
        )
        .is_err()
    );
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Opencode,
            command,
            false,
            false,
            None,
            true,
            true,
        )
        .is_err()
    );
    assert!(
        fs::read_to_string(repo.0.join("opencode.json"))
            .unwrap()
            .contains("custom-tool")
    );
}

#[test]
fn gemini_setup_instructions_mcp_idempotency_foreign_preservation_and_removal() {
    let repo = Repository::new();
    let command = env!("CARGO_BIN_EXE_review-desk");
    repo.write("GEMINI.md", "# Project Gemini rules\nKeep this.\n");
    fs::create_dir_all(repo.0.join(".gemini")).unwrap();
    fs::write(
        repo.0.join(".gemini/settings.json"),
        "{\"theme\":\"GitHub\",\"mcpServers\":{\"other\":{\"command\":\"other-gemini\",\"args\":[]}}}\n",
    )
    .unwrap();

    // Preview writes nothing.
    let preview = init::preview_with_mcp(
        &repo.0,
        Agent::Gemini,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(repo.0.join("GEMINI.md")).unwrap(),
        "# Project Gemini rules\nKeep this.\n"
    );
    assert!(
        !fs::read_to_string(repo.0.join(".gemini/settings.json"))
            .unwrap()
            .contains("review-desk")
    );

    init::apply(&preview).unwrap();
    let gemini_md = fs::read_to_string(repo.0.join("GEMINI.md")).unwrap();
    assert!(gemini_md.starts_with("# Project Gemini rules\nKeep this.\n"));
    assert!(gemini_md.contains("submit --title"));
    assert!(!repo.0.join("AGENTS.md").exists());
    assert!(!repo.0.join("CLAUDE.md").exists());

    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join(".gemini/settings.json")).unwrap())
            .unwrap();
    assert_eq!(settings["theme"], "GitHub");
    assert_eq!(settings["mcpServers"]["other"]["command"], "other-gemini");
    assert_eq!(settings["mcpServers"]["review-desk"]["command"], command);

    // Repeating is strictly idempotent.
    let again = init::preview_with_mcp(
        &repo.0,
        Agent::Gemini,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    assert!(
        again
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        again.steps
    );

    // --remove-mcp removes only review-desk and preserves foreign settings and GEMINI.md.
    let remove = init::preview_with_mcp(
        &repo.0,
        Agent::Gemini,
        command,
        false,
        false,
        None,
        true,
        true,
    )
    .unwrap();
    assert_eq!(remove.steps.len(), 1);
    assert_eq!(remove.steps[0].action, Action::Updated);
    init::apply(&remove).unwrap();
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.0.join(".gemini/settings.json")).unwrap())
            .unwrap();
    assert_eq!(after["theme"], "GitHub");
    assert_eq!(after["mcpServers"]["other"]["command"], "other-gemini");
    assert!(after["mcpServers"].get("review-desk").is_none());
    assert_eq!(
        fs::read_to_string(repo.0.join("GEMINI.md")).unwrap(),
        gemini_md
    );

    // Foreign review-desk entry in .gemini/settings.json fails closed.
    fs::write(
        repo.0.join(".gemini/settings.json"),
        "{\"mcpServers\":{\"review-desk\":{\"command\":\"foreign-gemini\",\"args\":[]}}}\n",
    )
    .unwrap();
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Gemini,
            command,
            false,
            false,
            None,
            true,
            false,
        )
        .is_err()
    );
    assert!(
        init::preview_with_mcp(
            &repo.0,
            Agent::Gemini,
            command,
            false,
            false,
            None,
            true,
            true,
        )
        .is_err()
    );
}

#[test]
fn all_agents_setup_configures_and_removes_mcp_cleanly_and_preserves_legacy_json() {
    let repo = Repository::new();
    let home = Repository::new_named("all-home");

    // Verify legacy JSON without detected_agents field deserializes cleanly, and non-auto
    // serialization omits detected_agents for backwards compatibility.
    let legacy_both = init::preview(&repo.0, Agent::Both, "review-desk", false).unwrap();
    let legacy_json = serde_json::to_value(&legacy_both).unwrap();
    assert!(
        legacy_json.get("detected_agents").is_none(),
        "non-auto Setup should omit detected_agents: {legacy_json}"
    );
    let roundtrip: init::Setup = serde_json::from_value(legacy_json).unwrap();
    assert_eq!(roundtrip, legacy_both);

    // Claude-only flags are rejected for non-Claude explicit agents.
    for agent in [Agent::Codex, Agent::Cursor, Agent::Opencode, Agent::Gemini] {
        assert!(init::preview(&repo.0, agent, "review-desk", true).is_err());
        assert!(
            init::preview_with_hooks(&repo.0, agent, "review-desk", false, true, None).is_err()
        );
    }

    // --agent all --mcp configures every supported agent cleanly.
    let install = isolated_cli(
        &repo,
        &home.0,
        &["init", "--agent", "all", "--mcp", "--json"],
    );
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    assert!(repo.0.join("AGENTS.md").is_file());
    assert_eq!(
        fs::read_to_string(repo.0.join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
    assert!(repo.0.join(".cursor/rules/review-desk.mdc").is_file());
    assert!(repo.0.join("GEMINI.md").is_file());
    assert!(repo.0.join(".mcp.json").is_file());
    assert!(home.0.join(".codex/config.toml").is_file());
    assert!(repo.0.join(".cursor/mcp.json").is_file());
    assert!(repo.0.join("opencode.json").is_file());
    assert!(repo.0.join(".gemini/settings.json").is_file());

    // Repeat is strictly idempotent.
    let repeat = isolated_cli(
        &repo,
        &home.0,
        &["init", "--agent", "all", "--mcp", "--json"],
    );
    assert!(repeat.status.success());
    let repeat_plan: init::Setup = serde_json::from_slice(&repeat.stdout).unwrap();
    assert!(
        repeat_plan
            .steps
            .iter()
            .all(|step| step.action == Action::Unchanged && step.after.is_none()),
        "steps: {:?}",
        repeat_plan.steps
    );

    // --agent all --remove-mcp removes every managed MCP config while preserving instruction files.
    let remove = isolated_cli(
        &repo,
        &home.0,
        &["init", "--agent", "all", "--remove-mcp", "--json"],
    );
    assert!(
        remove.status.success(),
        "{}",
        String::from_utf8_lossy(&remove.stderr)
    );
    assert!(!repo.0.join(".mcp.json").exists());
    assert!(!repo.0.join(".cursor/mcp.json").exists());
    assert!(!repo.0.join("opencode.json").exists());
    assert!(!repo.0.join(".gemini/settings.json").exists());
    assert!(
        !fs::read_to_string(home.0.join(".codex/config.toml"))
            .unwrap()
            .contains("review-desk")
    );
    assert!(repo.0.join("AGENTS.md").is_file());
    assert!(repo.0.join("CLAUDE.md").is_file());
    assert!(repo.0.join(".cursor/rules/review-desk.mdc").is_file());
    assert!(repo.0.join("GEMINI.md").is_file());
}

#[cfg(unix)]
#[test]
fn nested_agent_symlink_escapes_are_rejected_and_outside_files_stay_untouched() {
    use std::os::unix::fs::symlink;
    let command = env!("CARGO_BIN_EXE_review-desk");
    let outside = Repository::new_named("outside-escape");
    let victim_json = outside.0.join("victim.json");
    let victim_md = outside.0.join("victim.md");
    fs::write(&victim_json, "{\"sentinel\":\"untouched\"}\n").unwrap();
    fs::write(&victim_md, "# Untouched\n").unwrap();

    // 1. .cursor directory symlinked outside repo (blocks both rules and mcp.json).
    let repo_cursor_dir = Repository::new_named("cursor-dir-escape");
    symlink(&outside.0, repo_cursor_dir.0.join(".cursor")).unwrap();
    let err = init::preview_with_mcp(
        &repo_cursor_dir.0,
        Agent::Cursor,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("links outside this project"),
        "unexpected error: {err}"
    );
    assert!(!outside.0.join("rules").exists());
    assert!(!outside.0.join("mcp.json").exists());

    // 2. .cursor/rules symlinked outside repo.
    let repo_rules_dir = Repository::new_named("cursor-rules-escape");
    fs::create_dir(repo_rules_dir.0.join(".cursor")).unwrap();
    symlink(&outside.0, repo_rules_dir.0.join(".cursor/rules")).unwrap();
    let err = init::preview(&repo_rules_dir.0, Agent::Cursor, command, false).unwrap_err();
    assert!(
        err.to_string().contains("links outside this project"),
        "unexpected error: {err}"
    );
    assert!(!outside.0.join("review-desk.mdc").exists());

    // 3. .cursor/mcp.json swapped to outside symlink between preview and apply.
    let repo_cursor_swap = Repository::new_named("cursor-swap");
    let plan = init::preview_with_mcp(
        &repo_cursor_swap.0,
        Agent::Cursor,
        command,
        false,
        false,
        None,
        true,
        false,
    )
    .unwrap();
    fs::create_dir_all(repo_cursor_swap.0.join(".cursor")).unwrap();
    symlink(&victim_json, repo_cursor_swap.0.join(".cursor/mcp.json")).unwrap();
    let swap_err = init::apply(&plan).unwrap_err();
    assert!(
        swap_err.to_string().contains("links outside this project"),
        "unexpected error: {swap_err}"
    );
    assert_eq!(
        fs::read_to_string(&victim_json).unwrap(),
        "{\"sentinel\":\"untouched\"}\n"
    );

    // 4. opencode.json symlinked outside repo.
    let repo_opencode = Repository::new_named("opencode-escape");
    symlink(&victim_json, repo_opencode.0.join("opencode.json")).unwrap();
    assert!(
        init::preview_with_mcp(
            &repo_opencode.0,
            Agent::Opencode,
            command,
            false,
            false,
            None,
            true,
            false,
        )
        .unwrap_err()
        .to_string()
        .contains("links outside this project")
    );
    assert!(
        init::preview_with_mcp(
            &repo_opencode.0,
            Agent::Opencode,
            command,
            false,
            false,
            None,
            true,
            true,
        )
        .unwrap_err()
        .to_string()
        .contains("links outside this project")
    );
    assert_eq!(
        fs::read_to_string(&victim_json).unwrap(),
        "{\"sentinel\":\"untouched\"}\n"
    );

    // 5. .gemini directory and GEMINI.md symlinked outside repo.
    let repo_gemini_dir = Repository::new_named("gemini-dir-escape");
    symlink(&outside.0, repo_gemini_dir.0.join(".gemini")).unwrap();
    assert!(
        init::preview_with_mcp(
            &repo_gemini_dir.0,
            Agent::Gemini,
            command,
            false,
            false,
            None,
            true,
            false,
        )
        .unwrap_err()
        .to_string()
        .contains("links outside this project")
    );
    assert!(!outside.0.join("settings.json").exists());

    let repo_gemini_md = Repository::new_named("gemini-md-escape");
    symlink(&victim_md, repo_gemini_md.0.join("GEMINI.md")).unwrap();
    assert!(
        init::preview(&repo_gemini_md.0, Agent::Gemini, command, false)
            .unwrap_err()
            .to_string()
            .contains("links outside this project")
    );
    assert_eq!(fs::read_to_string(&victim_md).unwrap(), "# Untouched\n");
}
