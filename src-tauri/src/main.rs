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

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            database_path,
            list_reviews,
            load_review,
            load_round,
            load_interdiff,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Review Desk");
}
