//! The conformance app written with fastapi-rust.
//!
//! `conformance/app.py` is the same app written with FastAPI, and is the
//! reference: the requests of `conformance/cases.py` are recorded against it
//! and replayed against this binary. Every route here mirrors one there, with
//! the closest Rust type for each Python one (`int` is `i64`, `float` is
//! `f64`).
//!
//! Routes are declared with the route attributes of step 13 and return the
//! errors of step 10, so the replay also covers both.

use std::net::SocketAddr;
use std::process::ExitCode;

use axum::http::{HeaderName, HeaderValue, StatusCode};
use fastapi_rust::{
    At, Constrainable, Constraints, Cookie, Definitions, ErrorDetail, FastApi, Field, FromParam,
    Header, HttpError, Json, JsonSchema, Measure, NoContent, ObjectSchema, ParamError, ParamValues,
    Params, Path, Query, Schema, Status, StatusError, delete, get, post, put,
};
use fastapi_rust_bench::{config_from_env_or_exit, run_on_runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[get("/")]
async fn plain_json() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[get("/items/{item_id}")]
async fn path_param(Path(item_id): Path<i64>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

struct Search {
    q: String,
    skip: i64,
    limit: i64,
}

impl Params for Search {
    type Values = (String, i64, i64);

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

#[get("/search")]
async fn query_params(Query(search): Query<Search>) -> Json<Value> {
    Json(json!({"q": search.q, "skip": search.skip, "limit": search.limit}))
}

#[derive(Serialize, Deserialize, Schema)]
struct Item {
    name: String,
    price: f64,
    #[serde(default)]
    tags: Vec<String>,
}

#[post("/items")]
async fn json_body(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

#[derive(Serialize, Schema)]
struct User {
    id: i64,
    name: String,
    email: String,
    tags: Vec<String>,
}

#[get("/users/{user_id}")]
async fn response_model(Path(user_id): Path<i64>) -> Json<User> {
    Json(User {
        id: user_id,
        name: "Ada Lovelace".to_owned(),
        email: "ada@example.com".to_owned(),
        tags: vec!["admin".to_owned(), "math".to_owned()],
    })
}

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

#[get("/me")]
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

struct Catalog {
    q: String,
    limit: i64,
}

impl Params for Catalog {
    type Values = (String, i64);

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

#[get("/catalog")]
async fn validation(Query(catalog): Query<Catalog>) -> Json<Value> {
    Json(json!({"q": catalog.q, "limit": catalog.limit}))
}

#[derive(Serialize, Deserialize)]
struct Product {
    name: String,
    price: f64,
    #[serde(default = "Product::default_quantity")]
    quantity: i64,
    #[serde(default)]
    description: Option<String>,
}

impl Product {
    fn default_quantity() -> i64 {
        1
    }

    fn name_rules() -> Constraints {
        Constraints::new().min_length(1).max_length(20)
    }

    fn price_rules() -> Constraints {
        Constraints::new().gt(0)
    }

    fn quantity_rules() -> Constraints {
        Constraints::new().ge(0).le(1000)
    }
}

impl Schema for Product {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Product")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Product", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required(
                        "name",
                        Self::name_rules().apply(definitions.schema_of::<String>()),
                    )
                    .required(
                        "price",
                        Self::price_rules().apply(definitions.schema_of::<f64>()),
                    )
                    .optional(
                        "quantity",
                        Self::quantity_rules().apply(definitions.schema_of::<i64>()),
                    )
                    .optional("description", definitions.schema_of::<Option<String>>()),
            )
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::name_rules().check(&self.name, at.key("name"), errors);
        Self::price_rules().check(&self.price, at.key("price"), errors);
        Self::quantity_rules().check(&self.quantity, at.key("quantity"), errors);
    }
}

#[post("/products")]
async fn create_product(Json(product): Json<Product>) -> Status<201, Json<Product>> {
    Status(Json(product))
}

/// An item id: an integer of at least 1.
struct ItemId(i64);

impl ItemId {
    fn rules() -> Constraints {
        Constraints::new().ge(1)
    }
}

impl Schema for ItemId {
    fn schema() -> JsonSchema {
        Self::rules().apply(i64::schema())
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::rules().check(&self.0, at, errors);
    }
}

impl FromParam for ItemId {
    fn from_param(text: &str) -> Result<Self, ParamError> {
        i64::from_param(text).map(Self)
    }
}

impl Constrainable for ItemId {
    fn measure(&self) -> Measure<'_> {
        self.0.measure()
    }
}

#[derive(Serialize, Schema)]
struct Stored {
    item_id: i64,
    item: Item,
}

#[put("/items/{item_id}")]
async fn replace_item(Path(item_id): Path<ItemId>, Json(item): Json<Item>) -> Json<Stored> {
    Json(Stored {
        item_id: item_id.0,
        item,
    })
}

#[delete("/items/{item_id}")]
async fn delete_item(Path(item_id): Path<i64>) -> Result<NoContent, StatusError<404>> {
    if item_id > 100 {
        return Err(StatusError::new("Item not found").with_header(
            HeaderName::from_static("x-error"),
            HeaderValue::from_static("missing"),
        ));
    }
    Ok(Status(()))
}

#[get("/orders/{order_id}")]
async fn read_order(Path(order_id): Path<i64>) -> Result<Json<Value>, HttpError> {
    if order_id == 0 {
        return Err(HttpError::new(
            StatusCode::FORBIDDEN,
            "Order zero is reserved",
        ));
    }
    if order_id > 100 {
        return Err(HttpError::new(StatusCode::NOT_FOUND, "Order not found"));
    }
    Ok(Json(json!({"order_id": order_id, "status": "shipped"})))
}

/// One optional parameter; the field name is the parameter name.
macro_rules! optional_param {
    ($type:ident, $name:literal) => {
        struct $type(Option<String>);

        impl Params for $type {
            type Values = (Option<String>,);

            fn fields() -> <Self::Values as ParamValues>::Fields {
                (Field::new($name),)
            }

            fn from_values((value,): Self::Values) -> Self {
                Self(value)
            }
        }
    };
}

optional_param!(OptionalQ, "q");
optional_param!(OptionalTrace, "x-trace");
optional_param!(OptionalSession, "session");

#[get("/optional")]
async fn optional_parameters(
    Query(q): Query<OptionalQ>,
    Header(trace): Header<OptionalTrace>,
    Cookie(session): Cookie<OptionalSession>,
) -> Json<Value> {
    Json(json!({"q": q.0, "trace": trace.0, "session": session.0}))
}

struct Ratio(f64);

impl Params for Ratio {
    type Values = (f64,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("ratio").default(1.0),)
    }

    fn from_values((ratio,): Self::Values) -> Self {
        Self(ratio)
    }
}

#[get("/flags/{flag}")]
async fn bool_path(Path(flag): Path<bool>, Query(ratio): Query<Ratio>) -> Json<Value> {
    Json(json!({"flag": flag, "ratio": ratio.0}))
}

fn main() -> ExitCode {
    let config = config_from_env_or_exit();
    let app = FastApi::new()
        .add_route::<plain_json>()
        .add_route::<path_param>()
        .add_route::<query_params>()
        .add_route::<json_body>()
        .add_route::<response_model>()
        .add_route::<headers_cookies>()
        .add_route::<validation>()
        .add_route::<create_product>()
        .add_route::<replace_item>()
        .add_route::<delete_item>()
        .add_route::<read_order>()
        .add_route::<optional_parameters>()
        .add_route::<bool_path>();
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    match run_on_runtime(config.threads, app.serve(addr)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => {
            eprintln!("conformance: cannot serve on {addr}: {error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("conformance: cannot start the runtime: {error}");
            ExitCode::FAILURE
        }
    }
}
