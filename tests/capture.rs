mod common;

use common::{Repository, configure_unsafe_helpers, invoke_unsafe_helper};
use review_desk::{git, report};
use std::fs;
use std::process::Command;

#[test]
fn separates_staged_and_unstaged_edits_without_changing_git_state() {
    let repo = Repository::new();
    repo.write("message.txt", "original\n");
    repo.commit();
    repo.write("message.txt", "staged\n");
    repo.git(&["add", "message.txt"]);
    repo.write("message.txt", "working copy\n");
    repo.write("new file.txt", "new text\n");
    repo.write(".gitignore", "ignored.txt\n");
    repo.write("ignored.txt", "private ignored content\n");
    let status_before = repo.git(&["status", "--porcelain=v1", "-z"]).stdout;
    let index_before = fs::read(repo.0.join(".git/index")).unwrap();
    let review = git::capture(&repo.0).unwrap();
    let changed = review
        .files
        .iter()
        .find(|f| f.path == "message.txt")
        .unwrap();
    assert!(changed.staged && changed.unstaged);
    assert_eq!(changed.sections.len(), 2);
    assert!(changed.sections[0].text.contains("-original\n+staged"));
    assert!(changed.sections[1].text.contains("-staged\n+working copy"));
    assert!(
        review
            .files
            .iter()
            .any(|f| f.path == "new file.txt" && f.untracked)
    );
    assert!(!review.files.iter().any(|f| f.path == "ignored.txt"));
    assert_eq!(fs::read(repo.0.join(".git/index")).unwrap(), index_before);
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-z"]).stdout,
        status_before
    );
    assert_eq!(
        fs::read_to_string(repo.0.join("message.txt")).unwrap(),
        "working copy\n"
    );
}

#[test]
fn handles_unborn_branch_binary_large_and_empty_files() {
    let repo = Repository::new();
    repo.write("empty", "");
    repo.write("binary", [0, 1, 255]);
    repo.write("large", vec![b'a'; 256 * 1024 + 1]);
    repo.write("staged", "first change\n");
    repo.git(&["add", "staged"]);
    let review = git::capture(&repo.0).unwrap();
    assert_eq!(review.head, None);
    assert_eq!(review.branch.as_deref(), Some("main"));
    assert_eq!(review.files.len(), 4);
    assert!(
        review
            .files
            .iter()
            .find(|f| f.path == "binary")
            .unwrap()
            .sections[0]
            .text
            .contains("Binary")
    );
    assert!(
        review
            .files
            .iter()
            .find(|f| f.path == "large")
            .unwrap()
            .sections[0]
            .text
            .contains("256 KiB")
    );
    assert_eq!(
        review
            .files
            .iter()
            .find(|f| f.path == "empty")
            .unwrap()
            .sections[0]
            .text,
        ""
    );
    assert!(
        review
            .files
            .iter()
            .find(|f| f.path == "staged")
            .unwrap()
            .sections[0]
            .text
            .contains("+first change")
    );
}

#[cfg(unix)]
#[test]
fn preserves_rename_and_literal_pathspec_names() {
    let repo = Repository::new();
    let unusual = ":(glob)* file\nwith newline.txt";
    repo.write("old name.txt", "keep this content\n");
    repo.write(unusual, "before\n");
    repo.write("unrelated.txt", "unrelated before\n");
    repo.commit();
    repo.git(&["mv", "old name.txt", "new name.txt"]);
    repo.write(unusual, "after\n");
    repo.write("unrelated.txt", "unrelated after\n");
    let review = git::capture(&repo.0).unwrap();
    let renamed = review
        .files
        .iter()
        .find(|f| f.path == "new name.txt")
        .unwrap();
    assert_eq!(renamed.previous_path.as_deref(), Some("old name.txt"));
    assert!(renamed.sections[0].text.contains("keep this content"));
    let exact = review.files.iter().find(|f| f.path == unusual).unwrap();
    assert!(exact.sections[0].text.contains("+after"));
    assert!(!exact.sections[0].text.contains("unrelated"));
}

#[test]
fn supports_windows_valid_unusual_paths() {
    let repo = Repository::new_named("space and unicode-репо");
    fs::create_dir(repo.0.join("folder name")).unwrap();
    repo.write("folder name/naïve file.txt", "before\n");
    repo.write("-leading-dash.txt", "dash before\n");
    repo.commit();
    repo.write("folder name/naïve file.txt", "after\n");
    repo.write("-leading-dash.txt", "dash after\n");
    let review = git::capture(&repo.0).unwrap();
    assert!(
        review
            .files
            .iter()
            .any(|file| file.path == "folder name/naïve file.txt")
    );
    assert!(
        review
            .files
            .iter()
            .any(|file| file.path == "-leading-dash.txt")
    );
}

#[test]
fn clean_repo_and_detached_head_are_valid() {
    let repo = Repository::new();
    repo.write("base.txt", "base\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "--detach"]);
    let review = git::capture(&repo.0).unwrap();
    assert!(review.files.is_empty());
    assert!(review.head.is_some());
    assert!(review.branch.is_none());
}

#[test]
fn exposes_unresolved_conflicts() {
    let repo = Repository::new();
    repo.write("file.txt", "base\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "-b", "other"]);
    repo.write("file.txt", "other\n");
    repo.commit();
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("file.txt", "main\n");
    repo.commit();
    let merge = repo
        .command()
        .args(["merge", "--no-edit", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let review = git::capture(&repo.0).unwrap();
    assert!(review.files[0].conflict);
    assert!(review.files[0].sections[0].text.contains("<<<<<<<"));
}

#[cfg(unix)]
#[test]
fn shows_symlink_target_without_reading_target_contents() {
    use std::os::unix::fs::symlink;
    let repo = Repository::new();
    symlink("/definitely/missing/private-file", repo.0.join("link")).unwrap();
    let review = git::capture(&repo.0).unwrap();
    assert_eq!(review.files[0].sections[0].kind, "notice");
    assert!(
        review.files[0].sections[0]
            .text
            .contains("target contents are not read")
    );
}

#[test]
fn never_executes_repository_diff_helpers() {
    let repo = Repository::new();
    repo.write("document.txt", "before\n");
    repo.write(".gitattributes", "*.txt diff=unsafe\n");
    repo.commit();
    repo.write("document.txt", "after\n");
    configure_unsafe_helpers(&repo);
    let review = git::capture(&repo.0).unwrap();
    assert!(review.files[0].sections[0].text.contains("+after"));
    assert!(!repo.helper_marker().exists());
}

#[test]
fn configured_repository_helper_positive_control_creates_marker() {
    let repo = Repository::new();
    configure_unsafe_helpers(&repo);
    assert!(!repo.helper_marker().exists());
    invoke_unsafe_helper(&repo);
    assert!(repo.helper_marker().exists());
}

#[test]
fn missing_git_is_reported_as_a_review_desk_error() {
    let repo = Repository::new();
    repo.write("document.txt", "before\n");
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .args(["report", repo.0.to_str().unwrap()])
        .env("PATH", repo.0.to_str().unwrap())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("review-desk:"));
}

#[test]
fn rendered_source_is_inert_and_existing_output_is_preserved() {
    let repo = Repository::new();
    repo.write(
        "attack.html",
        "</script><script>window.COMPROMISED=true</script>&<img src=x>\n",
    );
    let review = git::capture(&repo.0).unwrap();
    let html = report::render(&review).unwrap();
    assert!(!html.contains("</script><script>window.COMPROMISED"));
    let data = html
        .split("id=\"review-data\">")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(data).unwrap();
    assert_eq!(
        value["files"][0]["sections"][0]["text"],
        "</script><script>window.COMPROMISED=true</script>&<img src=x>\n"
    );
    let output = repo.0.join("review.html");
    report::write(&review, &output).unwrap();
    let first = fs::read(&output).unwrap();
    assert!(report::write(&review, &output).is_err());
    assert_eq!(fs::read(&output).unwrap(), first);
}

#[test]
fn invalid_repository_exits_with_error_and_creates_no_report() {
    let repo = Repository::new();
    let output = repo.0.join("report.html");
    let result = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .arg("report")
        .arg(repo.0.join("missing"))
        .arg("--output")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("review-desk:"));
    assert!(!output.exists());
}

#[test]
fn large_file_and_file_count_caps_give_actionable_guidance() {
    let repo = Repository::new();
    repo.write("oversized.txt", vec![b'a'; 256 * 1024 + 10]);
    let single = git::capture(&repo.0).unwrap();
    let notice = &single.files[0].sections[0].text;
    assert!(
        notice.contains("256 KiB") && notice.contains("content omitted"),
        "{notice}"
    );

    for i in 0..301 {
        repo.write(&format!("f{i}.txt"), "x\n");
    }
    let err = git::capture(&repo.0).unwrap_err().to_string();
    assert!(
        err.contains("300-file limit") && err.contains("--base <rev>"),
        "{err}"
    );
}
