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

#[test]
fn cumulative_baseline_picks_last_reviewed_round_and_keeps_intermediate_edits() {
    use review_desk::interdiff::{BaselineReason, default_baseline, latest_reviewed_round};
    use review_desk::store::{NewReview, Store, Verdict};

    let info = |number: i64, verdict: Option<Verdict>| RoundInfo {
        id: number,
        number,
        summary: None,
        base: "base".into(),
        head: None,
        branch: None,
        verdict,
        verdict_at: verdict.map(|_| 10),
        submitted_at: number,
        file_count: 1,
        snapshot_digest: None,
    };

    // Round 1 decided -> Round 2 unreviewed -> Round 3 compares against Round 1 cumulatively.
    let rounds = vec![
        info(1, Some(Verdict::ChangesRequested)),
        info(2, None),
        info(3, None),
    ];
    assert_eq!(latest_reviewed_round(&rounds, 3), Some(1));
    let baseline = default_baseline(&rounds, 3).unwrap();
    assert_eq!(baseline.round, 1);
    assert_eq!(baseline.reason, BaselineReason::LastReviewed);
    assert!(baseline.cumulative);
    assert_eq!(baseline.skipped_rounds, 1);

    // Round 2 after Round 1 decided -> LastReviewed, non-cumulative.
    let r2_baseline = default_baseline(&rounds, 2).unwrap();
    assert_eq!(r2_baseline.round, 1);
    assert_eq!(r2_baseline.reason, BaselineReason::LastReviewed);
    assert!(!r2_baseline.cumulative);
    assert_eq!(r2_baseline.skipped_rounds, 0);

    // No earlier decided rounds -> falls back to immediately previous round.
    let undecided = vec![info(1, None), info(2, None), info(3, None)];
    let fallback = default_baseline(&undecided, 3).unwrap();
    assert_eq!(fallback.round, 2);
    assert_eq!(fallback.reason, BaselineReason::PreviousRound);
    assert!(!fallback.cumulative);
    assert_eq!(fallback.skipped_rounds, 0);

    // Multi-cycle: Round 1 decided, Round 2 decided, Round 3 unreviewed, Round 4 -> compares against Round 2.
    let multi = vec![
        info(1, Some(Verdict::ChangesRequested)),
        info(2, Some(Verdict::ChangesRequested)),
        info(3, None),
        info(4, None),
    ];
    let r4_baseline = default_baseline(&multi, 4).unwrap();
    assert_eq!(r4_baseline.round, 2);
    assert_eq!(r4_baseline.reason, BaselineReason::LastReviewed);
    assert!(r4_baseline.cumulative);
    assert_eq!(r4_baseline.skipped_rounds, 1);

    // End-to-end Store::interdiff_since_last_reviewed preserves Round 2 edits when Round 3 touches another file.
    let repo = Repository::new();
    repo.write("a.txt", "a0\n");
    repo.write("b.txt", "b0\n");
    repo.commit();
    let base = snapshot::resolve_base(&repo.0, None).unwrap();

    repo.write("a.txt", "a1\n");
    let snap1 = snapshot::capture(&repo.0, &base).unwrap();
    let db = repo.0.join(".git/cumulative-interdiff.db");
    let mut store = Store::open(&db).unwrap();
    let id = store
        .create_review(
            &NewReview {
                title: "Cumulative",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &snap1,
        )
        .unwrap();
    store
        .set_verdict(id, 1, Verdict::ChangesRequested, Some("Fix both files"))
        .unwrap();

    // Round 2 edits a.txt (reviewer is away; no verdict on Round 2).
    repo.write("a.txt", "a2\n");
    let snap2 = snapshot::capture(&repo.0, &base).unwrap();
    store.add_round(id, Some("Fixed a"), None, &snap2).unwrap();

    // Round 3 edits only b.txt; a.txt is untouched between Round 2 and Round 3.
    repo.write("b.txt", "b3\n");
    let snap3 = snapshot::capture(&repo.0, &base).unwrap();
    store.add_round(id, Some("Fixed b"), None, &snap3).unwrap();

    let cumulative = store.interdiff_since_last_reviewed(id, None).unwrap();
    assert_eq!(cumulative.earlier, 1);
    assert_eq!(cumulative.later, 3);
    assert_eq!(cumulative.baseline_reason, BaselineReason::LastReviewed);
    assert!(cumulative.cumulative);
    assert_eq!(cumulative.skipped_rounds, 1);
    let paths: Vec<&str> = cumulative.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths.contains(&"a.txt"),
        "Round 2 edit must not be hidden: {paths:?}"
    );
    assert!(
        paths.contains(&"b.txt"),
        "Round 3 edit must be included: {paths:?}"
    );

    // Explicit Round 2 -> Round 3 comparison sees only b.txt.
    let explicit = store.interdiff_between(id, 2, 3).unwrap();
    assert_eq!(explicit.earlier, 2);
    assert_eq!(explicit.later, 3);
    assert_eq!(explicit.baseline_reason, BaselineReason::Explicit);
    assert!(!explicit.cumulative);
    assert_eq!(explicit.files.len(), 1);
    assert_eq!(explicit.files[0].path, "b.txt");
    assert!(store.interdiff_between(id, 3, 3).is_err());
    assert!(store.interdiff_between(id, 0, 2).is_err());
}
