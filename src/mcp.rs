//! A small, local MCP stdio server for agent submissions and feedback.
//!
//! The server intentionally exposes no approval or verdict tool. Human
//! decisions remain in the Mac app and reviewer CLI.
use crate::Result;
use crate::feedback;
use crate::snapshot;
use crate::store::{NewEvidence, NewReview, Review, Status, Store};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MESSAGE: usize = 1 << 20;
const MAX_OVERSIZED_DRAIN: usize = 8 * MAX_MESSAGE;
const MAX_IDEMPOTENCY_ENTRIES: usize = 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Config {
    pub database: PathBuf,
    pub allowed_roots: Vec<PathBuf>,
    pub timeout: Duration,
}

#[derive(Debug)]
struct IdempotencyCache {
    entries: HashMap<(&'static str, String), (String, Value)>,
    order: VecDeque<(&'static str, String)>,
    capacity: usize,
}

impl IdempotencyCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn replay(
        &self,
        tool: &'static str,
        key: &str,
        fingerprint: &str,
    ) -> std::result::Result<Option<Value>, (i64, String)> {
        match self.entries.get(&(tool, key.to_owned())) {
            None => Ok(None),
            Some((previous, output)) if previous == fingerprint => Ok(Some(output.clone())),
            Some(_) => Err((
                -32002,
                "Idempotency key was reused with different arguments".into(),
            )),
        }
    }

    fn remember(&mut self, tool: &'static str, key: String, fingerprint: String, output: Value) {
        if self.capacity == 0 {
            return;
        }
        let cache_key = (tool, key);
        if let Some(slot) = self.entries.get_mut(&cache_key) {
            *slot = (fingerprint, output);
            return;
        }
        while self.entries.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(cache_key.clone());
        self.entries.insert(cache_key, (fingerprint, output));
    }
}

#[derive(Debug)]
pub struct Server {
    config: Config,
    idempotency: IdempotencyCache,
}

#[derive(Debug, Deserialize)]
struct Request {
    jsonrpc: String,
    #[serde(default, deserialize_with = "deserialize_present_id")]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct CallParams {
    name: String,
    #[serde(default)]
    arguments: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitArgs {
    title: String,
    #[serde(default)]
    request: Option<String>,
    #[serde(default)]
    look_for: Vec<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    base: Option<String>,
    repo_root: String,
    idempotency_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusArgs {
    review_id: i64,
    repo_root: String,
    #[serde(default)]
    round: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResubmitArgs {
    review_id: i64,
    repo_root: String,
    summary: String,
    expected_round: i64,
    idempotency_key: String,
    #[serde(default)]
    base: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceArgs {
    review_id: i64,
    repo_root: String,
    round: i64,
    digest: String,
    provider: String,
    #[serde(rename = "check")]
    check_name: String,
    result: String,
    started_at: i64,
    finished_at: i64,
    provenance: String,
    #[serde(default)]
    run_id: Option<String>,
    idempotency_key: String,
}

impl Server {
    pub fn new(config: Config) -> Result<Self> {
        if config.allowed_roots.is_empty() {
            return Err("MCP requires at least one allowed repository root.".into());
        }
        let allowed_roots = config
            .allowed_roots
            .iter()
            .map(|root| snapshot::repository_root(root))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            config: Config {
                allowed_roots,
                ..config
            },
            idempotency: IdempotencyCache::new(MAX_IDEMPOTENCY_ENTRIES),
        })
    }

    pub fn default_timeout() -> Duration {
        DEFAULT_TIMEOUT
    }

    /// Serve newline-delimited JSON-RPC messages until stdin closes.
    pub fn serve<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> Result<()> {
        loop {
            let bytes = match read_bounded_line(&mut reader, MAX_MESSAGE, MAX_OVERSIZED_DRAIN)? {
                BoundedLine::Eof => break,
                BoundedLine::TooLong { drained } => {
                    self.write_error(&mut writer, None, -32600, "MCP message exceeds 1 MiB")?;
                    if !drained {
                        break;
                    }
                    continue;
                }
                BoundedLine::Line(bytes) => bytes,
            };
            let line = match String::from_utf8(bytes) {
                Ok(line) => line,
                Err(error) => {
                    self.write_error(
                        &mut writer,
                        None,
                        -32700,
                        &format!("Parse error: invalid UTF-8 ({error})"),
                    )?;
                    continue;
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let raw: Value = match serde_json::from_str(&line) {
                Ok(value) => value,
                Err(error) => {
                    self.write_error(&mut writer, None, -32700, &format!("Parse error: {error}"))?;
                    continue;
                }
            };
            let fallback_id = extract_valid_id(&raw);
            let request: Request = match serde_json::from_value(raw) {
                Ok(request) => request,
                Err(error) => {
                    self.write_error(
                        &mut writer,
                        fallback_id,
                        -32600,
                        &format!("Invalid request: {error}"),
                    )?;
                    continue;
                }
            };
            if request.jsonrpc != "2.0" {
                self.write_error(&mut writer, request.id, -32600, "jsonrpc must be \"2.0\"")?;
                continue;
            }
            if request.id.is_none() {
                // Notifications, including `notifications/initialized`, do not
                // receive a response under JSON-RPC.
                continue;
            }
            let response = self.handle(request);
            serde_json::to_writer(&mut writer, &response)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
        Ok(())
    }

    fn handle(&mut self, request: Request) -> Value {
        let id = request.id.clone().unwrap_or(Value::Null);
        if request.jsonrpc != "2.0" {
            return rpc_error(id, -32600, "jsonrpc must be \"2.0\"");
        }
        let started = Instant::now();
        let deadline = started + self.config.timeout;
        let is_write = completed_write(&request.params);
        let result = match request.method.as_str() {
            "initialize" => Ok(initialize_result()),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.call_tool(request.params, deadline),
            "notifications/initialized" => Ok(Value::Null),
            _ => Err((-32601, format!("Unknown MCP method {:?}", request.method))),
        };
        if started.elapsed() > self.config.timeout {
            if request.method == "tools/call" && !is_write {
                return json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": tool_error("MCP request exceeded its timeout")
                });
            }
            // A SQLite write may finish just after the deadline. Its result
            // is authoritative; returning timeout here would invite a retry
            // that appears duplicated even though the idempotency key is
            // valid only for this server process.
            if request.method == "tools/call" {
                return match result {
                    Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    Err((code, message)) => rpc_error(id, code, &message),
                };
            }
            return rpc_error(id, -32000, "MCP request exceeded its timeout");
        }
        match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => rpc_error(id, code, &message),
        }
    }

    fn call_tool(
        &mut self,
        params: Option<Value>,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        let params: CallParams = from_value(params, "tools/call params")?;
        let arguments = params.arguments.unwrap_or_else(|| json!({}));
        let output = match params.name.as_str() {
            "review.submit" => self.submit(arguments, deadline),
            "review.status" => self.status(arguments, deadline),
            "review.feedback" => self.feedback(arguments, deadline),
            "review.resubmit" => self.resubmit(arguments, deadline),
            "review.evidence" => self.evidence(arguments, deadline),
            _ => Err((-32602, format!("Unknown MCP tool {:?}", params.name))),
        };
        match output {
            Ok(output) => Ok(tool_result(output)),
            Err((code, message)) if code == -32602 => Err((code, message)),
            Err((_, message)) => Ok(tool_error(&message)),
        }
    }

    fn submit(
        &mut self,
        arguments: Value,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        check_deadline(deadline)?;
        let args: SubmitArgs = from_value(Some(arguments.clone()), "review.submit arguments")?;
        let title = nonempty(&args.title, "title")?;
        let key = require_key(&args.idempotency_key)?;
        let fingerprint = fingerprint_args(&arguments)?;
        if let Some(replay) = self
            .idempotency
            .replay("review.submit", &key, &fingerprint)?
        {
            return Ok(replay);
        }
        let root = self.allowed_root(&args.repo_root)?;
        let base = snapshot::resolve_base(&root, args.base.as_deref()).map_err(internal)?;
        let captured = snapshot::capture_with_deadline(&root, &base, deadline).map_err(internal)?;
        check_deadline(deadline)?;
        if captured.files.is_empty() {
            return Err((
                -32000,
                "Nothing to review: the working tree is clean.".into(),
            ));
        }
        let snapshot_digest = captured.digest().map_err(internal)?;
        let mut store = Store::open(&self.config.database).map_err(internal)?;
        let session = crate::hook::session_from_env();
        check_deadline(deadline)?;
        let id = store
            .create_review(
                &NewReview {
                    title,
                    request: args.request.as_deref(),
                    look_for: &args.look_for,
                    agent: args.agent.as_deref(),
                    summary: args.summary.as_deref(),
                    session: session.as_deref(),
                },
                &captured,
            )
            .map_err(internal)?;
        let output = json!({
            "review_id": id,
            "round": 1,
            "snapshot_digest": snapshot_digest,
            "status": "needs_review"
        });
        self.idempotency
            .remember("review.submit", key, fingerprint, output.clone());
        Ok(output)
    }

    fn status(
        &self,
        arguments: Value,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        check_deadline(deadline)?;
        let args: StatusArgs = from_value(Some(arguments), "review.status arguments")?;
        positive_id(args.review_id, "review_id")?;
        if let Some(round) = args.round {
            positive_round(round, "round")?;
        }
        let root = self.allowed_root(&args.repo_root)?;
        let store = Store::open(&self.config.database).map_err(internal)?;
        let review = load_review_for_root(&store, args.review_id, &root)?;
        let round = store.round(args.review_id, args.round).map_err(internal)?;
        check_deadline(deadline)?;
        let comments_visible = round.info.verdict.is_some()
            && matches!(review.status, Status::ChangesRequested | Status::Approved);
        let comment_count_visible = if comments_visible {
            round.comments.len()
        } else {
            0
        };
        let viewed_count = round.files.iter().filter(|file| file.viewed).count();
        let files: Vec<Value> = round
            .files
            .iter()
            .map(|file| {
                json!({
                    "path": file.file.path,
                    "previous_path": file.file.previous_path,
                    "change": file.file.change,
                    "viewed": file.viewed,
                    "notice": file.file.notice,
                })
            })
            .collect();
        let attention: Vec<_> = round
            .attention
            .iter()
            .filter(|signal| comments_visible || signal.code != "no_reviewer_notes")
            .collect();
        Ok(json!({
            "review": review,
            "round": {
                "info": round.info,
                "file_count": round.files.len(),
                "viewed_count": viewed_count,
                "files": files,
                "evidence": round.evidence,
                "attention": attention,
                "comment_count_visible": comment_count_visible,
            }
        }))
    }

    fn feedback(
        &self,
        arguments: Value,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        check_deadline(deadline)?;
        let args: StatusArgs = from_value(Some(arguments), "review.feedback arguments")?;
        positive_id(args.review_id, "review_id")?;
        if let Some(round) = args.round {
            positive_round(round, "round")?;
        }
        let root = self.allowed_root(&args.repo_root)?;
        let store = Store::open(&self.config.database).map_err(internal)?;
        let review = load_review_for_root(&store, args.review_id, &root)?;
        let mut round = store.round(args.review_id, args.round).map_err(internal)?;
        check_deadline(deadline)?;
        if round.info.verdict.is_none() {
            round.comments.clear();
        }
        Ok(feedback::json(&review, &round))
    }

    fn resubmit(
        &mut self,
        arguments: Value,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        check_deadline(deadline)?;
        let args: ResubmitArgs = from_value(Some(arguments.clone()), "review.resubmit arguments")?;
        positive_id(args.review_id, "review_id")?;
        positive_round(args.expected_round, "expected_round")?;
        let summary = nonempty(&args.summary, "summary")?;
        let key = require_key(&args.idempotency_key)?;
        let fingerprint = fingerprint_args(&arguments)?;
        if let Some(replay) = self
            .idempotency
            .replay("review.resubmit", &key, &fingerprint)?
        {
            return Ok(replay);
        }
        let root = self.allowed_root(&args.repo_root)?;
        let mut store = Store::open(&self.config.database).map_err(internal)?;
        let review = load_review_for_root(&store, args.review_id, &root)?;
        let base = args
            .base
            .as_deref()
            .map(|base| snapshot::resolve_base(&root, Some(base)))
            .transpose()
            .map_err(internal)?
            .unwrap_or_else(|| {
                review
                    .latest()
                    .map(|round| round.base.clone())
                    .unwrap_or_default()
            });
        if base.is_empty() {
            return Err((-32000, "Review has no base revision.".into()));
        }
        let captured = snapshot::capture_with_deadline(&root, &base, deadline).map_err(internal)?;
        check_deadline(deadline)?;
        if captured.files.is_empty() {
            return Err((
                -32000,
                "Nothing to resubmit: the working tree is clean.".into(),
            ));
        }
        let snapshot_digest = captured.digest().map_err(internal)?;
        let session = crate::hook::session_from_env();
        check_deadline(deadline)?;
        let round = store
            .add_round_if_latest(
                args.review_id,
                Some(args.expected_round),
                Some(summary),
                session.as_deref(),
                &captured,
            )
            .map_err(internal)?;
        let output = json!({
            "review_id": args.review_id,
            "round": round,
            "snapshot_digest": snapshot_digest,
            "status": "needs_review"
        });
        self.idempotency
            .remember("review.resubmit", key, fingerprint, output.clone());
        Ok(output)
    }

    fn evidence(
        &mut self,
        arguments: Value,
        deadline: Instant,
    ) -> std::result::Result<Value, (i64, String)> {
        check_deadline(deadline)?;
        let args: EvidenceArgs = from_value(Some(arguments.clone()), "review.evidence arguments")?;
        positive_id(args.review_id, "review_id")?;
        positive_round(args.round, "round")?;
        if args.provenance != "agent_reported" {
            return Err((
                -32602,
                "Agent evidence must use provenance agent_reported and is always unverified".into(),
            ));
        }
        let key = require_key(&args.idempotency_key)?;
        let fingerprint = fingerprint_args(&arguments)?;
        if let Some(replay) = self
            .idempotency
            .replay("review.evidence", &key, &fingerprint)?
        {
            return Ok(replay);
        }
        let root = self.allowed_root(&args.repo_root)?;
        let mut store = Store::open(&self.config.database).map_err(internal)?;
        let _review = load_review_for_root(&store, args.review_id, &root)?;
        check_deadline(deadline)?;
        let id = store
            .add_agent_evidence(
                args.review_id,
                args.round,
                &NewEvidence {
                    digest: &args.digest,
                    provider: &args.provider,
                    check_name: &args.check_name,
                    result: &args.result,
                    started_at: args.started_at,
                    finished_at: args.finished_at,
                    run_id: args.run_id.as_deref(),
                },
            )
            .map_err(internal)?;
        let output = json!({
            "evidence_id": id,
            "review_id": args.review_id,
            "round": args.round,
            "verified": false,
            "provenance": "agent_reported"
        });
        self.idempotency
            .remember("review.evidence", key, fingerprint, output.clone());
        Ok(output)
    }

    fn allowed_root(&self, requested: &str) -> std::result::Result<PathBuf, (i64, String)> {
        let root = snapshot::repository_root(Path::new(requested)).map_err(internal)?;
        if self
            .config
            .allowed_roots
            .iter()
            .any(|allowed| allowed == &root)
        {
            Ok(root)
        } else {
            Err((
                -32001,
                format!("Repository root {root:?} is not allowed by this MCP server"),
            ))
        }
    }

    fn write_error<W: Write>(
        &self,
        writer: &mut W,
        id: Option<Value>,
        code: i64,
        message: &str,
    ) -> Result<()> {
        serde_json::to_writer(
            &mut *writer,
            &rpc_error(id.unwrap_or(Value::Null), code, message),
        )?;
        writer.write_all(b"\n")?;
        writer.flush()?;
        Ok(())
    }
}

fn initialize_result() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "review-desk", "version": env!("CARGO_PKG_VERSION") }
    })
}

fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "review.submit",
            "Submit a new working-tree review for human review.",
            json!({
                "type": "object", "additionalProperties": false,
                "required": ["title", "repo_root", "idempotency_key"],
                "properties": {
                    "title": {"type": "string"}, "request": {"type": "string"},
                    "look_for": {"type": "array", "items": {"type": "string"}},
                    "summary": {"type": "string"}, "agent": {"type": "string"},
                    "base": {"type": "string"}, "repo_root": {"type": "string"},
                    "idempotency_key": {"type": "string", "minLength": 1}
                }
            }),
        ),
        tool(
            "review.status",
            "Read redacted review and round status metadata (use review.feedback for decided comments); never changes state.",
            json!({
                "type": "object", "additionalProperties": false,
                "required": ["review_id", "repo_root"],
                "properties": {"review_id": {"type": "integer", "minimum": 1}, "repo_root": {"type": "string"}, "round": {"type": "integer", "minimum": 1}}
            }),
        ),
        tool(
            "review.feedback",
            "Read reviewer feedback visible to the agent; never changes state.",
            json!({
                "type": "object", "additionalProperties": false,
                "required": ["review_id", "repo_root"],
                "properties": {"review_id": {"type": "integer", "minimum": 1}, "repo_root": {"type": "string"}, "round": {"type": "integer", "minimum": 1}}
            }),
        ),
        tool(
            "review.resubmit",
            "Capture and submit the next round after addressing feedback.",
            json!({
                "type": "object", "additionalProperties": false,
                "required": ["review_id", "repo_root", "summary", "expected_round", "idempotency_key"],
                "properties": {
                    "review_id": {"type": "integer", "minimum": 1}, "repo_root": {"type": "string"},
                    "summary": {"type": "string", "minLength": 1}, "expected_round": {"type": "integer", "minimum": 1},
                    "idempotency_key": {"type": "string", "minLength": 1}, "base": {"type": "string"}
                }
            }),
        ),
        tool(
            "review.evidence",
            "Record an agent-reported check; it is always visibly unverified.",
            json!({
                "type": "object", "additionalProperties": false,
                "required": ["review_id", "repo_root", "round", "digest", "provider", "check", "result", "started_at", "finished_at", "provenance", "idempotency_key"],
                "properties": {
                    "review_id": {"type": "integer", "minimum": 1}, "repo_root": {"type": "string"},
                    "round": {"type": "integer", "minimum": 1}, "digest": {"type": "string", "minLength": 1},
                    "provider": {"type": "string", "minLength": 1}, "check": {"type": "string", "minLength": 1},
                    "result": {"type": "string", "minLength": 1}, "started_at": {"type": "integer", "minimum": 0},
                    "finished_at": {"type": "integer", "minimum": 0}, "provenance": {"type": "string", "enum": ["agent_reported"]},
                    "run_id": {"type": "string"}, "idempotency_key": {"type": "string", "minLength": 1}
                }
            }),
        ),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({"name": name, "description": description, "inputSchema": input_schema})
}

fn tool_result(value: Value) -> Value {
    json!({"content": [{"type": "text", "text": value.to_string()}], "structuredContent": value})
}

fn tool_error(message: &str) -> Value {
    json!({"isError": true, "content": [{"type": "text", "text": message}]})
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn from_value<T: for<'de> Deserialize<'de>>(
    value: Option<Value>,
    label: &str,
) -> std::result::Result<T, (i64, String)> {
    serde_json::from_value(value.unwrap_or_else(|| json!({})))
        .map_err(|error| (-32602, format!("Invalid {label}: {error}")))
}

fn require_key(key: &str) -> std::result::Result<String, (i64, String)> {
    nonempty(key, "idempotency_key").map(str::to_owned)
}

fn positive_id(value: i64, label: &str) -> std::result::Result<(), (i64, String)> {
    if value < 1 {
        Err((-32602, format!("{label} must be at least 1")))
    } else {
        Ok(())
    }
}

fn positive_round(value: i64, label: &str) -> std::result::Result<(), (i64, String)> {
    positive_id(value, label)
}

fn nonempty<'a>(value: &'a str, label: &str) -> std::result::Result<&'a str, (i64, String)> {
    let value = value.trim();
    if value.is_empty() {
        Err((-32602, format!("{label} must not be empty")))
    } else {
        Ok(value)
    }
}

fn load_review_for_root(
    store: &Store,
    review_id: i64,
    root: &Path,
) -> std::result::Result<Review, (i64, String)> {
    match store.review(review_id) {
        Ok(review) if Path::new(&review.repo_root) == root => Ok(review),
        Ok(_) => Err(review_not_found(review_id)),
        Err(error) if error.to_string() == format!("Review #{review_id} does not exist.") => {
            Err(review_not_found(review_id))
        }
        Err(error) => Err(internal(error)),
    }
}

fn review_not_found(review_id: i64) -> (i64, String) {
    (
        -32000,
        format!("Review #{review_id} was not found in the allowed repository."),
    )
}

fn deserialize_present_id<'de, D>(deserializer: D) -> std::result::Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Null | Value::Number(_) | Value::String(_) => Ok(Some(value)),
        _ => Err(serde::de::Error::custom(
            "JSON-RPC id must be a string, number, or null",
        )),
    }
}

fn extract_valid_id(value: &Value) -> Option<Value> {
    value.as_object()?.get("id").and_then(|id| match id {
        Value::Null | Value::Number(_) | Value::String(_) => Some(id.clone()),
        _ => None,
    })
}

fn fingerprint_args(arguments: &Value) -> std::result::Result<String, (i64, String)> {
    serde_json::to_string(&canonical_json(arguments)).map_err(internal)
}

fn canonical_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut sorted = serde_json::Map::with_capacity(map.len());
            for key in keys {
                sorted.insert(key.clone(), canonical_json(&map[key]));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_json).collect()),
        other => other.clone(),
    }
}

enum BoundedLine {
    Eof,
    Line(Vec<u8>),
    TooLong { drained: bool },
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    max_drain: usize,
) -> std::io::Result<BoundedLine> {
    let mut buf = Vec::new();
    let mut oversized = false;
    let mut remaining_drain = max_drain;
    loop {
        let available = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            if oversized {
                return Ok(BoundedLine::TooLong { drained: true });
            }
            if buf.is_empty() {
                return Ok(BoundedLine::Eof);
            }
            if buf.len() > max_bytes {
                return Ok(BoundedLine::TooLong { drained: true });
            }
            return Ok(BoundedLine::Line(buf));
        }
        if oversized {
            let take = available.len().min(remaining_drain);
            if let Some(pos) = available[..take].iter().position(|&byte| byte == b'\n') {
                reader.consume(pos + 1);
                return Ok(BoundedLine::TooLong { drained: true });
            }
            reader.consume(take);
            remaining_drain -= take;
            if remaining_drain == 0 {
                return Ok(BoundedLine::TooLong { drained: false });
            }
            continue;
        }
        let max_scan = (max_bytes + 2 - buf.len()).min(available.len());
        let window = &available[..max_scan];
        if let Some(newline_pos) = window.iter().position(|&byte| byte == b'\n') {
            let chunk = &window[..newline_pos];
            let (slice, strip_prev_cr) = if let Some(stripped) = chunk.strip_suffix(b"\r") {
                (stripped, false)
            } else if chunk.is_empty() && buf.last() == Some(&b'\r') {
                (chunk, true)
            } else {
                (chunk, false)
            };
            let final_len = buf.len() - usize::from(strip_prev_cr) + slice.len();
            if final_len > max_bytes {
                reader.consume(newline_pos + 1);
                return Ok(BoundedLine::TooLong { drained: true });
            }
            if strip_prev_cr {
                buf.pop();
            }
            buf.extend_from_slice(slice);
            reader.consume(newline_pos + 1);
            return Ok(BoundedLine::Line(buf));
        }
        let max_buffered = max_bytes + 1;
        if buf.len() + window.len() > max_buffered {
            oversized = true;
            buf.clear();
            buf.shrink_to_fit();
            reader.consume(max_scan);
            if remaining_drain == 0 {
                return Ok(BoundedLine::TooLong { drained: false });
            }
        } else {
            buf.extend_from_slice(window);
            reader.consume(max_scan);
        }
    }
}

fn internal(error: impl std::fmt::Display) -> (i64, String) {
    (-32000, error.to_string())
}

fn check_deadline(deadline: Instant) -> std::result::Result<(), (i64, String)> {
    if Instant::now() >= deadline {
        Err((-32000, "MCP request exceeded its timeout".into()))
    } else {
        Ok(())
    }
}

fn completed_write(params: &Option<Value>) -> bool {
    matches!(
        params
            .as_ref()
            .and_then(|params| params.get("name"))
            .and_then(Value::as_str),
        Some("review.submit" | "review.resubmit" | "review.evidence")
    )
}

#[cfg(test)]
mod tests {
    use super::{
        BoundedLine, IdempotencyCache, MAX_IDEMPOTENCY_ENTRIES, canonical_json, read_bounded_line,
    };
    use serde_json::json;
    use std::io::{BufReader, Cursor, Read};

    struct ChunkedReader<'a> {
        data: &'a [u8],
        chunk: usize,
    }

    impl Read for ChunkedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.data.len().min(self.chunk).min(buf.len());
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }
    }

    #[test]
    fn idempotency_cache_scopes_by_tool_and_evicts_oldest_fifo() {
        let mut cache = IdempotencyCache::new(3);
        cache.remember("review.submit", "k".into(), "fp-s".into(), json!({"v": 1}));
        cache.remember(
            "review.resubmit",
            "k".into(),
            "fp-r".into(),
            json!({"v": 2}),
        );
        cache.remember(
            "review.evidence",
            "k".into(),
            "fp-e".into(),
            json!({"v": 3}),
        );
        assert_eq!(
            cache.replay("review.submit", "k", "fp-s").unwrap(),
            Some(json!({"v": 1}))
        );
        assert_eq!(
            cache.replay("review.resubmit", "k", "fp-r").unwrap(),
            Some(json!({"v": 2}))
        );
        assert_eq!(
            cache.replay("review.evidence", "k", "fp-e").unwrap(),
            Some(json!({"v": 3}))
        );
        assert!(cache.replay("review.submit", "k", "different").is_err());

        // Inserting a 4th entry evicts the oldest ("review.submit", "k").
        cache.remember(
            "review.submit",
            "k2".into(),
            "fp-s2".into(),
            json!({"v": 4}),
        );
        assert_eq!(cache.replay("review.submit", "k", "fp-s").unwrap(), None);
        assert_eq!(
            cache.replay("review.resubmit", "k", "fp-r").unwrap(),
            Some(json!({"v": 2}))
        );
        assert_eq!(
            cache.replay("review.submit", "k2", "fp-s2").unwrap(),
            Some(json!({"v": 4}))
        );
    }

    #[test]
    fn idempotency_cache_caps_at_max_entries() {
        let mut cache = IdempotencyCache::new(MAX_IDEMPOTENCY_ENTRIES);
        for index in 0..(MAX_IDEMPOTENCY_ENTRIES + 50) {
            cache.remember(
                "review.evidence",
                format!("key-{index}"),
                format!("fp-{index}"),
                json!({"index": index}),
            );
        }
        assert_eq!(cache.entries.len(), MAX_IDEMPOTENCY_ENTRIES);
        assert_eq!(cache.order.len(), MAX_IDEMPOTENCY_ENTRIES);
        assert_eq!(
            cache.replay("review.evidence", "key-0", "fp-0").unwrap(),
            None
        );
        assert_eq!(
            cache.replay("review.evidence", "key-49", "fp-49").unwrap(),
            None
        );
        assert_eq!(
            cache.replay("review.evidence", "key-50", "fp-50").unwrap(),
            Some(json!({"index": 50}))
        );
    }

    #[test]
    fn read_bounded_line_handles_exact_limit_crlf_and_oversized_across_chunks() {
        for chunk in [1, 2, 3, 64] {
            let input = b"1234\r\n12345\n123456789\nok\n";
            let mut reader = BufReader::with_capacity(chunk, ChunkedReader { data: input, chunk });
            assert!(matches!(
                read_bounded_line(&mut reader, 4, 64).unwrap(),
                BoundedLine::Line(bytes) if bytes == b"1234"
            ));
            assert!(matches!(
                read_bounded_line(&mut reader, 4, 64).unwrap(),
                BoundedLine::TooLong { drained: true }
            ));
            assert!(matches!(
                read_bounded_line(&mut reader, 4, 64).unwrap(),
                BoundedLine::TooLong { drained: true }
            ));
            assert!(matches!(
                read_bounded_line(&mut reader, 4, 64).unwrap(),
                BoundedLine::Line(bytes) if bytes == b"ok"
            ));
            assert!(matches!(
                read_bounded_line(&mut reader, 4, 64).unwrap(),
                BoundedLine::Eof
            ));
        }

        // Infinite stream without a newline stops cleanly after bounded drain.
        let mut infinite = BufReader::new(std::io::repeat(b'a'));
        assert!(matches!(
            read_bounded_line(&mut infinite, 16, 64).unwrap(),
            BoundedLine::TooLong { drained: false }
        ));

        // Exact limit at EOF without newline vs limit+1 at EOF.
        let mut exact = Cursor::new(b"1234".as_slice());
        assert!(matches!(
            read_bounded_line(&mut exact, 4, 64).unwrap(),
            BoundedLine::Line(bytes) if bytes == b"1234"
        ));
        let mut over = Cursor::new(b"12345".as_slice());
        assert!(matches!(
            read_bounded_line(&mut over, 4, 64).unwrap(),
            BoundedLine::TooLong { drained: true }
        ));
    }

    #[test]
    fn canonical_json_normalizes_object_key_order() {
        let a = canonical_json(&json!({"b": 1, "a": {"y": 2, "x": 3}}));
        let b = canonical_json(&json!({"a": {"x": 3, "y": 2}, "b": 1}));
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }
}
