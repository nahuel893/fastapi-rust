//! The FastAPI "first steps" app, in RastApi.
//!
//! Run it with `cargo run -p rastapi --example hello`, then open
//! <http://127.0.0.1:8000/> and its OpenAPI document at
//! <http://127.0.0.1:8000/openapi.json>.

use rastapi::{Json, RastApi, ServeError};
use serde_json::{Value, json};

async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    RastApi::new().get("/", root).serve("127.0.0.1:8000").await
}
