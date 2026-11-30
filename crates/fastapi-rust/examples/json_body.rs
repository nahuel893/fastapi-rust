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

use fastapi_rust::{Definitions, FastApi, Json, JsonSchema, ObjectSchema, Schema, ServeError};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    description: Option<String>,
    price: f64,
    tax: Option<f64>,
}

// Written by hand for now; `#[derive(Schema)]` (step 7) will generate it.
impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .optional("description", definitions.schema_of::<Option<String>>())
                    .required("price", definitions.schema_of::<f64>())
                    .optional("tax", definitions.schema_of::<Option<f64>>()),
            )
        });
    }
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
