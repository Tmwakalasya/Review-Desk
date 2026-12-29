//! The Mac app's way into the core: one C function that takes a JSON request
//! and returns a JSON response. Every type the app reads is already `Serialize`,
//! so the bridge stays small and all review logic stays in Rust.
use crate::store::{
    EvidenceProvenance, NewComment, NewEvidence, Side, Store, Verdict, default_path,
};
use crate::{AGENT_GUIDE, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    SetupPreview {
        path: String,
        agent: crate::init::Agent,
        command: String,
        /// Install the Claude Code hooks that hold a session until approval.
        #[serde(default)]
        require_approval: bool,
        #[serde(default)]
        mcp: bool,
        #[serde(default)]
        remove_mcp: bool,
    },
    SetupApply {
        plan: crate::init::Setup,
    },
    TutorialStart,
    TutorialAdvance {
        id: i64,
    },
    #[serde(rename = "revision")]
    Revision,
    List {
        #[serde(default)]
        all: bool,
    },
    Review {
        id: i64,
    },
    Round {
        id: i64,
        number: Option<i64>,
    },
    Evidence {
        review_id: i64,
        round: i64,
        digest: String,
        provider: String,
        #[serde(rename = "check")]
        check_name: String,
        result: String,
        started_at: i64,
        finished_at: i64,
        #[serde(default)]
        provenance: Option<EvidenceProvenance>,
        run_id: Option<String>,
    },
    Interdiff {
        id: i64,
        number: i64,
        #[serde(default)]
        earlier: Option<i64>,
    },
    // Every write names the round on screen; the store rejects stale rounds.
    Comment {
        id: i64,
        round: i64,
        path: Option<String>,
        line: Option<i64>,
        #[serde(default)]
        end_line: Option<i64>,
        side: Option<Side>,
        body: String,
    },
    DeleteComment {
        id: i64,
        round: i64,
        comment: i64,
    },
    Verdict {
        id: i64,
        round: i64,
        verdict: Verdict,
        note: Option<String>,
    },
    Viewed {
        id: i64,
        round: i64,
        path: String,
        viewed: bool,
    },
    Close {
        id: i64,
    },
    #[serde(rename = "delete_review")]
    DeleteReview {
        id: i64,
    },
    ExportReview {
        id: i64,
    },
    CaptureFolder {
        path: String,
        #[serde(default)]
        base: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        review_id: Option<i64>,
    },
    Guide,
    DbPath,
}

/// Answer one request against the database at `db`, as
/// `{"ok": …}` or `{"error": "message"}`.
pub fn handle(db: &Path, request: &str) -> String {
    handle_value(db, request).to_string()
}

/// Like [`handle`], but returns the response value directly so in-process
/// callers do not have to serialize and re-parse large diff payloads.
pub fn handle_value(db: &Path, request: &str) -> Value {
    match dispatch(db, request) {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

fn dispatch(db: &Path, request: &str) -> Result<Value> {
    let request: Request = serde_json::from_str(request)?;
    match request {
        Request::SetupPreview {
            path,
            agent,
            command,
            require_approval,
            mcp,
            remove_mcp,
        } => {
            return Ok(serde_json::to_value(crate::init::preview_with_mcp(
                Path::new(&path),
                agent,
                &command,
                false,
                require_approval,
                Some(db.to_str().ok_or("Database path is not UTF-8")?),
                mcp,
                remove_mcp,
            )?)?);
        }
        Request::SetupApply { plan } => {
            if plan.allow_claude {
                return Err("App setup does not change global agent permissions".into());
            }
            return Ok(serde_json::to_value(crate::init::apply(&plan)?)?);
        }
        Request::TutorialStart => return Ok(json!({"id": crate::tutorial::start(db)?})),
        Request::TutorialAdvance { id } => {
            return Ok(json!({"round": crate::tutorial::advance(db, id)?}));
        }
        Request::Guide => return Ok(json!(AGENT_GUIDE)),
        Request::DbPath => return Ok(json!(db.display().to_string())),
        _ => {}
    }
    let mut store = Store::open(db)?;
    Ok(match request {
        Request::Revision => json!({ "revision": store.revision()? }),
        Request::List { all } => serde_json::to_value(store.list(all)?)?,
        Request::Review { id } => serde_json::to_value(store.review(id)?)?,
        Request::Round { id, number } => serde_json::to_value(store.round(id, number)?)?,
        Request::Evidence {
            review_id,
            round,
            digest,
            provider,
            check_name,
            result,
            started_at,
            finished_at,
            provenance,
            run_id,
        } => {
            if provenance.is_some_and(|value| value != EvidenceProvenance::AgentReported) {
                return Err("Only agent_reported evidence can be submitted through the local bridge; it remains unverified.".into());
            }
            let id = store.add_agent_evidence(
                review_id,
                round,
                &NewEvidence {
                    digest: &digest,
                    provider: &provider,
                    check_name: &check_name,
                    result: &result,
                    started_at,
                    finished_at,
                    run_id: run_id.as_deref(),
                },
            )?;
            json!({"evidence_id": id, "verified": false})
        }
        Request::Interdiff {
            id,
            number,
            earlier,
        } => {
            let comparison = match earlier {
                Some(from) => store.interdiff_between(id, from, number)?,
                None => store.interdiff_since_last_reviewed(id, Some(number))?,
            };
            serde_json::to_value(comparison)?
        }
        Request::Comment {
            id,
            round,
            path,
            line,
            end_line,
            side,
            body,
        } => {
            let line = line.map(|line| (line, side.unwrap_or(Side::New)));
            let comment = store.add_comment(
                id,
                round,
                &NewComment {
                    path: path.as_deref(),
                    line,
                    end_line,
                    body: &body,
                },
            )?;
            json!({ "id": comment })
        }
        Request::DeleteComment { id, round, comment } => {
            store.delete_comment(id, round, comment)?;
            json!({})
        }
        Request::Verdict {
            id,
            round,
            verdict,
            note,
        } => {
            store.set_verdict(id, round, verdict, note.as_deref())?;
            json!({ "round": round })
        }
        Request::Viewed {
            id,
            round,
            path,
            viewed,
        } => {
            store.set_viewed(id, round, &path, viewed)?;
            json!({})
        }
        Request::Close { id } => {
            store.close(id)?;
            json!({})
        }
        Request::DeleteReview { id } => serde_json::to_value(store.delete_review(id)?)?,
        Request::ExportReview { id } => serde_json::to_value(store.export_review(id)?)?,
        Request::CaptureFolder {
            path,
            base,
            title,
            review_id,
        } => {
            if let Some(id) = review_id {
                let root = crate::instant::resolve_repo_root(Path::new(&path))?;
                let review = store.review(id)?;
                let resolved_base = match base.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(rev) => crate::snapshot::resolve_base(&root, Some(rev))?,
                    None => review.latest()?.base.clone(),
                };
                let captured = crate::snapshot::capture(&root, &resolved_base)?;
                if captured.files.is_empty() {
                    let short = resolved_base.get(..7).unwrap_or(&resolved_base);
                    return Err(format!(
                        "Nothing to review: the working tree matches {short}. Pass a base commit or branch if changes are committed."
                    )
                    .into());
                }
                let round = store.add_round(
                    id,
                    Some("Captured updated working tree snapshot."),
                    None,
                    &captured,
                )?;
                json!({ "id": id, "round": round, "files": captured.files.len(), "action": "updated" })
            } else {
                let result = crate::instant::capture_or_reuse(
                    &mut store,
                    &crate::instant::Options {
                        path: Path::new(&path),
                        base: base.as_deref(),
                        title: title.as_deref(),
                    },
                )?;
                json!({
                    "id": result.id,
                    "round": result.round,
                    "files": result.files,
                    "action": result.action.as_str(),
                })
            }
        }
        Request::Guide
        | Request::DbPath
        | Request::SetupPreview { .. }
        | Request::SetupApply { .. }
        | Request::TutorialStart
        | Request::TutorialAdvance { .. } => unreachable!("answered above"),
    })
}

fn text<'a>(pointer: *const c_char, name: &str) -> Result<&'a str> {
    if pointer.is_null() {
        return Err(format!("{name} is null").into());
    }
    // SAFETY: the caller promises a valid NUL-terminated string that outlives the call.
    Ok(unsafe { CStr::from_ptr(pointer) }.to_str()?)
}

fn call(db_path: *const c_char, request: *const c_char) -> String {
    let db = if db_path.is_null() {
        default_path()
    } else {
        text(db_path, "db_path").map(PathBuf::from)
    };
    match (db, text(request, "request")) {
        (Ok(db), Ok(request)) => handle(&db, request),
        (Err(error), _) | (_, Err(error)) => json!({ "error": error.to_string() }).to_string(),
    }
}

/// Answer a JSON request. Pass a null `db_path` to use the default database.
/// The returned string must be released with `review_desk_free`.
///
/// # Safety
/// `request`, and `db_path` when not null, must be valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn review_desk_call(
    db_path: *const c_char,
    request: *const c_char,
) -> *mut c_char {
    let response = catch_unwind(AssertUnwindSafe(|| call(db_path, request)))
        .unwrap_or_else(|_| r#"{"error":"The Review Desk core stopped unexpectedly."}"#.into());
    // JSON escapes NUL characters, so this cannot fail.
    CString::new(response).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Release a string returned by `review_desk_call`.
///
/// # Safety
/// `response` must come from `review_desk_call` and be freed only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn review_desk_free(response: *mut c_char) {
    if !response.is_null() {
        // SAFETY: the pointer came from `CString::into_raw` in `review_desk_call`.
        drop(unsafe { CString::from_raw(response) });
    }
}
