//! A small, local MCP stdio server for agent submissions and feedback.
//!
//! The server intentionally exposes no approval or verdict tool. Human
//! decisions remain in the Mac app and reviewer CLI.
use crate::Result;
use crate::feedback;
use crate::snapshot;
use crate::store::{NewEvidence, NewReview, Store};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MESSAGE: usize = 1 << 20;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Config {
    pub database: PathBuf,
    pub allowed_roots: Vec<PathBuf>,
    pub timeout: Duration,
}

#[derive(Debug)]
pub struct Server {
    config: Config,
    idempotency: HashMap<String, (String, Value)>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CallParams {
    name: String,
    arguments: Value,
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
            idempotency: HashMap::new(),
        })
    }

    pub fn default_timeout() -> Duration {
        DEFAULT_TIMEOUT
    }

    /// Serve newline-delimited JSON-RPC messages until stdin closes.
    pub fn serve<R: BufRead, W: Write>(&mut self, reader: R, mut writer: W) -> Result<()> {
        for line in reader.lines() {
            let line = line?;
            if line.len() > MAX_MESSAGE {
                self.write_error(&mut writer, None, -32600, "MCP message exceeds 1 MiB")?;
                continue;
            }
            let request: Request = match serde_json::from_str(&line) {
                Ok(request) => request,
                Err(error) => {
                    self.write_error(
                        &mut writer,
                        None,
                        -32600,
                        &format!("Invalid request: {error}"),
                    )?;
                    continue;
                }
            };
            if request.id.is_none() {
                // Notifications, including `notifications/initialized`, do not
                // receive a response under JSON-RPC.
                continue;
            }
            let id = request.id.clone();
            let response = self.handle(request);
            serde_json::to_writer(&mut writer, &response)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
            if id.is_none() {
                break;
            }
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
        let arguments = params.arguments;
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
        let key = require_key(&args.idempotency_key)?;
        let fingerprint = serde_json::to_string(&arguments).map_err(internal)?;
        if let Some(replay) = self.replay(&key, &fingerprint)? {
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
        let id = store
            .create_review(
                &NewReview {
                    title: nonempty(&args.title, "title")?,
                    request: args.request.as_deref(),
                    look_for: &args.look_for,
                    agent: args.agent.as_deref(),
                    summary: args.summary.as_deref(),
                    session: None,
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
        self.remember(key, fingerprint, output.clone())?;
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
        let review = store.review(args.review_id).map_err(internal)?;
        ensure_review_root(&review.repo_root, &root)?;
        let round = store.round(args.review_id, args.round).map_err(internal)?;
        check_deadline(deadline)?;
        Ok(json!({ "review": review, "round": round }))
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
        let review = store.review(args.review_id).map_err(internal)?;
        ensure_review_root(&review.repo_root, &root)?;
        let round = store.round(args.review_id, args.round).map_err(internal)?;
        check_deadline(deadline)?;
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
        let key = require_key(&args.idempotency_key)?;
        let fingerprint = serde_json::to_string(&arguments).map_err(internal)?;
        if let Some(replay) = self.replay(&key, &fingerprint)? {
            return Ok(replay);
        }
        let root = self.allowed_root(&args.repo_root)?;
        let mut store = Store::open(&self.config.database).map_err(internal)?;
        let review = store.review(args.review_id).map_err(internal)?;
        ensure_review_root(&review.repo_root, &root)?;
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
        let round = store
            .add_round_if_latest(
                args.review_id,
                Some(args.expected_round),
                Some(nonempty(&args.summary, "summary")?),
                None,
                &captured,
            )
            .map_err(internal)?;
        let output = json!({
            "review_id": args.review_id,
            "round": round,
            "snapshot_digest": snapshot_digest,
            "status": "needs_review"
        });
        self.remember(key, fingerprint, output.clone())?;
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
        let fingerprint = serde_json::to_string(&arguments).map_err(internal)?;
        if let Some(replay) = self.replay(&key, &fingerprint)? {
            return Ok(replay);
        }
        let root = self.allowed_root(&args.repo_root)?;
        let mut store = Store::open(&self.config.database).map_err(internal)?;
        let review = store.review(args.review_id).map_err(internal)?;
        ensure_review_root(&review.repo_root, &root)?;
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
        check_deadline(deadline)?;
        let output = json!({
            "evidence_id": id,
            "review_id": args.review_id,
            "round": args.round,
            "verified": false,
            "provenance": "agent_reported"
        });
        self.remember(key, fingerprint, output.clone())?;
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

    fn replay(
        &self,
        key: &str,
        fingerprint: &str,
    ) -> std::result::Result<Option<Value>, (i64, String)> {
        match self.idempotency.get(key) {
            None => Ok(None),
            Some((previous, output)) if previous == fingerprint => Ok(Some(output.clone())),
            Some(_) => Err((
                -32002,
                "Idempotency key was reused with different arguments".into(),
            )),
        }
    }

    fn remember(
        &mut self,
        key: String,
        fingerprint: String,
        output: Value,
    ) -> std::result::Result<(), (i64, String)> {
        self.idempotency.insert(key, (fingerprint, output));
        Ok(())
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
            "Read a review and selected round; never changes state.",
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

fn ensure_review_root(
    review_root: &str,
    requested: &Path,
) -> std::result::Result<(), (i64, String)> {
    if Path::new(review_root) == requested {
        Ok(())
    } else {
        Err((
            -32001,
            "Review belongs to a different allowed repository root".into(),
        ))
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
