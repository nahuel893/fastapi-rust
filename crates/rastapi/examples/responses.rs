//! Return types that document their response and its status code.
//!
//! Run it with `cargo run -p rastapi --example responses`, then try
//! `curl -i -X POST http://127.0.0.1:8000/items` (a `201`),
//! <http://127.0.0.1:8000/items/1>, <http://127.0.0.1:8000/items/2> (a `404`),
//! `curl -i -X DELETE http://127.0.0.1:8000/items/1` (a `204`) and the OpenAPI
//! document at <http://127.0.0.1:8000/openapi.json>.

use axum::http::StatusCode;
use rastapi::{Created, Json, NoContent, Path, RastApi, ServeError, Status, Undocumented};
use serde_json::{Value, json};

/// Documented as `201` with a JSON body, and answered with `201`.
async fn create_item() -> Created<Json<Value>> {
    Status(Json(json!({"item_id": 1})))
}

/// Documented as `200` with a JSON body and `404` with text.
async fn read_item(Path(item_id): Path<u32>) -> Result<Json<Value>, Status<404, String>> {
    if item_id == 1 {
        Ok(Json(json!({"item_id": item_id})))
    } else {
        Err(Status(format!("item {item_id} not found")))
    }
}

/// Documented as `204` without content.
async fn delete_item(Path(_item_id): Path<u32>) -> NoContent {
    Status(())
}

/// Documented as `200` with a plain text body.
async fn health() -> &'static str {
    "ok"
}

/// Left out of the documentation on purpose: listed as a bare `200`.
async fn teapot() -> Undocumented<(StatusCode, &'static str)> {
    Undocumented((StatusCode::IM_A_TEAPOT, "short and stout"))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    RastApi::new()
        .title("Responses")
        .post("/items", create_item)
        .get("/items/{item_id}", read_item)
        .delete("/items/{item_id}", delete_item)
        .get("/health", health)
        .get("/teapot", teapot)
        .serve("127.0.0.1:8000")
        .await
}
