mod common;

use common::Repository;
use review_desk::web_server::{Config, RunningServer};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;

struct RawResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl RawResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("response body should be valid JSON")
    }
}

fn send_http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> RawResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to local server");
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    let has_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
    if !has_host {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    if !body.is_empty() {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    req.push_str(body);
    stream.write_all(req.as_bytes()).expect("write request");
    stream.flush().expect("flush request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body_part) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response should have header/body separator");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status code");
    let parsed_headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect();
    RawResponse {
        status,
        headers: parsed_headers,
        body: body_part.to_owned(),
    }
}

#[test]
fn local_server_enforces_token_cookie_host_and_origin_guards() {
    let repo = Repository::new_named("web-sec");
    let db = repo.0.join(".reviews.db");
    let mut server = RunningServer::start(Config {
        db,
        port: 0,
        default_repo: None,
        default_base: None,
        initial_review_id: None,
    })
    .expect("start server");

    let port = server.port();
    assert!(port > 0);
    assert_eq!(server.token().len(), 64);

    // 1. Unauthenticated requests fail closed with 401.
    let unauth_index = send_http(port, "GET", "/", &[], "");
    assert_eq!(unauth_index.status, 401);
    let unauth_api = send_http(port, "POST", "/api/list_reviews", &[], r#"{"all":true}"#);
    assert_eq!(unauth_api.status, 401);

    // 2. Wrong token is rejected with 401.
    let bad_token = send_http(
        port,
        "POST",
        "/api/list_reviews",
        &[("X-Review-Desk-Token", "deadbeef")],
        r#"{"all":true}"#,
    );
    assert_eq!(bad_token.status, 401);

    // 3. DNS rebinding Host header is rejected with 403 even with valid token.
    let bad_host = send_http(
        port,
        "POST",
        "/api/list_reviews",
        &[
            ("Host", "evil.example.com:8080"),
            ("X-Review-Desk-Token", server.token()),
        ],
        r#"{"all":true}"#,
    );
    assert_eq!(bad_host.status, 403);

    // 4. Cross-origin Origin header is rejected with 403.
    let bad_origin = send_http(
        port,
        "POST",
        "/api/list_reviews",
        &[
            ("Origin", "https://attacker.invalid"),
            ("X-Review-Desk-Token", server.token()),
        ],
        r#"{"all":true}"#,
    );
    assert_eq!(bad_origin.status, 403);

    // 5. Cross-site Sec-Fetch-Site header is rejected with 403.
    let cross_site = send_http(
        port,
        "POST",
        "/api/list_reviews",
        &[
            ("Sec-Fetch-Site", "cross-site"),
            ("X-Review-Desk-Token", server.token()),
        ],
        r#"{"all":true}"#,
    );
    assert_eq!(cross_site.status, 403);

    // 6. Auth bootstrap sets HttpOnly SameSite=Strict cookie and redirects to /.
    let auth_resp = send_http(
        port,
        "GET",
        &format!("/auth?token={}", server.token()),
        &[],
        "",
    );
    assert_eq!(auth_resp.status, 303);
    assert_eq!(auth_resp.header("location"), Some("/"));
    let cookie = auth_resp
        .header("set-cookie")
        .expect("Set-Cookie header should be present");
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Strict"));
    let cookie_pair = cookie.split(';').next().unwrap();

    // 7. Cookie authenticates embedded HTML, CSS, and JS assets with security headers.
    for (asset, content_type, needle) in [
        ("/", "text/html", "Review Desk"),
        ("/style.css", "text/css", "--accent"),
        ("/main.js", "text/javascript", "invokeRaw"),
        ("/transform.js", "text/javascript", "computeIntralineDiff"),
    ] {
        let resp = send_http(port, "GET", asset, &[("Cookie", cookie_pair)], "");
        assert_eq!(resp.status, 200, "expected 200 for {asset}");
        assert!(
            resp.header("content-type")
                .unwrap_or("")
                .starts_with(content_type),
            "content-type mismatch for {asset}"
        );
        assert_eq!(resp.header("x-frame-options"), Some("DENY"));
        assert_eq!(resp.header("x-content-type-options"), Some("nosniff"));
        assert!(resp.body.contains(needle), "{asset} missing {needle}");
    }

    // 7b. Bundled offline Geist & Geist Mono WOFF2 fonts serve with font/woff2 and immutable caching.
    for font_path in [
        "/fonts/geist-variable.woff2",
        "/fonts/geist-mono-variable.woff2",
    ] {
        let resp = send_http(port, "GET", font_path, &[("Cookie", cookie_pair)], "");
        assert_eq!(resp.status, 200, "expected 200 for {font_path}");
        assert_eq!(resp.header("content-type"), Some("font/woff2"));
        assert_eq!(
            resp.header("cache-control"),
            Some("public, max-age=31536000, immutable")
        );
        assert!(
            resp.body.starts_with("wOF2"),
            "{font_path} should start with WOFF2 magic header"
        );
    }

    // 8. Same-origin POST with cookie succeeds.
    let ok_origin = format!("http://127.0.0.1:{port}");
    let list_resp = send_http(
        port,
        "POST",
        "/api/list_reviews",
        &[("Cookie", cookie_pair), ("Origin", &ok_origin)],
        r#"{"all":true}"#,
    );
    assert_eq!(list_resp.status, 200);
    assert_eq!(list_resp.json()["ok"], json!([]));

    // 9. Unknown API command returns 404.
    let unknown = send_http(
        port,
        "POST",
        "/api/does_not_exist",
        &[("X-Review-Desk-Token", server.token())],
        "{}",
    );
    assert_eq!(unknown.status, 404);

    server.shutdown();
}

#[test]
fn local_server_supports_instant_folder_capture_review_flow_and_tutorial() {
    let repo = Repository::new_named("web-flow");
    repo.write("app.ts", "export const limit = 10;\n");
    repo.commit();

    // Make an uncommitted working-tree change without CLAUDE.md or agent submit.
    repo.write(
        "app.ts",
        "export const limit = 25;\nexport const name = 'desk';\n",
    );

    let db_holder = Repository::new_named("web-flow-db");
    let db = db_holder.0.join("reviews.db");
    let mut server = RunningServer::start(Config {
        db,
        port: 0,
        default_repo: Some(repo.0.clone()),
        default_base: None,
        initial_review_id: None,
    })
    .expect("start server");

    let port = server.port();
    let token = server.token().to_owned();
    let api = |cmd: &str, body: Value| -> RawResponse {
        send_http(
            port,
            "POST",
            &format!("/api/{cmd}"),
            &[
                ("X-Review-Desk-Token", &token),
                ("Content-Type", "application/json"),
            ],
            &body.to_string(),
        )
    };

    // 1. ui_context returns detected repo path.
    let ctx = api("ui_context", json!({}));
    assert_eq!(ctx.status, 200);
    assert_eq!(ctx.json()["ok"]["mode"], "browser");
    assert_eq!(
        ctx.json()["ok"]["default_repo"],
        repo.0.display().to_string()
    );

    // 2. Zero-config instant folder capture creates a review directly from working tree.
    let captured = api(
        "capture_folder",
        json!({ "path": repo.0.display().to_string(), "title": "Instant local review" }),
    );
    assert_eq!(
        captured.status, 200,
        "capture_folder failed: {}",
        captured.body
    );
    let review_id = captured.json()["ok"]["id"].as_i64().unwrap();
    assert_eq!(captured.json()["ok"]["files"], 1);

    // 3. Load review, round, add range comment, mark viewed, export JSON, and request changes.
    let loaded = api("load_review", json!({ "id": review_id }));
    assert_eq!(loaded.status, 200);
    assert_eq!(loaded.json()["ok"]["title"], "Instant local review");

    let commented = api(
        "add_comment",
        json!({
            "id": review_id,
            "round": 1,
            "path": "app.ts",
            "line": 1,
            "end_line": 2,
            "side": "new",
            "body": "Looks clean, consider making limit configurable."
        }),
    );
    assert_eq!(commented.status, 200);

    let viewed = api(
        "set_viewed",
        json!({ "id": review_id, "round": 1, "path": "app.ts", "viewed": true }),
    );
    assert_eq!(viewed.status, 200);

    let exported = api("export_review", json!({ "id": review_id }));
    assert_eq!(exported.status, 200);
    assert_eq!(exported.json()["ok"]["review"]["id"], review_id);

    let verdict = api(
        "set_verdict",
        json!({ "id": review_id, "round": 1, "verdict": "changes_requested" }),
    );
    assert_eq!(verdict.status, 200);

    let after_verdict = api("load_review", json!({ "id": review_id }));
    assert_eq!(after_verdict.json()["ok"]["status"], "changes_requested");

    // 4. Isolated tutorial lifecycle works over browser API without touching main DB.
    let tut_start = api("tutorial_start", json!({}));
    assert_eq!(tut_start.status, 200);
    let tut_id = tut_start.json()["ok"]["id"].as_i64().unwrap();
    let tut_review = api("load_review", json!({ "id": tut_id, "tutorial": true }));
    assert_eq!(tut_review.status, 200);
    assert_eq!(tut_review.json()["ok"]["title"], "Paginate a list");

    let tut_end = api("tutorial_end", json!({}));
    assert_eq!(tut_end.status, 200);

    // 5. Delete review removes it from main DB.
    let deleted = api("delete_review", json!({ "id": review_id }));
    assert_eq!(deleted.status, 200);
    assert_eq!(deleted.json()["ok"]["remaining_reviews"], 0);

    server.shutdown();
}

#[test]
fn local_server_revision_endpoint_tracks_changes_for_poll_gating() {
    let repo = Repository::new_named("web-revision");
    repo.write("app.ts", "export const limit = 10;\n");
    repo.commit();
    repo.write("app.ts", "export const limit = 25;\n");

    let db_holder = Repository::new_named("web-revision-db");
    let db = db_holder.0.join("reviews.db");
    let mut server = RunningServer::start(Config {
        db,
        port: 0,
        default_repo: Some(repo.0.clone()),
        default_base: None,
        initial_review_id: None,
    })
    .expect("start server");

    let port = server.port();
    let token = server.token().to_owned();
    let api = |cmd: &str, body: Value| -> RawResponse {
        send_http(
            port,
            "POST",
            &format!("/api/{cmd}"),
            &[
                ("X-Review-Desk-Token", &token),
                ("Content-Type", "application/json"),
            ],
            &body.to_string(),
        )
    };
    let revision = || -> String {
        let resp = api("revision", json!({}));
        assert_eq!(resp.status, 200, "revision failed: {}", resp.body);
        assert!(
            resp.body.len() < 256,
            "revision payload should stay small: {}",
            resp.body
        );
        resp.json()["ok"]["revision"]
            .as_str()
            .expect("revision should be a string")
            .to_owned()
    };

    let initial = revision();
    assert_eq!(api("list_reviews", json!({ "all": true })).status, 200);
    assert_eq!(revision(), initial);

    let captured = api(
        "capture_folder",
        json!({ "path": repo.0.display().to_string() }),
    );
    assert_eq!(
        captured.status, 200,
        "capture_folder failed: {}",
        captured.body
    );
    let review_id = captured.json()["ok"]["id"].as_i64().unwrap();
    let after_capture = revision();
    assert_ne!(after_capture, initial);

    // Read-only detail loads, including live snapshot checks, do not move the token.
    assert_eq!(api("load_review", json!({ "id": review_id })).status, 200);
    assert_eq!(api("load_round", json!({ "id": review_id })).status, 200);
    assert_eq!(revision(), after_capture);

    // Human edits move the token so the next poll reloads the UI.
    assert_eq!(
        api(
            "set_viewed",
            json!({ "id": review_id, "round": 1, "path": "app.ts", "viewed": true }),
        )
        .status,
        200
    );
    let after_viewed = revision();
    assert_ne!(after_viewed, after_capture);
    assert_eq!(
        api(
            "add_comment",
            json!({
                "id": review_id,
                "round": 1,
                "path": "app.ts",
                "line": 1,
                "side": "new",
                "body": "note",
            }),
        )
        .status,
        200
    );
    assert_ne!(revision(), after_viewed);

    // Tutorial mode resolves its own isolated database for revision polling.
    assert_eq!(api("tutorial_start", json!({})).status, 200);
    let tutorial_revision = api("revision", json!({ "tutorial": true }));
    assert_eq!(tutorial_revision.status, 200);
    assert!(tutorial_revision.json()["ok"]["revision"].is_string());
    assert_eq!(api("tutorial_end", json!({})).status, 200);

    server.shutdown();
}

#[test]
fn local_server_redirects_auth_to_initial_review_hash_and_query_override() {
    let repo = Repository::new_named("web-initial-select");
    let db = repo.0.join(".reviews.db");
    let mut server = RunningServer::start(Config {
        db,
        port: 0,
        default_repo: Some(repo.0.clone()),
        default_base: None,
        initial_review_id: Some(7),
    })
    .expect("start server");

    let port = server.port();
    let auth_default = send_http(
        port,
        "GET",
        &format!("/auth?token={}", server.token()),
        &[],
        "",
    );
    assert_eq!(auth_default.status, 303);
    assert_eq!(auth_default.header("location"), Some("/#review=7"));

    let auth_override = send_http(
        port,
        "GET",
        &format!("/auth?token={}&review=42", server.token()),
        &[],
        "",
    );
    assert_eq!(auth_override.status, 303);
    assert_eq!(auth_override.header("location"), Some("/#review=42"));

    let ctx = send_http(
        port,
        "POST",
        "/api/ui_context",
        &[("X-Review-Desk-Token", server.token())],
        "{}",
    );
    assert_eq!(ctx.status, 200);
    assert_eq!(ctx.json()["ok"]["initial_review_id"], json!(7));

    server.shutdown();
}
