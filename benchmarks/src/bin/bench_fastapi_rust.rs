//! The benchmark app written with fastapi-rust.
//!
//! Every scenario in `benchmarks/run.py` has one route here, one in
//! `bench_axum.rs` and one in `fastapi/app.py`, all with the same behavior.

use std::net::SocketAddr;
use std::process::ExitCode;

use fastapi_rust::{
    Cookie, FastApi, Field, Header, Json, ParamValues, Params, Path, Query, StatusError,
};
use fastapi_rust_bench::{config_from_env_or_exit, run_on_runtime};
use serde_json::{Value, json};

use fastapi_rust::{Definitions, JsonSchema, ObjectSchema, Schema};
use serde::{Deserialize, Serialize};

/// Scenario `plain-json`.
async fn plain_json() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

/// Scenario `path-param`.
async fn path_param(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

/// The parameters of scenario `query-params`.
struct Search {
    q: String,
    skip: u32,
    limit: u32,
}

impl Params for Search {
    type Values = (String, u32, u32);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("q"),
            Field::new("skip").default(0),
            Field::new("limit").default(10),
        )
    }

    fn from_values((q, skip, limit): Self::Values) -> Self {
        Self { q, skip, limit }
    }
}

/// Scenario `query-params`.
async fn query_params(Query(search): Query<Search>) -> Json<Value> {
    Json(json!({"q": search.q, "skip": search.skip, "limit": search.limit}))
}

/// The parameters of scenario `validation`.
struct Catalog {
    q: String,
    limit: u32,
}

impl Params for Catalog {
    type Values = (String, u32);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("q").min_length(1).max_length(50),
            Field::new("limit").default(10).ge(1).le(100),
        )
    }

    fn from_values((q, limit): Self::Values) -> Self {
        Self { q, limit }
    }
}

/// Scenario `validation`.
async fn validation(Query(catalog): Query<Catalog>) -> Json<Value> {
    Json(json!({"q": catalog.q, "limit": catalog.limit}))
}

/// The body of scenario `json-body`.
#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
    #[serde(default)]
    tags: Vec<String>,
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .required("price", definitions.schema_of::<f64>())
                    .optional("tags", definitions.schema_of::<Vec<String>>()),
            )
        });
    }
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

impl Schema for User {
    fn schema() -> JsonSchema {
        JsonSchema::reference("User")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("User", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("id", definitions.schema_of::<u32>())
                    .required("name", definitions.schema_of::<String>())
                    .required("email", definitions.schema_of::<String>())
                    .required("tags", definitions.schema_of::<Vec<String>>()),
            )
        });
    }
}

/// Scenario `response-model`.
async fn response_model(Path(user_id): Path<u32>) -> Json<User> {
    Json(UserRecord::find(user_id).into())
}

/// The header of scenario `headers-cookies`.
struct Token {
    token: String,
}

impl Params for Token {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values((token,): Self::Values) -> Self {
        Self { token }
    }
}

/// The cookies of scenario `headers-cookies`.
struct Session {
    session: String,
    theme: String,
}

impl Params for Session {
    type Values = (String, String);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("session"), Field::new("theme"))
    }

    fn from_values((session, theme): Self::Values) -> Self {
        Self { session, theme }
    }
}

/// Scenario `headers-cookies`.
async fn headers_cookies(
    Header(token): Header<Token>,
    Cookie(session): Cookie<Session>,
) -> Json<Value> {
    Json(json!({
        "token": token.token,
        "session": session.session,
        "theme": session.theme,
    }))
}

/// Scenario `http-error`.
async fn http_error(Path(order_id): Path<u32>) -> Result<Json<Value>, StatusError<404>> {
    if order_id > 100 {
        return Err(StatusError::new("Order not found"));
    }
    Ok(Json(json!({"order_id": order_id})))
}

fn main() -> ExitCode {
    let config = config_from_env_or_exit();
    let app = FastApi::new()
        .get("/", plain_json)
        .get("/items/{item_id}", path_param)
        .get("/search", query_params)
        .post("/items", json_body)
        .get("/users/{user_id}", response_model)
        .get("/me", headers_cookies)
        .get("/catalog", validation)
        .get("/orders/{order_id}", http_error);
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    match run_on_runtime(config.threads, app.serve(addr)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => {
            eprintln!("bench-fastapi-rust: cannot serve on {addr}: {error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("bench-fastapi-rust: cannot start the runtime: {error}");
            ExitCode::FAILURE
        }
    }
}
