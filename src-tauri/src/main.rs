use review_desk::{bridge, store::default_path};
use serde_json::{Value, json};

fn error_response(response: &str) -> Result<Value, String> {
    let response: Value = serde_json::from_str(response)
        .map_err(|error| format!("The Review Desk core returned invalid JSON: {error}"))?;
    if let Some(error) = response.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    response
        .get("ok")
        .cloned()
        .ok_or_else(|| "The Review Desk core returned no result.".to_owned())
}

async fn read(request: Value) -> Result<Value, String> {
    let database = default_path().map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        error_response(&bridge::handle(&database, &request.to_string()))
    })
    .await
    .map_err(|error| format!("The Review Desk core stopped: {error}"))?
}

#[tauri::command]
async fn database_path() -> Result<String, String> {
    default_path()
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn list_reviews(all: bool) -> Result<Value, String> {
    read(json!({ "op": "list", "all": all })).await
}

#[tauri::command]
async fn load_review(id: i64) -> Result<Value, String> {
    read(json!({ "op": "review", "id": id })).await
}

#[tauri::command]
async fn load_round(id: i64, number: Option<i64>) -> Result<Value, String> {
    read(json!({ "op": "round", "id": id, "number": number })).await
}

#[tauri::command]
async fn load_interdiff(id: i64, number: i64) -> Result<Value, String> {
    read(json!({ "op": "interdiff", "id": id, "number": number })).await
}

#[tauri::command]
async fn setup_preview(path: String, agent: review_desk::init::Agent, command: String) -> Result<Value, String> {
    read(json!({ "op": "setup_preview", "path": path, "agent": agent, "command": command })).await
}

#[tauri::command]
async fn setup_apply(plan: review_desk::init::Setup) -> Result<Value, String> {
    read(json!({ "op": "setup_apply", "plan": plan })).await
}

#[tauri::command]
async fn tutorial_start() -> Result<Value, String> {
    read(json!({ "op": "tutorial_start" })).await
}

#[tauri::command]
async fn tutorial_advance(id: i64) -> Result<Value, String> {
    read(json!({ "op": "tutorial_advance", "id": id })).await
}

#[tauri::command]
async fn agent_guide() -> Result<Value, String> {
    read(json!({ "op": "guide" })).await
}

#[tauri::command]
async fn close_review(id: i64) -> Result<Value, String> {
    write(json!({ "op": "close", "id": id })).await
}

async fn write(request: Value) -> Result<Value, String> {
    read(request).await
}

#[tauri::command]
async fn add_comment(
    id: i64,
    round: i64,
    path: Option<String>,
    line: Option<i64>,
    side: Option<review_desk::store::Side>,
    body: String,
) -> Result<Value, String> {
    write(json!({ "op": "comment", "id": id, "round": round, "path": path, "line": line, "side": side, "body": body })).await
}

#[tauri::command]
async fn delete_comment(id: i64, round: i64, comment: i64) -> Result<Value, String> {
    write(json!({ "op": "delete_comment", "id": id, "round": round, "comment": comment })).await
}

#[tauri::command]
async fn set_viewed(id: i64, round: i64, path: String, viewed: bool) -> Result<Value, String> {
    write(json!({ "op": "viewed", "id": id, "round": round, "path": path, "viewed": viewed })).await
}

#[tauri::command]
async fn set_verdict(
    id: i64,
    round: i64,
    verdict: review_desk::store::Verdict,
    note: Option<String>,
) -> Result<Value, String> {
    write(json!({ "op": "verdict", "id": id, "round": round, "verdict": verdict, "note": note })).await
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            database_path,
            list_reviews,
            load_review,
            load_round,
            load_interdiff,
            setup_preview,
            setup_apply,
            tutorial_start,
            tutorial_advance,
            agent_guide,
            close_review,
            add_comment,
            delete_comment,
            set_viewed,
            set_verdict,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Review Desk");
}
