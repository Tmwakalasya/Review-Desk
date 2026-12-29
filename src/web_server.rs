//! Zero-install local browser server (`review-desk ui`).
//!
//! Uses only the Rust standard library (`std::net::TcpListener`) and embeds the
//! compiled `web/dist/` assets directly into the binary so `review-desk ui`
//! works from any directory on macOS, Linux, Windows, WSL, or SSH.
//!
//! Security model:
//! - Strictly binds to `127.0.0.1:<port>`.
//! - Generates a 256-bit cryptographically random per-session token.
//! - Authenticates via `/auth?token=<token>` (sets an `HttpOnly; SameSite=Strict`
//!   cookie and redirects to `/`), or via `X-Review-Desk-Token` header on `/api/*`.
//! - Rejects DNS rebinding / unexpected `Host` headers and cross-origin `POST`
//!   requests with `403 Forbidden`.
//! - Dispatches all data operations through `crate::bridge`, preserving all
//!   Review Desk store and human-only verdict invariants.

use crate::{Result, bridge};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const INDEX_HTML: &str = include_str!("../web/dist/index.html");
const STYLE_CSS: &str = include_str!("../web/dist/style.css");
const MAIN_JS: &str = include_str!("../web/dist/main.js");
const TRANSFORM_JS: &str = include_str!("../web/dist/transform.js");
const GEIST_WOFF2: &[u8] = include_bytes!("../web/dist/fonts/geist-variable.woff2");
const GEIST_MONO_WOFF2: &[u8] = include_bytes!("../web/dist/fonts/geist-mono-variable.woff2");

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const SESSION_COOKIE_NAME: &str = "rd_session";

static TUTORIAL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct Config {
    pub db: PathBuf,
    pub port: u16,
    pub default_repo: Option<PathBuf>,
    pub default_base: Option<String>,
    pub initial_review_id: Option<i64>,
}

struct TutorialState {
    db: Mutex<Option<PathBuf>>,
}

impl TutorialState {
    fn new() -> Self {
        Self {
            db: Mutex::new(None),
        }
    }

    fn active_db(&self) -> std::result::Result<PathBuf, String> {
        self.db
            .lock()
            .map_err(|_| "Tutorial state is unavailable.".to_owned())?
            .clone()
            .ok_or_else(|| "No tutorial is active.".to_owned())
    }

    fn replace(&self, db: PathBuf) -> std::result::Result<Option<PathBuf>, String> {
        let mut guard = self
            .db
            .lock()
            .map_err(|_| "Tutorial state is unavailable.".to_owned())?;
        Ok(guard.replace(db))
    }

    fn take(&self) -> std::result::Result<Option<PathBuf>, String> {
        let mut guard = self
            .db
            .lock()
            .map_err(|_| "Tutorial state is unavailable.".to_owned())?;
        Ok(guard.take())
    }
}

impl Drop for TutorialState {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.db.lock()
            && let Some(db) = guard.take()
        {
            let _ = remove_tutorial_dir(&db);
        }
    }
}

struct ServerState {
    db: PathBuf,
    port: u16,
    token: String,
    default_repo: Option<String>,
    default_base: Option<String>,
    initial_review_id: Option<i64>,
    tutorial: TutorialState,
    shutdown: AtomicBool,
}

pub struct RunningServer {
    state: Arc<ServerState>,
    addr: SocketAddr,
    join: Option<thread::JoinHandle<()>>,
}

impl RunningServer {
    pub fn start(config: Config) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", config.port))?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let token = generate_session_token()?;
        let state = Arc::new(ServerState {
            db: config.db,
            port: addr.port(),
            token,
            default_repo: config.default_repo.map(|p| p.display().to_string()),
            default_base: config.default_base,
            initial_review_id: config.initial_review_id,
            tutorial: TutorialState::new(),
            shutdown: AtomicBool::new(false),
        });
        let loop_state = Arc::clone(&state);
        let join = thread::spawn(move || accept_loop(listener, loop_state));
        Ok(Self {
            state,
            addr,
            join: Some(join),
        })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn token(&self) -> &str {
        &self.state.token
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    pub fn auth_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/auth?token={}",
            self.addr.port(),
            self.state.token
        )
    }

    pub fn shutdown(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    pub fn wait(mut self) {
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Best-effort open of `url` in the system's default browser.
pub fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn accept_loop(listener: TcpListener, state: Arc<ServerState>) {
    while !state.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if state.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let conn_state = Arc::clone(&state);
                thread::spawn(move || {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        handle_connection(stream, &conn_state);
                    }));
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct HttpResponse {
    status: u16,
    reason: &'static str,
    content_type: &'static str,
    cache_control: &'static str,
    extra_headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn text(status: u16, reason: &'static str, content_type: &'static str, body: &str) -> Self {
        Self {
            status,
            reason,
            content_type,
            cache_control: "no-store",
            extra_headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn font(bytes: &[u8]) -> Self {
        Self {
            status: 200,
            reason: "OK",
            content_type: "font/woff2",
            cache_control: "public, max-age=31536000, immutable",
            extra_headers: Vec::new(),
            body: bytes.to_vec(),
        }
    }

    fn json(status: u16, reason: &'static str, value: &Value) -> Self {
        Self {
            status,
            reason,
            content_type: "application/json; charset=utf-8",
            cache_control: "no-store",
            extra_headers: Vec::new(),
            body: value.to_string().into_bytes(),
        }
    }

    fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.push((name.into(), value.into()));
        self
    }
}

fn handle_connection(mut stream: TcpStream, state: &ServerState) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let response = match read_request(&mut stream) {
        Ok(Some(req)) => route_request(&req, state),
        Ok(None) => return,
        Err((status, reason, message)) => {
            HttpResponse::json(status, reason, &json!({ "error": message }))
        }
    };
    let _ = write_response(&mut stream, &response);
}

fn read_request(
    stream: &mut TcpStream,
) -> std::result::Result<Option<HttpRequest>, (u16, &'static str, String)> {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buffer) {
            break pos;
        }
        if buffer.len() > MAX_HEADER_BYTES {
            return Err((
                431,
                "Request Header Fields Too Large",
                "Headers too large".into(),
            ));
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buffer.is_empty() {
                    return Ok(None);
                }
                return Err((400, "Bad Request", "Incomplete HTTP request".into()));
            }
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(_) => return Ok(None),
        }
    };

    let header_text = std::str::from_utf8(&buffer[..header_end]).map_err(|_| {
        (
            400,
            "Bad Request",
            "Invalid UTF-8 in HTTP headers".to_owned(),
        )
    })?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| (400, "Bad Request", "Missing HTTP request line".to_owned()))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "Missing HTTP method".to_owned()))?
        .to_owned();
    let target = parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "Missing request target".to_owned()))?;
    let _version = parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "Missing HTTP version".to_owned()))?;

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err((400, "Bad Request", "Malformed HTTP header".into()));
        };
        let key = name.trim().to_ascii_lowercase();
        let val = value.trim().to_owned();
        if key == "cookie" {
            headers
                .entry(key)
                .and_modify(|existing| {
                    existing.push_str("; ");
                    existing.push_str(&val);
                })
                .or_insert(val);
        } else {
            headers.insert(key, val);
        }
    }

    let content_length = match headers.get("content-length") {
        Some(raw) => raw.parse::<usize>().map_err(|_| {
            (
                400,
                "Bad Request",
                "Invalid Content-Length header".to_owned(),
            )
        })?,
        None => 0,
    };
    if content_length > MAX_BODY_BYTES {
        return Err((
            413,
            "Payload Too Large",
            "Request body exceeds 4 MiB limit".into(),
        ));
    }

    let body_start = header_end + 4;
    let mut body = buffer[body_start..].to_vec();
    if body.len() > content_length {
        body.truncate(content_length);
    }
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => return Err((400, "Bad Request", "Truncated request body".into())),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => return Err((400, "Bad Request", "Failed reading request body".into())),
        }
    }

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let query = raw_query.map(parse_query).unwrap_or_default();

    Ok(Some(HttpRequest {
        method,
        path: raw_path.to_owned(),
        query,
        headers,
        body,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

fn parse_query(raw: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        };
        out.insert(k, v);
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_valid_host(host: &str, port: u16) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    lower == format!("127.0.0.1:{port}")
        || lower == format!("localhost:{port}")
        || (port == 80 && (lower == "127.0.0.1" || lower == "localhost"))
}

fn is_valid_origin(origin: &str, port: u16) -> bool {
    let lower = origin.trim().to_ascii_lowercase();
    lower == format!("http://127.0.0.1:{port}")
        || lower == format!("http://localhost:{port}")
        || (port == 80 && (lower == "http://127.0.0.1" || lower == "http://localhost"))
}

fn extract_cookie<'a>(headers: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    let header = headers.get("cookie")?;
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == name
        {
            return Some(v.trim());
        }
    }
    None
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn has_valid_auth(req: &HttpRequest, state: &ServerState) -> bool {
    if let Some(header_token) = req.headers.get("x-review-desk-token")
        && constant_time_eq(header_token.trim(), &state.token)
    {
        return true;
    }
    if let Some(cookie_token) = extract_cookie(&req.headers, SESSION_COOKIE_NAME)
        && constant_time_eq(cookie_token, &state.token)
    {
        return true;
    }
    false
}

fn route_request(req: &HttpRequest, state: &ServerState) -> HttpResponse {
    // 1. Strict Host validation (prevents DNS rebinding).
    let Some(host) = req.headers.get("host") else {
        return HttpResponse::json(
            403,
            "Forbidden",
            &json!({ "error": "Missing Host header." }),
        );
    };
    if !is_valid_host(host, state.port) {
        return HttpResponse::json(
            403,
            "Forbidden",
            &json!({ "error": "Invalid Host header; only localhost/127.0.0.1 is allowed." }),
        );
    }

    // 2. Reject cross-origin requests.
    if let Some(origin) = req.headers.get("origin")
        && !is_valid_origin(origin, state.port)
    {
        return HttpResponse::json(
            403,
            "Forbidden",
            &json!({ "error": "Cross-origin requests are forbidden." }),
        );
    }
    if let Some(fetch_site) = req.headers.get("sec-fetch-site")
        && fetch_site.eq_ignore_ascii_case("cross-site")
    {
        return HttpResponse::json(
            403,
            "Forbidden",
            &json!({ "error": "Cross-site requests are forbidden." }),
        );
    }

    // 3. Initial session cookie bootstrap via /auth?token=... or /?token=...
    if req.method == "GET"
        && (req.path == "/auth" || (req.path == "/" && req.query.contains_key("token")))
    {
        if let Some(token) = req.query.get("token")
            && constant_time_eq(token, &state.token)
        {
            let target_review = req
                .query
                .get("review")
                .and_then(|raw| raw.parse::<i64>().ok())
                .filter(|&id| id > 0)
                .or(state.initial_review_id);
            let location = match target_review {
                Some(id) => format!("/#review={id}"),
                None => "/".to_owned(),
            };
            return HttpResponse::text(
                303,
                "See Other",
                "text/plain; charset=utf-8",
                "Authenticated",
            )
            .with_header("Location", location)
            .with_header(
                "Set-Cookie",
                format!(
                    "{SESSION_COOKIE_NAME}={}; HttpOnly; SameSite=Strict; Path=/",
                    state.token
                ),
            );
        }
        return HttpResponse::text(
            401,
            "Unauthorized",
            "text/html; charset=utf-8",
            "<!doctype html><title>Review Desk — Unauthorized</title><body style='font-family:system-ui;padding:40px;background:#111116;color:#eee'><h1>Unauthorized</h1><p>Open the authenticated URL printed by <code>review-desk review</code> or <code>review-desk ui</code>.</p></body>",
        );
    }

    // 4. All other endpoints require a valid session cookie or X-Review-Desk-Token header.
    if !has_valid_auth(req, state) {
        if req.path.starts_with("/api/") {
            return HttpResponse::json(
                401,
                "Unauthorized",
                &json!({ "error": "Missing or invalid Review Desk session token." }),
            );
        }
        return HttpResponse::text(
            401,
            "Unauthorized",
            "text/html; charset=utf-8",
            "<!doctype html><title>Review Desk — Unauthorized</title><body style='font-family:system-ui;padding:40px;background:#111116;color:#eee'><h1>Unauthorized</h1><p>Open the authenticated URL printed by <code>review-desk review</code> or <code>review-desk ui</code>.</p></body>",
        );
    }

    // 5. Embedded static assets.
    if req.method == "GET" {
        return match req.path.as_str() {
            "/" | "/index.html" => {
                HttpResponse::text(200, "OK", "text/html; charset=utf-8", INDEX_HTML)
            }
            "/style.css" => HttpResponse::text(200, "OK", "text/css; charset=utf-8", STYLE_CSS),
            "/main.js" => HttpResponse::text(200, "OK", "text/javascript; charset=utf-8", MAIN_JS),
            "/transform.js" => {
                HttpResponse::text(200, "OK", "text/javascript; charset=utf-8", TRANSFORM_JS)
            }
            "/fonts/geist-variable.woff2" => HttpResponse::font(GEIST_WOFF2),
            "/fonts/geist-mono-variable.woff2" => HttpResponse::font(GEIST_MONO_WOFF2),
            "/favicon.ico" => HttpResponse::text(204, "No Content", "text/plain", ""),
            _ => HttpResponse::json(404, "Not Found", &json!({ "error": "Not found" })),
        };
    }

    // 6. JSON RPC API.
    if req.method == "POST"
        && let Some(command) = req.path.strip_prefix("/api/")
    {
        return handle_api_command(command, &req.body, state);
    }

    HttpResponse::json(
        405,
        "Method Not Allowed",
        &json!({ "error": "Method not allowed" }),
    )
}

fn handle_api_command(command: &str, body: &[u8], state: &ServerState) -> HttpResponse {
    let args: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(body) {
            Ok(Value::Null) => json!({}),
            Ok(Value::Object(map)) => Value::Object(map),
            Ok(_) => {
                return HttpResponse::json(
                    400,
                    "Bad Request",
                    &json!({ "error": "API request body must be a JSON object." }),
                );
            }
            Err(error) => {
                return HttpResponse::json(
                    400,
                    "Bad Request",
                    &json!({ "error": format!("Invalid JSON body: {error}") }),
                );
            }
        }
    };

    let result = dispatch_command(command, &args, state);
    match result {
        Ok(value) => HttpResponse::json(200, "OK", &json!({ "ok": value })),
        Err(ApiError::NotFound(msg)) => {
            HttpResponse::json(404, "Not Found", &json!({ "error": msg }))
        }
        Err(ApiError::BadRequest(msg)) => {
            HttpResponse::json(400, "Bad Request", &json!({ "error": msg }))
        }
    }
}

enum ApiError {
    NotFound(String),
    BadRequest(String),
}

fn dispatch_command(
    command: &str,
    args: &Value,
    state: &ServerState,
) -> std::result::Result<Value, ApiError> {
    let tutorial = args.get("tutorial").and_then(Value::as_bool) == Some(true);
    let resolve_db = || -> std::result::Result<PathBuf, ApiError> {
        if tutorial {
            state.tutorial.active_db().map_err(ApiError::BadRequest)
        } else {
            Ok(state.db.clone())
        }
    };

    match command {
        "ui_context" => Ok(json!({
            "mode": "browser",
            "db_path": state.db.display().to_string(),
            "default_repo": state.default_repo,
            "default_base": state.default_base,
            "initial_review_id": state.initial_review_id,
        })),
        "database_path" => Ok(json!(state.db.display().to_string())),
        "agent_guide" => call_bridge(&state.db, &json!({ "op": "guide" })),
        "revision" => {
            let db = resolve_db()?;
            call_bridge(&db, &json!({ "op": "revision" }))
        }
        "list_reviews" => {
            let db = resolve_db()?;
            let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
            call_bridge(&db, &json!({ "op": "list", "all": all }))
        }
        "load_review" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            call_bridge(&db, &json!({ "op": "review", "id": id }))
        }
        "load_round" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let number = args.get("number").and_then(Value::as_i64);
            call_bridge(&db, &json!({ "op": "round", "id": id, "number": number }))
        }
        "load_interdiff" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let number = req_i64(args, "number")?;
            call_bridge(
                &db,
                &json!({ "op": "interdiff", "id": id, "number": number }),
            )
        }
        "setup_preview" => {
            let path = req_str(args, "path")?;
            let agent = req_str(args, "agent")?;
            let requested = args
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("review-desk");
            let current_exe = std::env::current_exe().ok();
            let cmd = resolve_setup_command(
                requested,
                std::env::var_os("PATH").as_deref(),
                current_exe.as_deref(),
            );
            call_bridge(
                &state.db,
                &json!({ "op": "setup_preview", "path": path, "agent": agent, "command": cmd }),
            )
        }
        "setup_apply" => {
            let plan = args
                .get("plan")
                .ok_or_else(|| ApiError::BadRequest("Missing plan.".into()))?;
            call_bridge(&state.db, &json!({ "op": "setup_apply", "plan": plan }))
        }
        "tutorial_start" => {
            let db = create_tutorial_db().map_err(ApiError::BadRequest)?;
            let value = match call_bridge(&db, &json!({ "op": "tutorial_start" })) {
                Ok(v) => v,
                Err(error) => {
                    let _ = remove_tutorial_dir(&db);
                    return Err(error);
                }
            };
            let previous = match state.tutorial.replace(db.clone()) {
                Ok(prev) => prev,
                Err(error) => {
                    let _ = remove_tutorial_dir(&db);
                    return Err(ApiError::BadRequest(error));
                }
            };
            if let Some(old_db) = previous {
                let _ = remove_tutorial_dir(&old_db);
            }
            Ok(value)
        }
        "tutorial_advance" => {
            let db = state.tutorial.active_db().map_err(ApiError::BadRequest)?;
            let id = req_i64(args, "id")?;
            call_bridge(&db, &json!({ "op": "tutorial_advance", "id": id }))
        }
        "tutorial_end" => {
            if let Some(old_db) = state.tutorial.take().map_err(ApiError::BadRequest)? {
                let _ = remove_tutorial_dir(&old_db);
            }
            Ok(json!({}))
        }
        "close_review" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            call_bridge(&db, &json!({ "op": "close", "id": id }))
        }
        "delete_review" => {
            let id = req_i64(args, "id")?;
            call_bridge(&state.db, &json!({ "op": "delete_review", "id": id }))
        }
        "export_review" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            call_bridge(&db, &json!({ "op": "export_review", "id": id }))
        }
        "capture_folder" => {
            let path = req_str(args, "path")?;
            let base = args.get("base").and_then(Value::as_str);
            let title = args.get("title").and_then(Value::as_str);
            let review_id = args.get("review_id").and_then(Value::as_i64);
            call_bridge(
                &state.db,
                &json!({
                    "op": "capture_folder",
                    "path": path,
                    "base": base,
                    "title": title,
                    "review_id": review_id,
                }),
            )
        }
        "add_comment" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let round = req_i64(args, "round")?;
            let body = req_str(args, "body")?;
            call_bridge(
                &db,
                &json!({
                    "op": "comment",
                    "id": id,
                    "round": round,
                    "path": args.get("path"),
                    "line": args.get("line"),
                    "end_line": args.get("end_line"),
                    "side": args.get("side"),
                    "body": body,
                }),
            )
        }
        "delete_comment" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let round = req_i64(args, "round")?;
            let comment = req_i64(args, "comment")?;
            call_bridge(
                &db,
                &json!({ "op": "delete_comment", "id": id, "round": round, "comment": comment }),
            )
        }
        "set_viewed" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let round = req_i64(args, "round")?;
            let path = req_str(args, "path")?;
            let viewed = args
                .get("viewed")
                .and_then(Value::as_bool)
                .ok_or_else(|| ApiError::BadRequest("Missing viewed boolean.".into()))?;
            call_bridge(
                &db,
                &json!({ "op": "viewed", "id": id, "round": round, "path": path, "viewed": viewed }),
            )
        }
        "set_verdict" => {
            let db = resolve_db()?;
            let id = req_i64(args, "id")?;
            let round = req_i64(args, "round")?;
            let verdict = req_str(args, "verdict")?;
            let note = args.get("note").and_then(Value::as_str);
            call_bridge(
                &db,
                &json!({ "op": "verdict", "id": id, "round": round, "verdict": verdict, "note": note }),
            )
        }
        other => Err(ApiError::NotFound(format!("Unknown API command: {other}"))),
    }
}

fn req_i64(args: &Value, key: &str) -> std::result::Result<i64, ApiError> {
    args.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::BadRequest(format!("Missing integer parameter `{key}`.")))
}

fn req_str<'a>(args: &'a Value, key: &str) -> std::result::Result<&'a str, ApiError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest(format!("Missing string parameter `{key}`.")))
}

fn call_bridge(db: &Path, request: &Value) -> std::result::Result<Value, ApiError> {
    let response = bridge::handle_value(db, &request.to_string());
    if let Some(error) = response.get("error").and_then(Value::as_str) {
        return Err(ApiError::BadRequest(error.to_owned()));
    }
    match response {
        Value::Object(mut map) => map
            .remove("ok")
            .ok_or_else(|| ApiError::BadRequest("Core returned no result.".into())),
        _ => Err(ApiError::BadRequest("Core returned no result.".into())),
    }
}

fn write_response(stream: &mut TcpStream, resp: &HttpResponse) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         Cache-Control: {}\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'\r\n",
        resp.status,
        resp.reason,
        resp.content_type,
        resp.body.len(),
        resp.cache_control
    );
    for (k, v) in &resp.extra_headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&resp.body)?;
    stream.flush()
}

fn generate_session_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    fill_random_bytes(&mut bytes)?;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

#[cfg(unix)]
fn fill_random_bytes(dest: &mut [u8]) -> Result<()> {
    let mut file = fs::File::open("/dev/urandom")?;
    file.read_exact(dest)?;
    Ok(())
}

#[cfg(windows)]
fn fill_random_bytes(dest: &mut [u8]) -> Result<()> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut std::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            dest.as_mut_ptr(),
            u32::try_from(dest.len()).unwrap_or(0),
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("OS random number generator failed (NTSTATUS {status})").into());
    }
    Ok(())
}

fn create_tutorial_db() -> std::result::Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..16 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let seq = TUTORIAL_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("review-desk-tutorial-{pid}-{nanos}-{seq}"));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir.join("tutorial.db")),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "Could not create temporary tutorial directory: {error}"
                ));
            }
        }
    }
    Err("Could not allocate a unique temporary tutorial directory.".to_owned())
}

fn remove_tutorial_dir(db: &Path) -> std::result::Result<(), String> {
    let Some(parent) = db.parent() else {
        return Ok(());
    };
    let valid_name = parent
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("review-desk-tutorial-"));
    if !valid_name {
        return Ok(());
    }
    match fs::remove_dir_all(parent) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove tutorial files: {error}")),
    }
}

fn cli_binary_name() -> &'static str {
    if cfg!(windows) {
        "review-desk.exe"
    } else {
        "review-desk"
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn resolve_setup_command(
    requested: &str,
    path_env: Option<&std::ffi::OsStr>,
    current_exe: Option<&Path>,
) -> String {
    if requested != "review-desk" {
        return requested.to_owned();
    }
    let bin = cli_binary_name();
    if let Some(paths) = path_env
        && std::env::split_paths(paths).any(|dir| is_executable_file(&dir.join(bin)))
    {
        return requested.to_owned();
    }
    if let Some(exe) = current_exe
        && exe.file_name().and_then(|n| n.to_str()) == Some(bin)
        && is_executable_file(exe)
        && let Some(utf8) = exe.to_str()
    {
        return utf8.to_owned();
    }
    requested.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_setup_command_prefers_path_and_falls_back_to_cli_exe() {
        let base = std::env::temp_dir().join(format!("rd-web-resolve-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let on_path_dir = base.join("bin");
        let isolated_dir = base.join("isolated");
        fs::create_dir_all(&on_path_dir).unwrap();
        fs::create_dir_all(&isolated_dir).unwrap();

        let bin = cli_binary_name();
        let on_path_bin = on_path_dir.join(bin);
        let isolated_bin = isolated_dir.join(bin);
        let test_runner = isolated_dir.join("web_ui-deadbeef");
        for file in [&on_path_bin, &isolated_bin, &test_runner] {
            fs::write(file, b"fixture").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }

        // Custom explicit commands are preserved unchanged.
        assert_eq!(
            resolve_setup_command("/custom/review-desk", None, Some(&isolated_bin)),
            "/custom/review-desk"
        );
        // When `review-desk` is already on PATH, keep the portable name.
        assert_eq!(
            resolve_setup_command(
                "review-desk",
                Some(on_path_dir.as_os_str()),
                Some(&isolated_bin)
            ),
            "review-desk"
        );
        // When absent from PATH and running as `review-desk`, resolve to current_exe.
        assert_eq!(
            resolve_setup_command("review-desk", None, Some(&isolated_bin)),
            isolated_bin.to_str().unwrap()
        );
        // Non-CLI binaries (such as test runners) keep `"review-desk"`.
        assert_eq!(
            resolve_setup_command("review-desk", None, Some(&test_runner)),
            "review-desk"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
