//! The FastAPI tutorial's items, with each route declared on its handler by
//! a route attribute: `#[get("/items/{id}")]` is the `@app.get` of FastAPI.
//!
//! Run it with `cargo run -p fastapi-rust --example macros`, then try:
//!
//! ```text
//! curl http://127.0.0.1:8000/items/3
//! curl http://127.0.0.1:8000/items/abc       # 422: `id` is not an integer
//! curl -X POST http://127.0.0.1:8000/items \
//!     -H 'content-type: application/json' -d '{"name":"Foo","price":3.5}'
//! curl -X DELETE http://127.0.0.1:8000/items/3
//! ```
//!
//! and open <http://127.0.0.1:8000/docs>.

use fastapi_rust::{FastApi, Json, Path, Schema, ServeError, delete, get, post, put};
use serde::{Deserialize, Serialize};

#[derive(Schema, Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
}

#[get("/items/{id}")]
async fn read_item(Path(id): Path<u32>) -> String {
    format!("item {id}")
}

#[post("/items")]
async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

#[put("/items/{id}")]
async fn replace_item(Path(id): Path<u32>, Json(item): Json<Item>) -> String {
    format!("item {id} is now {}", item.name)
}

#[delete("/items/{id}")]
async fn delete_item(Path(id): Path<u32>) -> String {
    format!("deleted item {id}")
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .add_route::<read_item>()
        .add_route::<create_item>()
        .add_route::<replace_item>()
        .add_route::<delete_item>()
        .serve("127.0.0.1:8000")
        .await
}
