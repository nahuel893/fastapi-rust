//! Errors in FastAPI's `{"detail": ...}` format: `HttpError` and
//! `StatusError<CODE>`, FastAPI's `HTTPException`.
//!
//! Run it with `cargo run -p fastapi-rust --example errors`, then try
//! `curl -i http://127.0.0.1:8000/items/foo` (`200`),
//! `curl -i http://127.0.0.1:8000/items/bar` (a `404` with an `x-error`
//! header), `curl -i http://127.0.0.1:8000/prices/2` (a `503` with
//! `retry-after`), `curl -i -X PUT http://127.0.0.1:8000/items/bar` (a `404`)
//! and `curl -i -X PUT http://127.0.0.1:8000/items/old` (a `409`). The
//! OpenAPI document at <http://127.0.0.1:8000/openapi.json> lists the `404`
//! of `GET /items/{item_id}` and the `404` and `409` of `PUT /items/{item_id}`
//! with the schema `HTTPError`; `GET /prices/{id}` lists only its `200`.

use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    FastApi, HttpError, Json, Operation, OperationError, OperationOutput, Path, RouteInfo,
    ServeError, StatusError,
};
use serde_json::json;

/// FastAPI's tutorial: a known item, or a `404` with a custom header.
async fn read_item(Path(item_id): Path<String>) -> Result<Json<&'static str>, StatusError<404>> {
    if item_id == "foo" {
        Ok(Json("The Foo Wrestlers"))
    } else {
        Err(StatusError::new("Item not found").with_header(
            HeaderName::from_static("x-error"),
            HeaderValue::from_static("There goes my error"),
        ))
    }
}

/// Why the store could not answer: an error of the application, which knows
/// nothing about HTTP.
enum StoreError {
    Missing(u32),
    Locked,
}

/// How a `StoreError` is answered; `?` uses it in every handler.
impl From<StoreError> for HttpError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Missing(id) => {
                HttpError::new(StatusCode::NOT_FOUND, format!("price {id} not found"))
            }
            StoreError::Locked => {
                HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "the store is locked")
                    .with_header(header::RETRY_AFTER, HeaderValue::from_static("5"))
            }
        }
    }
}

fn find_price(id: u32) -> Result<u32, StoreError> {
    match id {
        1 => Ok(30),
        2 => Err(StoreError::Locked),
        _ => Err(StoreError::Missing(id)),
    }
}

/// `?` turns the `StoreError` into an `HttpError`, whose status is only
/// known at run time: only the `200` is documented.
async fn read_price(Path(id): Path<u32>) -> Result<Json<u32>, HttpError> {
    let price = find_price(id)?;
    Ok(Json(price))
}

/// Why an item cannot be updated: an error enum that answers and documents
/// its own statuses.
enum UpdateError {
    Missing,
    Stale { version: u32 },
}

impl IntoResponse for UpdateError {
    fn into_response(self) -> Response {
        match self {
            UpdateError::Missing => StatusError::<404>::new("Item not found").into_response(),
            UpdateError::Stale { version } => {
                StatusError::<409>::new(json!({"msg": "the item changed", "version": version}))
                    .into_response()
            }
        }
    }
}

impl OperationOutput for UpdateError {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        StatusError::<404>::describe(route, operation)?;
        StatusError::<409>::describe(route, operation)
    }
}

/// Documented as `200`, `404` and `409`.
async fn update_item(Path(item_id): Path<String>) -> Result<Json<&'static str>, UpdateError> {
    match item_id.as_str() {
        "foo" => Ok(Json("updated")),
        "old" => Err(UpdateError::Stale { version: 3 }),
        _ => Err(UpdateError::Missing),
    }
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .title("Errors")
        .get("/items/{item_id}", read_item)
        .put("/items/{item_id}", update_item)
        .get("/prices/{id}", read_price)
        .serve("127.0.0.1:8000")
        .await
}
