mod cli;
use review_desk::{bridge, store::default_path};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TUTORIAL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct TutorialState {
    db: Mutex<Option<PathBuf>>,
}

impl TutorialState {
    fn new() -> Self {
        Self {
            db: Mutex::new(None),
        }
    }

    fn active_db(&self) -> Result<PathBuf, String> {
        self.db
            .lock()
            .map_err(|_| "Tutorial state is unavailable.".to_owned())?
            .clone()
            .ok_or_else(|| "No tutorial is active.".to_owned())
    }

    fn replace(&self, db: PathBuf) -> Result<Option<PathBuf>, String> {
        let mut guard = self
            .db
            .lock()
            .map_err(|_| "Tutorial state is unavailable.".to_owned())?;
        Ok(guard.replace(db))
    }

    fn take(&self) -> Result<Option<PathBuf>, String> {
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

fn error_response(mut response: Value) -> Result<Value, String> {
    if let Some(error) = response.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    match response.as_object_mut() {
        Some(map) => map
            .remove("ok")
            .ok_or_else(|| "The Review Desk core returned no result.".to_owned()),
        None => Err("The Review Desk core returned no result.".to_owned()),
    }
}

fn call_bridge(database: &Path, request: &Value) -> Result<Value, String> {
    error_response(bridge::handle_value(database, &request.to_string()))
}

fn create_tutorial_db() -> Result<PathBuf, String> {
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

fn remove_tutorial_dir(db: &Path) -> Result<(), String> {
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

fn start_tutorial_db() -> Result<(PathBuf, Value), String> {
    let db = create_tutorial_db()?;
    match call_bridge(&db, &json!({ "op": "tutorial_start" })) {
        Ok(value) => Ok((db, value)),
        Err(error) => {
            let _ = remove_tutorial_dir(&db);
            Err(error)
        }
    }
}

fn resolve_database(tutorial: Option<bool>, state: &TutorialState) -> Result<PathBuf, String> {
    if tutorial == Some(true) {
        state.active_db()
    } else {
        default_path().map_err(|error| error.to_string())
    }
}

async fn run_bridge(database: PathBuf, request: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || call_bridge(&database, &request))
        .await
        .map_err(|error| format!("The Review Desk core stopped: {error}"))?
}

async fn read(request: Value) -> Result<Value, String> {
    let database = default_path().map_err(|error| error.to_string())?;
    run_bridge(database, request).await
}

async fn run_for_mode(
    tutorial: Option<bool>,
    state: &TutorialState,
    request: Value,
) -> Result<Value, String> {
    let database = resolve_database(tutorial, state)?;
    run_bridge(database, request).await
}

#[tauri::command]
async fn database_path() -> Result<String, String> {
    default_path()
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn revision(
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(tutorial, &state, json!({ "op": "revision" })).await
}

#[tauri::command]
async fn list_reviews(
    all: bool,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(tutorial, &state, json!({ "op": "list", "all": all })).await
}

#[tauri::command]
async fn load_review(
    id: i64,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(tutorial, &state, json!({ "op": "review", "id": id })).await
}

#[tauri::command]
async fn load_round(
    id: i64,
    number: Option<i64>,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        json!({ "op": "round", "id": id, "number": number }),
    )
    .await
}

#[tauri::command]
async fn load_interdiff(
    id: i64,
    number: i64,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        json!({ "op": "interdiff", "id": id, "number": number }),
    )
    .await
}

#[tauri::command]
async fn setup_preview(
    path: String,
    agent: review_desk::init::Agent,
    command: String,
) -> Result<Value, String> {
    let command = cli::resolve(
        &command,
        &std::env::current_exe().map_err(|e| e.to_string())?,
    )?;
    read(json!({ "op": "setup_preview", "path": path, "agent": agent, "command": command })).await
}

#[tauri::command]
async fn setup_apply(plan: review_desk::init::Setup) -> Result<Value, String> {
    read(json!({ "op": "setup_apply", "plan": plan })).await
}

#[tauri::command]
async fn tutorial_start(state: tauri::State<'_, TutorialState>) -> Result<Value, String> {
    let (db, value) = tauri::async_runtime::spawn_blocking(start_tutorial_db)
        .await
        .map_err(|error| format!("The Review Desk core stopped: {error}"))??;
    let previous = match state.replace(db.clone()) {
        Ok(previous) => previous,
        Err(error) => {
            let _ = remove_tutorial_dir(&db);
            return Err(error);
        }
    };
    if let Some(old_db) = previous {
        let _ = tauri::async_runtime::spawn_blocking(move || remove_tutorial_dir(&old_db)).await;
    }
    Ok(value)
}

#[tauri::command]
async fn tutorial_advance(
    id: i64,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    let database = state.active_db()?;
    run_bridge(database, json!({ "op": "tutorial_advance", "id": id })).await
}

#[tauri::command]
async fn tutorial_end(state: tauri::State<'_, TutorialState>) -> Result<Value, String> {
    if let Some(old_db) = state.take()? {
        tauri::async_runtime::spawn_blocking(move || remove_tutorial_dir(&old_db))
            .await
            .map_err(|error| format!("The Review Desk core stopped: {error}"))??;
    }
    Ok(json!({}))
}

#[tauri::command]
async fn agent_guide() -> Result<Value, String> {
    read(json!({ "op": "guide" })).await
}

fn comment_request(
    id: i64,
    round: i64,
    path: Option<String>,
    line: Option<i64>,
    end_line: Option<i64>,
    side: Option<review_desk::store::Side>,
    body: String,
) -> Value {
    json!({
        "op": "comment",
        "id": id,
        "round": round,
        "path": path,
        "line": line,
        "end_line": end_line,
        "side": side,
        "body": body,
    })
}

fn delete_review_request(id: i64) -> Value {
    json!({ "op": "delete_review", "id": id })
}

#[tauri::command]
async fn close_review(
    id: i64,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(tutorial, &state, json!({ "op": "close", "id": id })).await
}

#[tauri::command]
async fn delete_review(id: i64) -> Result<Value, String> {
    let database = default_path().map_err(|error| error.to_string())?;
    run_bridge(database, delete_review_request(id)).await
}

#[tauri::command]
async fn export_review(
    id: i64,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(tutorial, &state, json!({ "op": "export_review", "id": id })).await
}

#[tauri::command(rename_all = "snake_case")]
async fn capture_folder(
    path: String,
    base: Option<String>,
    title: Option<String>,
    review_id: Option<i64>,
) -> Result<Value, String> {
    read(json!({
        "op": "capture_folder",
        "path": path,
        "base": base,
        "title": title,
        "review_id": review_id,
    }))
    .await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
async fn add_comment(
    id: i64,
    round: i64,
    path: Option<String>,
    line: Option<i64>,
    end_line: Option<i64>,
    side: Option<review_desk::store::Side>,
    body: String,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        comment_request(id, round, path, line, end_line, side, body),
    )
    .await
}

#[tauri::command]
async fn delete_comment(
    id: i64,
    round: i64,
    comment: i64,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        json!({ "op": "delete_comment", "id": id, "round": round, "comment": comment }),
    )
    .await
}

#[tauri::command]
async fn set_viewed(
    id: i64,
    round: i64,
    path: String,
    viewed: bool,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        json!({ "op": "viewed", "id": id, "round": round, "path": path, "viewed": viewed }),
    )
    .await
}

#[tauri::command]
async fn set_verdict(
    id: i64,
    round: i64,
    verdict: review_desk::store::Verdict,
    note: Option<String>,
    tutorial: Option<bool>,
    state: tauri::State<'_, TutorialState>,
) -> Result<Value, String> {
    run_for_mode(
        tutorial,
        &state,
        json!({ "op": "verdict", "id": id, "round": round, "verdict": verdict, "note": note }),
    )
    .await
}

fn main() {
    tauri::Builder::default()
        .manage(TutorialState::new())
        .invoke_handler(tauri::generate_handler![
            database_path,
            revision,
            list_reviews,
            load_review,
            load_round,
            load_interdiff,
            setup_preview,
            setup_apply,
            tutorial_start,
            tutorial_advance,
            tutorial_end,
            agent_guide,
            close_review,
            delete_review,
            export_review,
            capture_folder,
            add_comment,
            delete_comment,
            set_viewed,
            set_verdict,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Review Desk");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let seq = TUTORIAL_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path =
                std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{seq}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn setup_preview_and_apply_round_trip_matches_serde_contract() {
        let dir = TempDir::new("review-desk-tauri-setup");
        let status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir.0)
            .status()
            .unwrap();
        assert!(status.success(), "git init failed");

        let db = dir.0.join("reviews.db");
        let preview = call_bridge(
            &db,
            &json!({
                "op": "setup_preview",
                "path": dir.0.to_str().unwrap(),
                "agent": review_desk::init::Agent::Codex,
                "command": "review-desk",
            }),
        )
        .unwrap();

        // Raw snake_case JSON must deserialize cleanly into `init::Setup` and apply.
        let plan: review_desk::init::Setup = serde_json::from_value(preview.clone()).unwrap();
        let applied = call_bridge(&db, &json!({ "op": "setup_apply", "plan": plan })).unwrap();
        assert_eq!(applied["repo_root"], preview["repo_root"]);
        assert!(dir.0.join("AGENTS.md").is_file());

        // Camelized keys must fail deserialization (regression guard for P0-6).
        let camelized = json!({
            "repoRoot": preview["repo_root"],
            "steps": preview["steps"],
            "agent": preview["agent"],
            "command": preview["command"],
            "allowClaude": preview["allow_claude"],
            "requireApproval": preview["require_approval"],
            "database": preview["database"],
            "mcp": preview["mcp"],
            "removeMcp": preview["remove_mcp"],
        });
        assert!(serde_json::from_value::<review_desk::init::Setup>(camelized).is_err());
    }

    #[test]
    fn tutorial_lifecycle_uses_isolated_temp_db_and_cleans_up() {
        let state = TutorialState::new();
        assert!(resolve_database(Some(true), &state).is_err());

        let (db, started) = start_tutorial_db().unwrap();
        let id = started["id"].as_i64().unwrap();
        assert!(state.replace(db.clone()).unwrap().is_none());

        let resolved = resolve_database(Some(true), &state).unwrap();
        assert_eq!(resolved, db);
        assert_ne!(resolved, default_path().unwrap());
        let parent = db.parent().unwrap().to_path_buf();
        assert!(parent.is_dir());

        let review = call_bridge(&resolved, &json!({ "op": "review", "id": id })).unwrap();
        assert_eq!(review["status"], "needs_review");

        call_bridge(
            &resolved,
            &json!({
                "op": "comment",
                "id": id,
                "round": 1,
                "path": "src/pagination.js",
                "line": 2,
                "side": "new",
                "body": "Page 1 should start at item 0.",
            }),
        )
        .unwrap();
        call_bridge(
            &resolved,
            &json!({
                "op": "verdict",
                "id": id,
                "round": 1,
                "verdict": "changes_requested",
                "note": null,
            }),
        )
        .unwrap();

        let advanced =
            call_bridge(&resolved, &json!({ "op": "tutorial_advance", "id": id })).unwrap();
        assert_eq!(advanced["round"], 2);

        let interdiff = call_bridge(
            &resolved,
            &json!({ "op": "interdiff", "id": id, "number": 2 }),
        )
        .unwrap();
        assert_eq!(interdiff["earlier"], 1);

        let taken = state.take().unwrap().unwrap();
        remove_tutorial_dir(&taken).unwrap();
        assert!(!parent.exists());
        assert!(resolve_database(Some(true), &state).is_err());
    }

    #[test]
    fn restarting_and_dropping_tutorial_state_cleans_up_temp_dirs() {
        let first_parent;
        let second_parent;
        {
            let state = TutorialState::new();
            let (first_db, _) = start_tutorial_db().unwrap();
            first_parent = first_db.parent().unwrap().to_path_buf();
            assert!(state.replace(first_db).unwrap().is_none());
            assert!(first_parent.is_dir());

            let (second_db, _) = start_tutorial_db().unwrap();
            second_parent = second_db.parent().unwrap().to_path_buf();
            let previous = state.replace(second_db).unwrap().unwrap();
            remove_tutorial_dir(&previous).unwrap();
            assert!(!first_parent.exists());
            assert!(second_parent.is_dir());
        }
        assert!(!second_parent.exists());
    }

    #[test]
    fn add_comment_with_end_line_and_delete_review_round_trip() {
        use review_desk::snapshot::{Change, FileChange, Snapshot};
        use review_desk::store::{NewReview, Side, Store};

        let dir = TempDir::new("review-desk-tauri-v08");
        let db = dir.0.join("reviews.db");
        let mut store = Store::open(&db).unwrap();
        let before = "line 1\nline 2\nline 3\nline 4\nline 5\n";
        let after = "line 1\nupdated 2\nupdated 3\nupdated 4\nline 5\nline 6\n";
        let patch = "@@ -1,5 +1,6 @@\n line 1\n-line 2\n-line 3\n-line 4\n+updated 2\n+updated 3\n+updated 4\n line 5\n+line 6\n";
        let id = store
            .create_review(
                &NewReview {
                    title: "Range and delete test",
                    request: None,
                    look_for: &[],
                    agent: Some("codex"),
                    summary: None,
                    session: None,
                },
                &Snapshot {
                    root: dir.0.display().to_string(),
                    branch: Some("feat/v08".into()),
                    head: None,
                    base: "abc1234".into(),
                    files: vec![FileChange {
                        path: "src/lib.rs".into(),
                        previous_path: None,
                        change: Change::Modified,
                        patch: Some(patch.into()),
                        notice: None,
                        before: Some(before.into()),
                        after: Some(after.into()),
                    }],
                },
            )
            .unwrap();
        drop(store);

        let created = call_bridge(
            &db,
            &comment_request(
                id,
                1,
                Some("src/lib.rs".into()),
                Some(2),
                Some(4),
                Some(Side::New),
                "Keep lines 2-4 concise.".into(),
            ),
        )
        .unwrap();
        assert!(created["id"].as_i64().unwrap() > 0);

        let invalid = call_bridge(
            &db,
            &comment_request(
                id,
                1,
                Some("src/lib.rs".into()),
                Some(4),
                Some(2),
                Some(Side::New),
                "Reversed range should be rejected.".into(),
            ),
        );
        assert!(invalid.is_err());

        let round = call_bridge(&db, &json!({ "op": "round", "id": id, "number": 1 })).unwrap();
        let comments = round["comments"].as_array().unwrap();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0]["line"], 2);
        assert_eq!(comments[0]["end_line"], 4);
        assert_eq!(comments[0]["side"], "new");
        assert_eq!(comments[0]["body"], "Keep lines 2-4 concise.");

        let listed = call_bridge(&db, &json!({ "op": "list", "all": true })).unwrap();
        let summaries = listed.as_array().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0]["files"], 1);
        assert_eq!(summaries[0]["viewed_files"], 0);
        assert_eq!(summaries[0]["added_lines"], 4);
        assert_eq!(summaries[0]["removed_lines"], 3);

        let deleted = call_bridge(&db, &delete_review_request(id)).unwrap();
        assert_eq!(deleted["deleted_reviews"], 1);
        assert_eq!(deleted["deleted_comments"], 1);
        assert_eq!(deleted["remaining_reviews"], 0);
        assert_eq!(deleted["remaining_comments"], 0);

        let listed_after = call_bridge(&db, &json!({ "op": "list", "all": true })).unwrap();
        assert!(listed_after.as_array().unwrap().is_empty());
        assert!(call_bridge(&db, &json!({ "op": "review", "id": id })).is_err());
    }
}
