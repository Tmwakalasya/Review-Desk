mod common;
use common::Repository;
use review_desk::{bridge, store::Store};
use serde_json::{Value, json};

#[test]
fn tutorial_completes_the_real_comment_revision_and_approval_loop() {
    let repo = Repository::new();
    let dir = repo.0.join("review-desk-tutorial-test");
    std::fs::create_dir(&dir).unwrap();
    let db = dir.join("tutorial.db");
    let call = |request: Value| -> Value {
        let response: Value =
            serde_json::from_str(&bridge::handle(&db, &request.to_string())).unwrap();
        assert!(response.get("error").is_none(), "{response}");
        response["ok"].clone()
    };
    let id = call(json!({"op":"tutorial_start"}))["id"].as_i64().unwrap();
    let round1 = call(json!({"op":"round", "id":id, "number":1}));
    let digest = round1["info"]["snapshot_digest"].as_str().unwrap();
    assert_eq!(digest.len(), 64);
    assert!(
        digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert!(round1["current_snapshot_digest"].is_null());
    let attention = round1["attention"].as_array().unwrap();
    assert!(
        !attention.iter().any(|signal| {
            matches!(
                signal["code"].as_str(),
                Some("snapshot_unavailable" | "snapshot_changed")
            )
        }),
        "tutorial should not report snapshot_unavailable/snapshot_changed: {attention:?}"
    );
    let error = bridge::handle(&db, &json!({"op":"tutorial_advance", "id":id}).to_string());
    assert!(error.contains("request changes"));
    call(
        json!({"op":"comment", "id":id, "round":1, "path":"src/pagination.js", "line":2, "side":"new", "body":"Page 1 should start at item 0."}),
    );
    call(json!({"op":"verdict", "id":id, "round":1, "verdict":"changes_requested"}));
    assert_eq!(call(json!({"op":"tutorial_advance", "id":id}))["round"], 2);
    let diff = call(json!({"op":"interdiff", "id":id, "number":2}));
    assert!(
        diff["files"][0]["patch"]
            .as_str()
            .unwrap()
            .contains("+  const start = (page - 1) * pageSize;")
    );
    call(json!({"op":"verdict", "id":id, "round":2, "verdict":"approved"}));
    assert_eq!(call(json!({"op":"review", "id":id}))["status"], "approved");
    assert!(Store::open(&db).unwrap().review(id).unwrap().rounds.len() == 2);
}

#[test]
fn tutorial_refuses_a_regular_database_before_creating_it() {
    let repo = Repository::new();
    let db = repo.0.join("reviews.db");
    let response = bridge::handle(&db, "{\"op\":\"tutorial_start\"}");
    assert!(response.contains("temporary"), "{response}");
    assert!(!db.exists());
}
