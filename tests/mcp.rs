mod common;

use common::Repository;
use review_desk::mcp::{Config, Server};
use serde_json::{Value, json};
use std::fs;
use std::io::Cursor;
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
