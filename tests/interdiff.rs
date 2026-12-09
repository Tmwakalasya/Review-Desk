mod common;
use common::Repository;
use review_desk::{
    interdiff::{Kind, between},
    snapshot,
    store::{Round, RoundFile, RoundInfo},
};

fn round(repo: &Repository, base: &str, number: i64) -> Round {
    let snapshot = snapshot::capture(&repo.0, base).unwrap();
    Round {
        info: RoundInfo {
            id: number,
            number,
            summary: None,
            base: base.into(),
            head: None,
            branch: None,
            verdict: None,
            verdict_at: None,
            submitted_at: 0,
            file_count: snapshot.files.len() as i64,
            snapshot_digest: None,
        },
        files: snapshot
            .files
            .into_iter()
            .map(|file| RoundFile {
                file,
                viewed: false,
            })
            .collect(),
        comments: vec![],
        evidence: vec![],
        current_snapshot_digest: None,
        attention: vec![],
    }
}

#[test]
fn binary_and_oversized_changes_are_not_silently_omitted() {
    let repo = Repository::new();
    repo.write("binary", b"base\0");
    repo.write("large", "x".repeat(600_000));
    repo.commit();
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    repo.write("binary", b"next\0");
    repo.write("large", "y".repeat(600_000));
    let first = round(&repo, &base, 1);
    repo.write("binary", b"last\0");
    repo.write("large", "z".repeat(600_000));
    let next = round(&repo, &base, 2);
    let changes = between(&first, &next);
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|f| f.kind == Kind::Unreadable));
}

#[test]
fn rename_and_rename_reversal_include_both_paths_even_with_identical_text() {
    let repo = Repository::new();
    repo.write("old", "same text\n");
    repo.commit();
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let first = round(&repo, &base, 1);
    repo.git(&["mv", "old", "new"]);
    let next = round(&repo, &base, 2);
    assert_eq!(next.files[0].file.previous_path.as_deref(), Some("old"));
    let changes = between(&first, &next);
    assert!(
        changes
            .iter()
            .any(|f| f.path == "old" && f.kind == Kind::Removed)
    );
    assert!(
        changes
            .iter()
            .any(|f| f.path == "new" && f.kind == Kind::Created)
    );
    let reversed = between(&next, &first);
    assert!(
        reversed
            .iter()
            .any(|f| f.path == "old" && f.kind == Kind::Created)
    );
    assert!(
        reversed
            .iter()
            .any(|f| f.path == "new" && f.kind == Kind::Removed)
    );
    assert!(between(&next, &next).is_empty());
}

#[test]
fn unchanged_text_is_omitted_and_reverted_text_is_shown() {
    let repo = Repository::new();
    repo.write("text", "base\n");
    repo.commit();
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    repo.write("text", "edited\n");
    let first = round(&repo, &base, 1);
    assert!(between(&first, &first).is_empty());
    repo.write("text", "base\n");
    let next = round(&repo, &base, 2);
    let changes = between(&first, &next);
    assert_eq!(changes.len(), 1);
    assert!(changes[0].back_to_base);
    assert!(changes[0].patch.as_ref().unwrap().contains("+base"));
}

#[cfg(unix)]
#[test]
fn executable_mode_only_changes_and_reversions_stay_visible() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let repo = Repository::new();
    repo.git(&["config", "core.filemode", "true"]);
    repo.write("script", "echo hello\n");
    fs::set_permissions(repo.0.join("script"), fs::Permissions::from_mode(0o644)).unwrap();
    repo.commit();
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let first = round(&repo, &base, 1);
    fs::set_permissions(repo.0.join("script"), fs::Permissions::from_mode(0o755)).unwrap();
    let next = round(&repo, &base, 2);
    assert!(
        next.files[0]
            .file
            .notice
            .as_ref()
            .unwrap()
            .contains("100644 → 100755")
    );
    assert_eq!(between(&first, &next).len(), 1);
    assert!(between(&next, &next).is_empty());
    assert_eq!(between(&next, &first).len(), 1);
}
