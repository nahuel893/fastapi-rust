//! The FastAPI "first steps" app, in fastapi-rust.
//!
//! Run it with `cargo run -p fastapi-rust --example hello`, then open
//! <http://127.0.0.1:8000/> and its OpenAPI document at
//! <http://127.0.0.1:8000/openapi.json>.

use fastapi_rust::{FastApi, Json, ServeError};
use serde_json::{Value, json};

async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new().get("/", root).serve("127.0.0.1:8000").await
}
