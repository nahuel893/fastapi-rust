//! The FastAPI "request body" app, in fastapi-rust.
//!
//! Run it with `cargo run -p fastapi-rust --example json_body`, then send a body:
//!
//! ```text
//! curl -X POST http://127.0.0.1:8000/items \
//!   -H 'content-type: application/json' \
//!   -d '{"name": "Widget", "price": 9.99}'
//! ```
//!
//! Leave out `price`, or send `"price": "cheap"`, for a `422` answer; see the
//! `Item` schema under `components.schemas` in
//! <http://127.0.0.1:8000/openapi.json>, or try it at
//! <http://127.0.0.1:8000/docs>.

use fastapi_rust::{FastApi, Json, Schema, ServeError};
use serde::{Deserialize, Serialize};

// `#[derive(Schema)]` documents `Item` under `components.schemas`: `name`
// and `price` required, the two `Option` fields optional.
#[derive(Schema, Serialize, Deserialize)]
struct Item {
    name: String,
    description: Option<String>,
    price: f64,
    tax: Option<f64>,
}

async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .title("Items API")
        .post("/items", create_item)
        .serve("127.0.0.1:8000")
        .await
}
