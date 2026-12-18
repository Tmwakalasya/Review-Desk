mod common;

use common::Repository;
use review_desk::mcp::{Config, Server};
use review_desk::snapshot;
use review_desk::store::{NewComment, NewReview, Side, Store, Verdict};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufReader, Cursor, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

fn call(server: &mut Server, requests: &[Value]) -> Vec<Value> {
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    server
        .serve(Cursor::new(format!("{input}\n")), &mut output)
        .unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn server(repo: &Repository, name: &str) -> (Server, std::path::PathBuf) {
    let database = std::env::temp_dir().join(format!(
        "review-desk-mcp-{name}-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let server = Server::new(Config {
        database: database.clone(),
        allowed_roots: vec![repo.0.clone()],
        timeout: Duration::from_secs(30),
    })
    .unwrap();
    (server, database)
}

#[test]
fn exposes_only_agent_tools_and_rejects_unknown_fields() {
    let repo = Repository::new();
    let (mut server, database) = server(&repo, "schema");
    let responses = call(
        &mut server,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
            json!({
                "jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":"review.status","arguments":{"review_id":1,"repo_root":repo.0,"unexpected":true}}
            }),
        ],
    );
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "review-desk");
    let names = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec![
            "review.submit",
            "review.status",
            "review.feedback",
            "review.resubmit",
            "review.evidence"
        ]
    );
    assert!(!names.iter().any(|name| name.contains("approve")));
    assert_eq!(responses[2]["error"]["code"], -32602);

    let invalid = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":4,"method":"tools/call",
            "params":{"name":"review.status","arguments":{"review_id":0,"repo_root":repo.0}}
        })],
    )[0]
    .clone();
    assert_eq!(invalid["error"]["code"], -32602);
    let _ = fs::remove_file(database);
}

#[test]
fn submit_is_allowlisted_and_idempotent_and_resubmit_requires_expected_round() {
    let repo = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "first change\n");
    let (mut server, database) = server(&repo, "writes");
    let submit = json!({
        "jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"review.submit","arguments":{
            "title":"MCP review","repo_root":repo.0,"idempotency_key":"submit-1"
        }}
    });
    let responses = call(&mut server, &[submit.clone(), submit]);
    let review_id = responses[0]["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        responses[1]["result"]["structuredContent"]["review_id"],
        review_id
    );
    let digest = responses[0]["result"]["structuredContent"]["snapshot_digest"]
        .as_str()
        .unwrap();
    let evidence = json!({
        "jsonrpc":"2.0","id":4,"method":"tools/call",
        "params":{"name":"review.evidence","arguments":{
            "review_id":review_id,"repo_root":repo.0,"round":1,"digest":digest,
            "provider":"cargo","check":"cargo test","result":"passed",
            "started_at":100,"finished_at":110,"provenance":"agent_reported",
            "run_id":"run-1","idempotency_key":"evidence-1"
        }}
    });
    let evidence_response = call(&mut server, &[evidence.clone(), evidence])[0].clone();
    assert_eq!(
        evidence_response["result"]["structuredContent"]["verified"],
        false
    );
    assert_eq!(
        evidence_response["result"]["structuredContent"]["provenance"],
        "agent_reported"
    );

    let conflict = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":6,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"different","repo_root":repo.0,"idempotency_key":"submit-1"
            }}
        })],
    )[0]
    .clone();
    assert_eq!(conflict["result"]["isError"], true);
    assert!(
        conflict["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("reused with different arguments")
    );

    repo.write("change.txt", "second change\n");
    let resubmit = json!({
        "jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"review.resubmit","arguments":{
            "review_id":review_id,"repo_root":repo.0,"summary":"Addressed feedback",
            "expected_round":1,"idempotency_key":"resubmit-1"
        }}
    });
    let response = call(&mut server, &[resubmit])[0].clone();
    assert_eq!(response["result"]["structuredContent"]["round"], 2);

    let status = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"review.status","arguments":{"review_id":review_id,"repo_root":repo.0,"round":1}}
        })],
    )[0].clone();
    assert_eq!(
        status["result"]["structuredContent"]["round"]["evidence"][0]["stale"],
        true
    );

    repo.write("change.txt", "third change\n");
    let stale = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"review.resubmit","arguments":{
                "review_id":review_id,"repo_root":repo.0,"summary":"Stale write",
                "expected_round":1,"idempotency_key":"resubmit-stale"
            }}
        })],
    )[0]
    .clone();
    assert_eq!(stale["result"]["isError"], true);
    assert!(
        stale["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("changed from round 1")
    );

    let _ = fs::remove_file(database);
}

#[test]
fn rejects_a_repository_outside_the_allowlist() {
    let repo = Repository::new();
    let other = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "changed\n");
    let (mut server, database) = server(&repo, "roots");
    let response = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"not allowed","repo_root":other.0,"idempotency_key":"bad-root"
            }}
        })],
    )[0]
    .clone();
    assert_eq!(response["result"]["isError"], true);
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("not allowed")
    );
    let _ = fs::remove_file(database);
}

#[test]
fn timeout_is_checked_before_tool_work() {
    let repo = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "changed\n");
    let database = std::env::temp_dir().join(format!(
        "review-desk-mcp-timeout-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut server = Server::new(Config {
        database: database.clone(),
        allowed_roots: vec![repo.0.clone()],
        timeout: Duration::ZERO,
    })
    .unwrap();
    let response = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"too late","repo_root":repo.0,"idempotency_key":"timeout"
            }}
        })],
    )[0]
    .clone();
    assert_eq!(response["result"]["isError"], true);
    assert!(!database.exists());
}

#[test]
fn status_redacts_undecided_comments_and_omits_file_blobs() {
    let repo = Repository::new();
    repo.write("change.txt", "secret-before-marker-111\nline two\n");
    repo.commit();
    repo.write("change.txt", "secret-after-marker-222\nline two\n");
    let (mut server, database) = server(&repo, "redact");

    let submit = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"Redaction check","repo_root":repo.0,"idempotency_key":"submit-redact"
            }}
        })],
    )[0]
    .clone();
    let review_id = submit["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();

    let status_before = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"review.status","arguments":{
                "review_id":review_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    let attention_before = status_before["result"]["structuredContent"]["round"]["attention"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        !attention_before
            .iter()
            .any(|signal| signal["code"] == "no_reviewer_notes"),
        "undecided status must not expose comment-presence oracle in attention signals"
    );
    assert!(
        attention_before
            .iter()
            .any(|signal| signal["code"] == "no_evidence"),
        "non-comment attention signals must be preserved"
    );

    // Add a private draft comment while the review is still undecided and mark file viewed.
    let mut store = Store::open(&database).unwrap();
    store
        .add_comment(
            review_id,
            1,
            &NewComment {
                path: Some("change.txt"),
                line: Some((1, Side::New)),
                end_line: None,
                body: "PRIVATE_UNDECIDED_COMMENT_999",
            },
        )
        .unwrap();
    store.set_viewed(review_id, 1, "change.txt", true).unwrap();

    let status_undecided = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"review.status","arguments":{
                "review_id":review_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    let raw_undecided = status_undecided.to_string();
    assert!(!raw_undecided.contains("PRIVATE_UNDECIDED_COMMENT_999"));
    assert!(!raw_undecided.contains("secret-before-marker-111"));
    assert!(!raw_undecided.contains("secret-after-marker-222"));
    assert!(!raw_undecided.contains("@@"));

    let structured = &status_undecided["result"]["structuredContent"];
    assert_eq!(structured["review"]["id"], review_id);
    assert_eq!(structured["review"]["status"], "needs_review");
    let round = &structured["round"];
    assert!(round.get("comments").is_none());
    assert_eq!(round["comment_count_visible"], 0);
    assert_eq!(round["file_count"], 1);
    assert_eq!(round["viewed_count"], 1);
    assert_eq!(round["info"]["number"], 1);
    assert!(round["info"]["verdict"].is_null());
    assert!(round["info"]["snapshot_digest"].is_string());
    let file = round["files"][0].as_object().unwrap();
    assert_eq!(file["path"], "change.txt");
    assert_eq!(file["change"], "modified");
    assert_eq!(file["viewed"], true);
    assert!(file.contains_key("previous_path"));
    assert!(file.contains_key("notice"));
    assert!(!file.contains_key("before"));
    assert!(!file.contains_key("after"));
    assert!(!file.contains_key("patch"));
    assert!(
        !round["attention"]
            .as_array()
            .unwrap()
            .iter()
            .any(|signal| signal["code"] == "no_reviewer_notes")
    );

    // Feedback must also withhold undecided comments.
    let feedback_undecided = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":4,"method":"tools/call",
            "params":{"name":"review.feedback","arguments":{
                "review_id":review_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    assert!(
        !feedback_undecided
            .to_string()
            .contains("PRIVATE_UNDECIDED_COMMENT_999")
    );
    assert_eq!(
        feedback_undecided["result"]["structuredContent"]["comments"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Once the reviewer requests changes, visible count updates and feedback reveals the comment,
    // while review.status still omits file blobs and raw comments.
    store
        .set_verdict(review_id, 1, Verdict::ChangesRequested, None)
        .unwrap();
    let status_decided = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"review.status","arguments":{
                "review_id":review_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    assert_eq!(
        status_decided["result"]["structuredContent"]["review"]["status"],
        "changes_requested"
    );
    assert_eq!(
        status_decided["result"]["structuredContent"]["round"]["comment_count_visible"],
        1
    );
    assert!(
        status_decided["result"]["structuredContent"]["round"]
            .get("comments")
            .is_none()
    );
    assert!(
        !status_decided
            .to_string()
            .contains("secret-before-marker-111")
    );
    assert!(
        !status_decided
            .to_string()
            .contains("secret-after-marker-222")
    );

    let feedback_decided = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":6,"method":"tools/call",
            "params":{"name":"review.feedback","arguments":{
                "review_id":review_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    assert_eq!(
        feedback_decided["result"]["structuredContent"]["comments"][0]["body"],
        "PRIVATE_UNDECIDED_COMMENT_999"
    );

    // Resubmitting over an undecided round (round 2 gets private comment, then round 3 approved)
    // must never leak the undecided round's private comments via status or feedback.
    repo.write("change.txt", "round-two-content\n");
    call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":7,"method":"tools/call",
            "params":{"name":"review.resubmit","arguments":{
                "review_id":review_id,"repo_root":repo.0,"summary":"Round 2",
                "expected_round":1,"idempotency_key":"resubmit-r2"
            }}
        })],
    );
    store
        .add_comment(
            review_id,
            2,
            &NewComment {
                path: None,
                line: None,
                end_line: None,
                body: "NEVER_DECIDED_ROUND2_SECRET",
            },
        )
        .unwrap();
    repo.write("change.txt", "round-three-content\n");
    call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":8,"method":"tools/call",
            "params":{"name":"review.resubmit","arguments":{
                "review_id":review_id,"repo_root":repo.0,"summary":"Round 3",
                "expected_round":2,"idempotency_key":"resubmit-r3"
            }}
        })],
    );
    store
        .set_verdict(review_id, 3, Verdict::Approved, None)
        .unwrap();

    let status_r2 = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call",
            "params":{"name":"review.status","arguments":{
                "review_id":review_id,"repo_root":repo.0,"round":2
            }}
        })],
    )[0]
    .clone();
    assert_eq!(
        status_r2["result"]["structuredContent"]["round"]["comment_count_visible"],
        0
    );
    assert!(
        !status_r2
            .to_string()
            .contains("NEVER_DECIDED_ROUND2_SECRET")
    );

    let feedback_r2 = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":10,"method":"tools/call",
            "params":{"name":"review.feedback","arguments":{
                "review_id":review_id,"repo_root":repo.0,"round":2
            }}
        })],
    )[0]
    .clone();
    assert!(
        !feedback_r2
            .to_string()
            .contains("NEVER_DECIDED_ROUND2_SECRET")
    );
    assert_eq!(
        feedback_r2["result"]["structuredContent"]["comments"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Closing a review with private undecided comments keeps them private.
    let closed_submit = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":11,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"Close while undecided","repo_root":repo.0,"idempotency_key":"submit-close"
            }}
        })],
    )[0]
    .clone();
    let closed_id = closed_submit["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();
    store
        .add_comment(
            closed_id,
            1,
            &NewComment {
                path: None,
                line: None,
                end_line: None,
                body: "CLOSED_PRIVATE_SECRET",
            },
        )
        .unwrap();
    store.close(closed_id).unwrap();
    let status_closed = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":12,"method":"tools/call",
            "params":{"name":"review.status","arguments":{
                "review_id":closed_id,"repo_root":repo.0
            }}
        })],
    )[0]
    .clone();
    assert_eq!(
        status_closed["result"]["structuredContent"]["review"]["status"],
        "closed"
    );
    assert_eq!(
        status_closed["result"]["structuredContent"]["round"]["comment_count_visible"],
        0
    );
    assert!(!status_closed.to_string().contains("CLOSED_PRIVATE_SECRET"));

    let _ = fs::remove_file(database);
}

#[test]
fn submit_and_resubmit_record_claude_session_from_env() {
    let repo = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "round one\n");
    let database = std::env::temp_dir().join(format!(
        "review-desk-mcp-session-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let run_mcp = |session: &str, request: Value| -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_review-desk"))
            .args(["mcp", "--repo-root"])
            .arg(&repo.0)
            .arg("--db")
            .arg(&database)
            .env("REVIEW_DESK_SESSION", session)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "review-desk mcp failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str(stdout.trim()).unwrap()
    };

    let submit = run_mcp(
        "mcp-session-alpha",
        json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"Session submit","repo_root":repo.0,"idempotency_key":"session-submit-1"
            }}
        }),
    );
    let review_id = submit["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();

    let store = Store::open(&database).unwrap();
    let waiting_alpha = store.waiting_on_session("mcp-session-alpha").unwrap();
    assert_eq!(waiting_alpha.len(), 1);
    assert_eq!(waiting_alpha[0].0.id, review_id);
    assert_eq!(waiting_alpha[0].1, 1);

    repo.write("change.txt", "round two\n");
    let resubmit = run_mcp(
        "mcp-session-beta",
        json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"review.resubmit","arguments":{
                "review_id":review_id,"repo_root":repo.0,"summary":"Addressed review",
                "expected_round":1,"idempotency_key":"session-resubmit-1"
            }}
        }),
    );
    assert_eq!(resubmit["result"]["structuredContent"]["round"], 2);

    assert!(
        store
            .waiting_on_session("mcp-session-alpha")
            .unwrap()
            .is_empty(),
        "resubmission by a new session should transfer ownership"
    );
    let waiting_beta = store.waiting_on_session("mcp-session-beta").unwrap();
    assert_eq!(waiting_beta.len(), 1);
    assert_eq!(waiting_beta[0].0.id, review_id);
    assert_eq!(waiting_beta[0].1, 2);

    let _ = fs::remove_file(database);
}

#[test]
fn protocol_handles_meta_ping_blank_lines_ids_parse_errors_and_oversized_lines() {
    let repo = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "changed\n");
    let (mut server, database) = server(&repo, "protocol");

    // Seed a review so tools/call with _meta can succeed.
    let submitted = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"Protocol test","repo_root":repo.0,"idempotency_key":"proto-submit"
            }}
        })],
    )[0]
    .clone();
    let review_id = submitted["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();

    let oversized = format!("{{\"pad\":\"{}\"}}", "a".repeat(1 << 20));
    let wire = [
        "".to_owned(),
        "   \t  ".to_owned(),
        json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}},
            "_meta":{"progressToken":1}
        })
        .to_string(),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}).to_string(),
        json!({"jsonrpc":"2.0","id":"ping-1","method":"ping","_meta":{"progressToken":"p"}}).to_string(),
        json!({"jsonrpc":"2.0","id":null,"method":"ping"}).to_string(),
        json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"review.status","arguments":{"review_id":review_id,"repo_root":repo.0},"_meta":{"progressToken":"tok"}}
        })
        .to_string(),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"unknown.tool"}}).to_string(),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"review.status"}}).to_string(),
        "{broken json".to_owned(),
        json!({"jsonrpc":"2.0","id":77}).to_string(),
        json!({"jsonrpc":"2.0","id":{},"method":"ping"}).to_string(),
        oversized,
        json!({"jsonrpc":"2.0","id":99,"method":"ping"}).to_string(),
    ]
    .join("\n")
        + "\n";

    let mut output = Vec::new();
    server.serve(Cursor::new(wire), &mut output).unwrap();
    let responses: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    // Expected 11 responses:
    // initialize(1), ping("ping-1"), ping(null), status(2), unknown.tool(3), status-missing-args(4),
    // parse-error(null), invalid-request(77), invalid-id(null), oversized(null), ping(99).
    // Blank lines and notifications produce zero responses.
    assert_eq!(responses.len(), 11, "unexpected responses: {responses:#?}");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "review-desk");

    assert_eq!(responses[1]["id"], "ping-1");
    assert_eq!(responses[1]["result"], json!({}));

    assert_eq!(responses[2]["id"], Value::Null);
    assert_eq!(responses[2]["result"], json!({}));

    assert_eq!(responses[3]["id"], 2);
    assert_eq!(
        responses[3]["result"]["structuredContent"]["review"]["id"],
        review_id
    );

    assert_eq!(responses[4]["id"], 3);
    assert_eq!(responses[4]["error"]["code"], -32602);
    assert!(
        responses[4]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Unknown MCP tool")
    );

    assert_eq!(responses[5]["id"], 4);
    assert_eq!(responses[5]["error"]["code"], -32602);
    assert!(
        responses[5]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Invalid review.status arguments")
    );

    assert_eq!(responses[6]["id"], Value::Null);
    assert_eq!(responses[6]["error"]["code"], -32700);

    assert_eq!(responses[7]["id"], 77);
    assert_eq!(responses[7]["error"]["code"], -32600);

    assert_eq!(responses[8]["id"], Value::Null);
    assert_eq!(responses[8]["error"]["code"], -32600);

    assert_eq!(responses[9]["id"], Value::Null);
    assert_eq!(responses[9]["error"]["code"], -32600);
    assert!(
        responses[9]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("exceeds 1 MiB")
    );

    assert_eq!(responses[10]["id"], 99);
    assert_eq!(responses[10]["result"], json!({}));

    // Unbounded newline-free stream must exit cleanly without OOM or hanging.
    let mut flood_out = Vec::new();
    server
        .serve(BufReader::new(std::io::repeat(b'x')), &mut flood_out)
        .unwrap();
    let flood_responses: Vec<Value> = String::from_utf8(flood_out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(flood_responses.len(), 1);
    assert_eq!(flood_responses[0]["error"]["code"], -32600);
    assert!(
        flood_responses[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("exceeds 1 MiB")
    );

    let _ = fs::remove_file(database);
}

#[test]
fn cross_repo_tools_do_not_reveal_review_existence() {
    let repo1 = Repository::new();
    let repo2 = Repository::new();
    let repo3 = Repository::new();
    for repo in [&repo1, &repo2, &repo3] {
        repo.write("file.txt", "base\n");
        repo.commit();
        repo.write("file.txt", "changed\n");
    }
    let database = std::env::temp_dir().join(format!(
        "review-desk-mcp-oracle-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut server = Server::new(Config {
        database: database.clone(),
        allowed_roots: vec![repo1.0.clone(), repo2.0.clone()],
        timeout: Duration::from_secs(30),
    })
    .unwrap();

    // Create one review in repo1 (allowed) and one in repo3 (not allowed on this server).
    let submit = call(
        &mut server,
        &[json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"review.submit","arguments":{
                "title":"Repo 1 review","repo_root":repo1.0,"idempotency_key":"r1-submit"
            }}
        })],
    )[0]
    .clone();
    let id_repo1 = submit["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();

    let mut store = Store::open(&database).unwrap();
    let base3 = snapshot::resolve_base(&repo3.0, None).unwrap();
    let snap3 = snapshot::capture(&repo3.0, &base3).unwrap();
    let id_repo3 = store
        .create_review(
            &NewReview {
                title: "Repo 3 review",
                request: None,
                look_for: &[],
                agent: None,
                summary: None,
                session: None,
            },
            &snap3,
        )
        .unwrap();
    let missing_id = id_repo3 + 100;

    let normalize = |response: &Value, id: i64| -> String {
        assert_eq!(response["result"]["isError"], true);
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            !text.contains("belongs to"),
            "leaked cross-repo ownership: {text}"
        );
        assert!(
            !text.contains("does not exist"),
            "leaked nonexistent distinction: {text}"
        );
        text.replace(&format!("#{id}"), "#<ID>")
    };

    for (idx, tool_name) in [
        "review.status",
        "review.feedback",
        "review.resubmit",
        "review.evidence",
    ]
    .iter()
    .enumerate()
    {
        let make_req = |review_id: i64, suffix: &str| -> Value {
            let arguments = match *tool_name {
                "review.status" | "review.feedback" => json!({
                    "review_id": review_id, "repo_root": repo2.0
                }),
                "review.resubmit" => json!({
                    "review_id": review_id, "repo_root": repo2.0,
                    "summary": "probe", "expected_round": 1,
                    "idempotency_key": format!("oracle-resubmit-{idx}-{suffix}")
                }),
                "review.evidence" => json!({
                    "review_id": review_id, "repo_root": repo2.0,
                    "round": 1, "digest": "sha256:probe", "provider": "cargo",
                    "check": "cargo test", "result": "passed",
                    "started_at": 1, "finished_at": 2, "provenance": "agent_reported",
                    "idempotency_key": format!("oracle-evidence-{idx}-{suffix}")
                }),
                _ => unreachable!(),
            };
            json!({
                "jsonrpc": "2.0", "id": 100 + idx, "method": "tools/call",
                "params": {"name": tool_name, "arguments": arguments}
            })
        };

        let resp_repo1 = call(&mut server, &[make_req(id_repo1, "r1")])[0].clone();
        let resp_repo3 = call(&mut server, &[make_req(id_repo3, "r3")])[0].clone();
        let resp_missing = call(&mut server, &[make_req(missing_id, "missing")])[0].clone();

        let msg_repo1 = normalize(&resp_repo1, id_repo1);
        let msg_repo3 = normalize(&resp_repo3, id_repo3);
        let msg_missing = normalize(&resp_missing, missing_id);
        assert_eq!(
            msg_repo1, msg_missing,
            "oracle leak in {tool_name} for other allowed repo"
        );
        assert_eq!(
            msg_repo3, msg_missing,
            "oracle leak in {tool_name} for disallowed repo"
        );
    }

    let _ = fs::remove_file(database);
}

#[test]
fn idempotency_keys_are_scoped_per_tool_and_evidence_checks_deadline_before_write() {
    let repo = Repository::new();
    repo.write("change.txt", "base\n");
    repo.commit();
    repo.write("change.txt", "round 1\n");
    let (mut server, database) = server(&repo, "scope");

    let shared_key = "shared-key-1";
    let submit_req = json!({
        "jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"review.submit","arguments":{
            "title":"Scoped keys","repo_root":repo.0,"idempotency_key":shared_key
        }}
    });
    let submit_resp = call(&mut server, std::slice::from_ref(&submit_req))[0].clone();
    let review_id = submit_resp["result"]["structuredContent"]["review_id"]
        .as_i64()
        .unwrap();
    let digest = submit_resp["result"]["structuredContent"]["snapshot_digest"]
        .as_str()
        .unwrap()
        .to_owned();

    // Reusing the exact same idempotency_key for review.evidence must not collide with review.submit.
    let evidence_req = json!({
        "jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"review.evidence","arguments":{
            "review_id":review_id,"repo_root":repo.0,"round":1,"digest":digest,
            "provider":"cargo","check":"cargo test","result":"passed",
            "started_at":10,"finished_at":20,"provenance":"agent_reported",
            "idempotency_key":shared_key
        }}
    });
    let evidence_resp = call(&mut server, std::slice::from_ref(&evidence_req))[0].clone();
    assert_eq!(
        evidence_resp["result"]["structuredContent"]["verified"],
        false
    );
    let evidence_id = evidence_resp["result"]["structuredContent"]["evidence_id"]
        .as_i64()
        .unwrap();

    // Reusing the exact same idempotency_key for review.resubmit must not collide either.
    repo.write("change.txt", "round 2\n");
    let resubmit_req = json!({
        "jsonrpc":"2.0","id":3,"method":"tools/call",
        "params":{"name":"review.resubmit","arguments":{
            "review_id":review_id,"repo_root":repo.0,"summary":"Round 2",
            "expected_round":1,"idempotency_key":shared_key
        }}
    });
    let resubmit_resp = call(&mut server, std::slice::from_ref(&resubmit_req))[0].clone();
    assert_eq!(resubmit_resp["result"]["structuredContent"]["round"], 2);

    // Replaying all three returns their cached outputs without creating duplicates.
    let replays = call(&mut server, &[submit_req, evidence_req, resubmit_req]);
    assert_eq!(
        replays[0]["result"]["structuredContent"]["review_id"],
        review_id
    );
    assert_eq!(
        replays[1]["result"]["structuredContent"]["evidence_id"],
        evidence_id
    );
    assert_eq!(replays[2]["result"]["structuredContent"]["round"], 2);

    // Zero-timeout evidence call fails before writing to SQLite.
    let mut expired_server = Server::new(Config {
        database: database.clone(),
        allowed_roots: vec![repo.0.clone()],
        timeout: Duration::ZERO,
    })
    .unwrap();
    let timed_out = call(
        &mut expired_server,
        &[json!({
            "jsonrpc":"2.0","id":4,"method":"tools/call",
            "params":{"name":"review.evidence","arguments":{
                "review_id":review_id,"repo_root":repo.0,"round":1,"digest":digest,
                "provider":"cargo","check":"cargo clippy","result":"passed",
                "started_at":30,"finished_at":40,"provenance":"agent_reported",
                "idempotency_key":"expired-evidence"
            }}
        })],
    )[0]
    .clone();
    assert_eq!(timed_out["result"]["isError"], true);
    assert!(
        timed_out["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("timeout")
    );

    let store = Store::open(&database).unwrap();
    assert_eq!(store.round(review_id, Some(1)).unwrap().evidence.len(), 1);
    assert_eq!(store.review(review_id).unwrap().rounds.len(), 2);

    let _ = fs::remove_file(database);
}
