//! The benchmark app written with plain `axum`: the ceiling fastapi-rust is
//! measured against, since fastapi-rust is a layer on top of it.
//!
//! Every scenario in `benchmarks/run.py` has one route here, one in
//! `bench_fastapi_rust.rs` and one in `fastapi/app.py`, all with the same behavior.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::process::ExitCode;

use axum::extract::{Path, Query};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::get;
use axum::routing::post;
use axum::{Json, Router};
use fastapi_rust_bench::{config_from_env_or_exit, run_on_runtime};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use serde::{Deserialize, Serialize};

/// Scenario `plain-json`.
async fn plain_json() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

/// Scenario `path-param`.
async fn path_param(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

/// Scenario `http-error`: the status and the `{"detail": ...}` body are
/// written by hand.
async fn http_error(Path(order_id): Path<u32>) -> (StatusCode, Json<Value>) {
    if order_id > 100 {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"detail": "Order not found"})),
        );
    }
    (StatusCode::OK, Json(json!({"order_id": order_id})))
}

/// Scenario `query-params`. The query is read as a map and each parameter
/// converted by hand: `q` required, `skip` and `limit` unsigned with
/// defaults 0 and 10.
async fn query_params(
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let number = |name: &str, default: u32| {
        query.get(name).map_or(Ok(default), |text| {
            text.parse::<u32>()
                .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)
        })
    };
    let q = query.get("q").ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let skip = number("skip", 0)?;
    let limit = number("limit", 10)?;
    Ok(Json(json!({"q": q, "skip": skip, "limit": limit})))
}

/// Scenario `validation`. The query is read as a map and each constraint
/// checked by hand: `q` required, 1 to 50 characters; `limit` unsigned, 1 to
/// 100, default 10.
async fn validation(
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let q = query.get("q").ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    if !(1..=50).contains(&q.chars().count()) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let limit = query.get("limit").map_or(Ok(10), |text| {
        text.parse::<u32>()
            .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)
    })?;
    if !(1..=100).contains(&limit) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok(Json(json!({"q": q, "limit": limit})))
}

/// The body of scenario `json-body`.
#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
    #[serde(default)]
    tags: Vec<String>,
}

/// Scenario `json-body`.
async fn json_body(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

/// A stored user of scenario `response-model`: it holds a password, which
/// the answer must leave out.
struct UserRecord {
    id: u32,
    name: String,
    email: String,
    tags: Vec<String>,
    #[expect(dead_code, reason = "stored with the user, never answered")]
    password: String,
}

impl UserRecord {
    /// The record of user `id`.
    fn find(id: u32) -> Self {
        Self {
            id,
            name: "Ada Lovelace".to_owned(),
            email: "ada@example.com".to_owned(),
            tags: vec!["admin".to_owned(), "math".to_owned()],
            password: "secret".to_owned(),
        }
    }
}

/// The response model of scenario `response-model`.
#[derive(Serialize)]
struct User {
    id: u32,
    name: String,
    email: String,
    tags: Vec<String>,
}

impl From<UserRecord> for User {
    fn from(record: UserRecord) -> Self {
        let UserRecord {
            id,
            name,
            email,
            tags,
            password: _,
        } = record;
        Self {
            id,
            name,
            email,
            tags,
        }
    }
}

/// Scenario `response-model`.
async fn response_model(Path(user_id): Path<u32>) -> Json<User> {
    Json(UserRecord::find(user_id).into())
}

/// Scenario `headers-cookies`. The header and the cookies are read by hand:
/// `x-token` required, then `session` and `theme` required, the last pair of
/// each name winning, over every `Cookie` line.
async fn headers_cookies(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    let token = headers
        .get("x-token")
        .and_then(|value| value.to_str().ok())
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let cookie = |name: &str| {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|line| line.to_str().ok())
            .flat_map(|line| line.split(';'))
            .filter_map(|pair| pair.split_once('='))
            .filter(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim())
            .next_back()
            .ok_or(StatusCode::UNPROCESSABLE_ENTITY)
    };
    let session = cookie("session")?;
    let theme = cookie("theme")?;
    Ok(Json(
        json!({"token": token, "session": session, "theme": theme}),
    ))
}

async fn serve(addr: SocketAddr) -> std::io::Result<()> {
    let router = Router::new()
        .route("/", get(plain_json))
        .route("/items/{item_id}", get(path_param))
        .route("/search", get(query_params))
        .route("/items", post(json_body))
        .route("/users/{user_id}", get(response_model))
        .route("/me", get(headers_cookies))
        .route("/catalog", get(validation))
        .route("/orders/{order_id}", get(http_error));
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, router).await
}

fn main() -> ExitCode {
    let config = config_from_env_or_exit();
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    match run_on_runtime(config.threads, serve(addr)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => {
            eprintln!("bench-axum: cannot serve on {addr}: {error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("bench-axum: cannot start the runtime: {error}");
            ExitCode::FAILURE
        }
    }
}
