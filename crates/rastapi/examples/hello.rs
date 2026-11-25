//! The FastAPI "first steps" app, in RastApi.
//!
//! Run it with `cargo run -p rastapi --example hello`, then open
//! <http://127.0.0.1:8000/>.

use rastapi::{Json, RastApi};
use serde_json::{Value, json};

async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    RastApi::new().get("/", root).serve("127.0.0.1:8000").await
}
