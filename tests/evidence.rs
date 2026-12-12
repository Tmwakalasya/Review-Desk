mod common;

use common::Repository;
use review_desk::bridge;
use review_desk::store::Store;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Desk {
    db: PathBuf,
    cwd: PathBuf,
}

impl Desk {
    fn new(repo: &Repository) -> Self {
        Self {
            db: repo.0.join(".git/evidence-test.db"),
            cwd: repo.0.clone(),
        }
    }

    fn run(&self, args: &[&str], extra_env: &[(&str, &str)]) -> String {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_review-desk"));
        cmd.args(args)
            .current_dir(&self.cwd)
            .env("REVIEW_DESK_DB", &self.db)
            .env("REVIEW_DESK_NO_USER_DEFAULTS", "1");
        for (key, value) in extra_env {
            cmd.env(key, value);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "review-desk {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

#[cfg(unix)]
fn write_fake_deadcheck(repo: &Repository) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = repo.0.join(".git/fake-deadcheck.sh");
    let body = r#"#!/bin/sh
if [ "$1" = "-version" ]; then
  echo "v0.2.0-test"
  exit 0
fi
cat <<JSON
{
  "path": "${2}",
  "manifests": [{"filename": "package.json", "path": "${2}/package.json"}],
  "dependencies": [
    {
      "dependency": {
        "name": "lodash",
        "ecosystem": "npm",
        "source": "${2}/package.json",
        "constraint": "4.17.20",
        "resolved_version": "4.17.20",
            "version_source":"${2}/package-lock.json",
        "direct": true,
        "dev": false
      },
      "complete": true,
        "checks":[{"name":"vulnerability","status":"complete"},{"name":"deprecation","status":"complete"},{"name":"staleness","status":"complete"}],
        "findings": [
        {
          "kind": "cve",
          "severity": "critical",
          "title": "CVE-2021-23337",
          "detail": "Command Injection in lodash",
          "suggestion": "upgrade to 4.17.21",
          "cvss": 7.2,
          "fixed_version": "4.17.21"
        },
        {
          "kind": "deprecated",
          "severity": "warning",
          "title": "DEPRECATED",
          "detail": "legacy helper"
        }
      ]
    }
  ],
  "dependency_count":1,"checked_dependency_count":1,
        "warnings": null,
  "score": 42,
  "grade": "poor",
  "partial": false,
  "duration_ms": 120
}
JSON
"#;
    fs::write(&script, body).unwrap();
    let mut perms = fs::metadata(&script).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script, perms).unwrap();
    script
}

#[test]
fn non_manifest_review_skips_evidence_execution() {
    let repo = Repository::new();
    repo.write("lib.rs", "pub fn x() {}\n");
    repo.commit();
    repo.write("lib.rs", "pub fn x() -> i32 { 1 }\n");

    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "Pure Rust edit"], &[]);

    let store = Store::open(&desk.db).unwrap();
    let bundle = store.round_evidence(1, None, false).unwrap();
    assert!(!bundle.has_manifests);
    assert!(bundle.runs.is_empty());
}

#[test]
fn manifest_review_respects_offline_default_and_toml_ceiling() {
    let repo = Repository::new();
    repo.write("package.json", "{\"name\":\"demo\"}\n");
    repo.commit();
    repo.write(
        "package.json",
        "{\n  \"name\": \"demo\",\n  \"dependencies\": {\n    \"lodash\": \"4.17.20\"\n  }\n}\n",
    );
    repo.write(
        "package-lock.json",
        r#"{"lockfileVersion":3,"packages":{"node_modules/lodash":{"version":"4.17.20"}}}"#,
    );

    let desk = Desk::new(&repo);
    let out = desk.run(&["submit", "--title", "Add lodash"], &[]);
    assert!(out.contains("skipped (offline policy)"), "{out}");

    let store = Store::open(&desk.db).unwrap();
    let bundle = store.round_evidence(1, None, false).unwrap();
    assert!(bundle.has_manifests);
    assert_eq!(bundle.runs.len(), 1);
    assert_eq!(
        format!("{:?}", bundle.runs[0].status),
        "SkippedOfflinePolicy"
    );
    assert!(!bundle.runs[0].network_used);
    assert!(bundle.runs[0].digest_matches);

    // Even with --allow-network, .review-desk.toml allow_network = false acts as a ceiling.
    repo.write(
        ".review-desk.toml",
        "[providers.deadcheck]\nallow_network = false\n",
    );
    let show_json = desk.run(&["evidence", "run", "1", "--allow-network", "--json"], &[]);
    let parsed: Value = serde_json::from_str(&show_json).unwrap();
    assert_eq!(
        parsed["network_decision"]["enforced_offline_by_repo"],
        Value::Bool(true)
    );
    assert_eq!(
        parsed["runs"][0]["status"],
        Value::String("skipped_offline_policy".into())
    );
}

#[cfg(unix)]
#[test]
fn deadcheck_provider_persists_findings_coverage_and_bridge_payload() {
    let repo = Repository::new();
    repo.write("package.json", "{\"name\":\"demo\"}\n");
    repo.commit();
    repo.write(
        "package.json",
        "{\n  \"name\": \"demo\",\n  \"dependencies\": {\n    \"lodash\": \"4.17.20\"\n  }\n}\n",
    );
    repo.write(
        "package-lock.json",
        r#"{"lockfileVersion":3,"packages":{"node_modules/lodash":{"version":"4.17.20"}}}"#,
    );
    let fake_bin = write_fake_deadcheck(&repo);
    let fake_bin_str = fake_bin.to_string_lossy().into_owned();

    let desk = Desk::new(&repo);
    let out = desk.run(
        &["submit", "--title", "Add lodash", "--allow-network"],
        &[("REVIEW_DESK_DEADCHECK_BIN", &fake_bin_str)],
    );
    assert!(out.contains("completed (1 critical, 1 warnings)"), "{out}");

    let store = Store::open(&desk.db).unwrap();
    let summaries = store.list(true).unwrap();
    assert_eq!(summaries[0].evidence_critical, 1);
    assert_eq!(summaries[0].evidence_warning, 1);
    assert!(!summaries[0].evidence_incomplete);

    let bundle_json = bridge::handle(
        &desk.db,
        &json!({ "op": "dependency_evidence", "id": 1, "allow_network": true }).to_string(),
    );
    let value: Value = serde_json::from_str(&bundle_json).unwrap();
    let ok = &value["ok"];
    assert_eq!(ok["has_manifests"], Value::Bool(true));
    assert_eq!(
        ok["runs"][0]["provider_id"],
        Value::String("deadcheck".into())
    );
    assert_eq!(ok["runs"][0]["digest_matches"], Value::Bool(true));
    assert_eq!(
        ok["runs"][0]["coverage"][0]["status"],
        Value::String("complete".into())
    );
    assert_eq!(
        ok["runs"][0]["coverage"][1]["status"],
        Value::String("unsupported".into())
    );
    assert_eq!(ok["runs"][0]["findings"][0]["line"], Value::from(4));
    assert_eq!(
        ok["runs"][0]["findings"][0]["severity"],
        Value::String("critical".into())
    );

    let db_version: i64 = rusqlite::Connection::open(&desk.db)
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(db_version, review_desk::store::SCHEMA_VERSION);
}

fn assert_blocked(desk: &Desk) {
    let response = bridge::handle(
        &desk.db,
        &json!({"op":"verdict","id":1,"round":1,"verdict":"approved","note":"must not persist"})
            .to_string(),
    );
    assert!(response.contains("Approval blocked"), "{response}");
    let output = Command::new(env!("CARGO_BIN_EXE_review-desk"))
        .current_dir(&desk.cwd)
        .env("REVIEW_DESK_DB", &desk.db)
        .args(["approve", "1", "must not persist"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Approval blocked"));
    let round = Store::open(&desk.db).unwrap().round(1, None).unwrap();
    assert!(round.info.verdict.is_none());
    assert!(round.comments.is_empty());
}

const STRICT: &str = "[review_policy]\nrequire_complete_coverage = true\nblock_new_critical_vulnerabilities = true\n";

#[test]
fn enforced_rules_survive_skip_offline_and_policy_deletion() {
    let repo = Repository::new();
    repo.write(".review-desk.toml", STRICT);
    repo.write("package.json", "{}");
    repo.commit();
    repo.write("package.json", r#"{"dependencies":{"lib":"1.0.0"}}"#);
    fs::remove_file(repo.0.join(".review-desk.toml")).unwrap();
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--skip-evidence", "--title", "strict"], &[]);
    assert_blocked(&desk);
    let value: Value =
        serde_json::from_str(&desk.run(&["evidence", "run", "1", "--json"], &[])).unwrap();
    assert_eq!(value["approval"]["blocked"], true);
    assert_eq!(value["runs"][0]["status"], "skipped_offline_policy");
    assert_blocked(&desk);
    desk.run(&["request-changes", "1", "Provide a checked lockfile"], &[]);
}

#[test]
fn advisory_by_default_and_no_dependency_gate_for_code() {
    for strict in [false, true] {
        let repo = Repository::new();
        if strict {
            repo.write(".review-desk.toml", STRICT);
        }
        repo.write("notes", "initial");
        repo.commit();
        repo.write(if strict { "notes" } else { "package.json" }, "{}");
        let desk = Desk::new(&repo);
        desk.run(&["submit", "--title", "no gate"], &[]);
        desk.run(&["approve", "1"], &[]);
    }
}

#[test]
fn corrupt_or_legacy_inputs_cannot_be_replayed_or_authorize() {
    let repo = Repository::new();
    repo.write(".review-desk.toml", STRICT);
    repo.write("notes", "init");
    repo.commit();
    repo.write("package.json", "{}");
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "bound"], &[]);
    let db = rusqlite::Connection::open(&desk.db).unwrap();
    assert!(db.execute("INSERT INTO evidence_runs(round_id,provider_id,kind,snapshot_digest,status,started_at) VALUES(1,'deadcheck','dependency','wrong','completed',1)",[]).is_err());
    for sql in [
        "UPDATE round_files SET after='changed' WHERE path='package.json'",
        "DELETE FROM evidence_snapshots",
    ] {
        db.execute(sql, []).unwrap();
        let mut store = Store::open(&desk.db).unwrap();
        assert!(store.run_evidence(1, 1, false).is_err());
        let bundle = store.round_evidence(1, None, false).unwrap();
        assert!(!bundle.snapshot_verified);
        assert!(!bundle.runs[0].digest_matches);
        assert_blocked(&desk);
    }
}

#[cfg(unix)]
fn fixture(repo: &Repository, body: &str) -> PathBuf {
    let file = write_fake_deadcheck(repo);
    let old = fs::read_to_string(&file).unwrap();
    fs::write(&file, old.replace("cat <<JSON", body)).unwrap();
    file
}

#[cfg(unix)]
fn run_online(desk: &Desk, binary: &std::path::Path) -> Value {
    serde_json::from_str(&desk.run(
        &[
            "evidence",
            "run",
            "1",
            "--round",
            "1",
            "--allow-network",
            "--json",
        ],
        &[("REVIEW_DESK_DEADCHECK_BIN", binary.to_str().unwrap())],
    ))
    .unwrap()
}

#[cfg(unix)]
const PACKAGE: &str = r#"{"dependencies":{"lodash":"4.17.20"}}"#;
#[cfg(unix)]
const LOCK: &str =
    r#"{"lockfileVersion":3,"packages":{"node_modules/lodash":{"version":"4.17.20"}}}"#;

#[cfg(unix)]
#[test]
fn nested_lock_only_replay_uses_frozen_companions_and_cleans_up() {
    let repo = Repository::new();
    for dir in ["one", "two"] {
        fs::create_dir(repo.0.join(dir)).unwrap();
        repo.write(&format!("{dir}/package.json"), PACKAGE);
    }
    repo.write("private.txt", "must stay private");
    repo.commit();
    for dir in ["one", "two"] {
        repo.write(&format!("{dir}/package-lock.json"), LOCK);
    }
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "two locks", "--skip-evidence"], &[]);
    repo.write("one/package.json", "{}");
    repo.write("two/package-lock.json", "{}");
    desk.run(&["submit", "--review", "1", "--skip-evidence"], &[]);
    let marker = repo.0.join(".git/stage");
    let binary = fixture(
        &repo,
        &format!(
            r#"set -eu
test "$PWD" = "$2"
test ! -e "$2/private.txt"
test ! -e "$2/.git"
test "$(cat "$2/package.json")" = '{PACKAGE}'
test "$(cat "$2/package-lock.json")" = '{LOCK}'
echo "$2" >> '{}'
cat <<JSON"#,
            marker.display()
        ),
    );
    let v = run_online(&desk, &binary);
    let run = &v["runs"][0];
    assert_eq!(run["status"], "completed", "{v}");
    assert_eq!(run["findings"][0]["file_path"], "one/package.json");
    assert_eq!(run["findings"][1]["file_path"], "two/package.json");
    assert_eq!(v["round_number"], 1);
    assert!(
        Store::open(&desk.db)
            .unwrap()
            .round_evidence(1, Some(2), false)
            .unwrap()
            .runs
            .is_empty()
    );
    let dirs = fs::read_to_string(marker).unwrap();
    assert_eq!(dirs.lines().count(), 2);
    for path in dirs.lines() {
        assert!(!std::path::Path::new(path).exists());
    }
}

#[cfg(unix)]
#[test]
fn fatal_empty_and_incomplete_reports_never_pass() {
    let repo = Repository::new();
    repo.write(".review-desk.toml", STRICT);
    repo.write("notes", "init");
    repo.commit();
    repo.write("package.json", PACKAGE);
    repo.write("package-lock.json", LOCK);
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "bad report", "--skip-evidence"], &[]);
    for body in [
        r#"echo '{"error":"fatal","code":3}'; exit 0"#,
        "echo '{}'; exit 0",
        "echo '{}'; exit 3",
    ] {
        let v = run_online(&desk, &fixture(&repo, body));
        assert_eq!(v["runs"][0]["status"], "failed");
        assert_blocked(&desk);
    }
    let bin = write_fake_deadcheck(&repo);
    let fixture = fs::read_to_string(&bin).unwrap();
    fs::write(
        &bin,
        fixture
            .replace(
                "\"warnings\": null",
                r#""warnings":[{"kind":"timeout","message":"metadata unavailable"}]"#,
            )
            .replace("\"status\":\"complete\"", "\"status\":\"failed\""),
    )
    .unwrap();
    let v = run_online(&desk, &bin);
    assert_eq!(v["runs"][0]["status"], "partial", "{v}");
    assert_eq!(v["runs"][0]["findings"][0]["verification"], "unverified");
    assert_eq!(v["runs"][0]["coverage"][0]["unverified_count"], 1);
    assert_blocked(&desk);
}

#[cfg(unix)]
#[test]
fn new_critical_blocks_existing_does_not_and_receipts_are_atomic() {
    for (existing, cvss, blocked) in [(false, 9.2, true), (true, 9.2, false), (false, 7.2, false)] {
        let repo = Repository::new();
        repo.write(".review-desk.toml", STRICT);
        if existing {
            repo.write("package.json", PACKAGE);
            repo.write("package-lock.json", LOCK);
        }
        repo.commit();
        repo.write("package.json", format!("{PACKAGE}\n"));
        repo.write("package-lock.json", LOCK);
        let desk = Desk::new(&repo);
        desk.run(&["submit", "--title", "risk", "--skip-evidence"], &[]);
        let bin = write_fake_deadcheck(&repo);
        let body = fs::read_to_string(&bin)
            .unwrap()
            .replace("7.2,", &format!("{cvss},"));
        fs::write(&bin, body).unwrap();
        let v = run_online(&desk, &bin);
        assert_eq!(v["approval"]["blocked"], blocked, "{v}");
        if blocked {
            assert_blocked(&desk);
        } else {
            desk.run(&["approve", "1"], &[]);
        }
        let mut store = Store::open(&desk.db).unwrap();
        let history = store.export_review(1).unwrap().provider_evidence;
        assert_eq!(
            history[0].receipt.as_ref().map(|r| r.run_id),
            (!blocked).then_some(history[0].runs[0].id)
        );
        let db = rusqlite::Connection::open(&desk.db).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM approval_receipts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            i64::from(!blocked)
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM evidence_runs WHERE raw_json IS NOT NULL",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        store.delete_review(1).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM approval_receipts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[cfg(unix)]
#[test]
fn large_lock_is_bound_even_when_diff_text_is_omitted() {
    let repo = Repository::new();
    repo.write("package.json", PACKAGE);
    repo.write(".review-desk.toml", STRICT);
    repo.commit();
    repo.write(
        "package-lock.json",
        format!("{LOCK}{}", " ".repeat(540_000)),
    );
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "large lock", "--skip-evidence"], &[]);
    repo.write("package-lock.json", "{}");
    let bin = write_fake_deadcheck(&repo);
    let first = run_online(&desk, &bin);
    assert_eq!(first["runs"][0]["status"], "completed");
    let original = format!("{LOCK}{}", " ".repeat(540_000));
    repo.write("package-lock.json", original.replace("4.17.20", "4.17.21"));
    let response = bridge::handle(
        &desk.db,
        &json!({"op":"verdict","id":1,"round":1,"verdict":"approved"}).to_string(),
    );
    assert!(
        response.contains("dependency inputs changed") || response.contains("repository changed"),
        "{response}"
    );
    repo.write("package-lock.json", original);
    let db = rusqlite::Connection::open(&desk.db).unwrap();
    db.execute(
        "UPDATE evidence_snapshots SET inputs_json=replace(inputs_json,'4.17.20','4.17.21')",
        [],
    )
    .unwrap();
    assert!(
        Store::open(&desk.db)
            .unwrap()
            .run_evidence(1, 1, false)
            .is_err()
    );
    assert_blocked(&desk);
}

#[cfg(unix)]
#[test]
fn pending_or_failed_retry_invalidates_previous_pass() {
    let repo = Repository::new();
    repo.write(
        ".review-desk.toml",
        "[review_policy]\nrequire_complete_coverage = true\n",
    );
    repo.commit();
    repo.write("package.json", PACKAGE);
    repo.write("package-lock.json", LOCK);
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "rerun", "--skip-evidence"], &[]);
    let bin = write_fake_deadcheck(&repo);
    assert_eq!(run_online(&desk, &bin)["approval"]["blocked"], false);
    let db = rusqlite::Connection::open(&desk.db).unwrap();
    db.execute("UPDATE evidence_snapshots SET generation=generation+1", [])
        .unwrap();
    assert_blocked(&desk);
    let v = run_online(&desk, &fixture(&repo, "exit 3"));
    assert_eq!(v["pending"], false);
    assert_eq!(v["runs"][0]["status"], "failed");
    assert_blocked(&desk);
}

#[test]
fn captured_offline_ceiling_applies_to_bridge_after_config_is_removed() {
    let repo = Repository::new();
    repo.write("notes", "base");
    repo.commit();
    repo.write(
        ".review-desk.toml",
        "[providers.deadcheck]\nallow_network=false\n",
    );
    repo.write("package.json", "{}");
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "private", "--skip-evidence"], &[]);
    fs::remove_file(repo.0.join(".review-desk.toml")).unwrap();
    let response = bridge::handle(
        &desk.db,
        &json!({"op":"run_evidence","id":1,"round":1,"allow_network":true}).to_string(),
    );
    let data: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(data["ok"]["network_decision"]["allowed"], false);
    assert_eq!(data["ok"]["runs"][0]["status"], "skipped_offline_policy");
}

#[test]
fn upgrade_v6_keeps_agent_reports_separate_from_policy_proof() {
    use review_desk::snapshot;
    use review_desk::store::{MIGRATIONS, NewReview};
    let repo = Repository::new();
    repo.write(".review-desk.toml", STRICT);
    repo.write("package.json", "{}");
    repo.commit();
    repo.write("package.json", r#"{"name":"sample"}"#);
    let desk = Desk::new(&repo);
    let base = snapshot::resolve_base(&repo.0, None).unwrap();
    let captured = snapshot::capture(&repo.0, &base).unwrap();
    let digest = captured.digest().unwrap();
    {
        let mut old = Store::open_with(&desk.db, &MIGRATIONS[..5]).unwrap();
        old.create_review(
            &NewReview {
                title: "v6",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &captured,
        )
        .unwrap();
    }
    let mut store = Store::open(&desk.db).unwrap();
    assert_eq!(
        store
            .review(1)
            .unwrap()
            .latest()
            .unwrap()
            .snapshot_digest
            .as_ref(),
        Some(&digest)
    );
    assert!(store.run_evidence(1, 1, false).is_err());
    assert_blocked(&desk);
    store.add_round(1, None, None, &captured).unwrap();
    let report=bridge::handle(&desk.db,&json!({"op":"evidence","review_id":1,"round":2,"digest":digest,"provider":"deadcheck","check":"direct_dependencies","result":"passed","started_at":1,"finished_at":2}).to_string());
    assert!(report.contains("\"verified\":false"), "{report}");
    let bundle = store.round_evidence(1, None, false).unwrap();
    assert!(bundle.snapshot_verified && bundle.approval.blocked && bundle.runs.is_empty());
    assert!(
        store
            .set_verdict(1, 2, review_desk::store::Verdict::Approved, None)
            .is_err()
    );
}

#[test]
fn export_and_delete_include_the_full_local_scan_history() {
    let repo = Repository::new();
    repo.write("package.json", r#"{"name":"unchanged-private-companion"}"#);
    repo.commit();
    repo.write("package-lock.json", "{}");
    let desk = Desk::new(&repo);
    desk.run(&["submit", "--title", "history"], &[]);
    let mut store = Store::open(&desk.db).unwrap();
    let rev = store.revision().unwrap();
    store.run_evidence(1, 1, false).unwrap();
    assert_ne!(store.revision().unwrap(), rev);
    let export = store.export_review(1).unwrap();
    assert_eq!(export.provider_evidence[0].runs.len(), 2);
    assert!(
        !serde_json::to_string(&export)
            .unwrap()
            .contains("unchanged-private-companion")
    );
    assert_eq!(store.delete_review(1).unwrap().deleted_evidence, 2);
    let db = rusqlite::Connection::open(&desk.db).unwrap();
    for table in ["evidence_runs", "evidence_coverage", "evidence_snapshots"] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
