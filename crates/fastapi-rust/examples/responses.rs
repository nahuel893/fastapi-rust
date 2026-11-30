//! Return types that document their response and its status code.
//!
//! Run it with `cargo run -p fastapi-rust --example responses`, then try
//! `curl -i -X POST http://127.0.0.1:8000/items` (a `201`),
//! <http://127.0.0.1:8000/items/1>, <http://127.0.0.1:8000/items/2> (a `404`),
//! `curl -i -X DELETE http://127.0.0.1:8000/items/1` (a `204`) and the OpenAPI
//! document at <http://127.0.0.1:8000/openapi.json>, where `Item` and
//! `Problem` are published once under `components.schemas`.

use axum::http::StatusCode;
use fastapi_rust::{
    Created, Definitions, FastApi, Json, JsonSchema, NoContent, ObjectSchema, Path, Schema,
    ServeError, Status, Undocumented,
};
use serde::Serialize;

/// An item, answered as JSON and documented as the component `Item`.
#[derive(Serialize)]
struct Item {
    item_id: u32,
    name: String,
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("item_id", definitions.schema_of::<u32>())
                    .required("name", definitions.schema_of::<String>()),
            )
        });
    }
}

/// Why a request failed, documented as the component `Problem`.
#[derive(Serialize)]
struct Problem {
    detail: String,
}

impl Schema for Problem {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Problem")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Problem", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().required("detail", definitions.schema_of::<String>()),
            )
        });
    }
}

/// Documented as `201` with an `Item`, and answered with `201`.
async fn create_item() -> Created<Json<Item>> {
    Status(Json(Item {
        item_id: 1,
        name: "Widget".to_owned(),
    }))
}

/// Documented as `200` with an `Item` and `404` with a `Problem`.
async fn read_item(Path(item_id): Path<u32>) -> Result<Json<Item>, Status<404, Json<Problem>>> {
    if item_id == 1 {
        Ok(Json(Item {
            item_id,
            name: "Widget".to_owned(),
        }))
    } else {
        Err(Status(Json(Problem {
            detail: format!("item {item_id} not found"),
        })))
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
    FastApi::new()
        .title("Responses")
        .post("/items", create_item)
        .get("/items/{item_id}", read_item)
        .delete("/items/{item_id}", delete_item)
        .get("/health", health)
        .get("/teapot", teapot)
        .serve("127.0.0.1:8000")
        .await
}
