//! The FastAPI "path parameters" app, in RastApi.
//!
//! Run it with `cargo run -p rastapi --example items`, then try
//! <http://127.0.0.1:8000/items/42>, <http://127.0.0.1:8000/items/abc> (a
//! `422` answer) and the OpenAPI document at
//! <http://127.0.0.1:8000/openapi.json>.

use rastapi::{Json, Path, RastApi, ServeError};
use serde_json::{Value, json};

async fn read_item(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

async fn read_user_item(Path((user_id, item_id)): Path<(u64, String)>) -> Json<Value> {
    Json(json!({"user_id": user_id, "item_id": item_id}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    RastApi::new()
        .title("Items API")
        .get("/items/{item_id}", read_item)
        .get("/users/{user_id}/items/{item_id}", read_user_item)
        .serve("127.0.0.1:8000")
        .await
}
