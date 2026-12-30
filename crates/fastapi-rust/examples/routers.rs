//! Routers, FastAPI's `APIRouter`: users and items, each with its prefix and
//! its tag, under `/v1` and behind a token.
//!
//! Run it with `cargo run -p fastapi-axum --example routers`, then try:
//!
//! ```text
//! curl http://127.0.0.1:8000/v1/users                         # 422: no token
//! curl -H 'x-token: secret' http://127.0.0.1:8000/v1/users
//! curl -H 'x-token: secret' http://127.0.0.1:8000/v1/users/3
//! curl -H 'x-token: secret' 'http://127.0.0.1:8000/v1/items?color=green'
//! curl -H 'x-token: secret' 'http://127.0.0.1:8000/v1/items?color=blue'  # 422
//! curl -X DELETE -H 'x-token: secret' http://127.0.0.1:8000/v1/items/3   # 403
//! ```
//!
//! and open <http://127.0.0.1:8000/docs>, where the routes are in groups.

use fastapi_rust::{
    ApiRouter, FastApi, Field, Header, Json, ParamValues, Params, Path, Query, Schema, ServeError,
    StatusError, delete, dependency, get,
};
use serde::{Deserialize, Serialize};

/// The `x-token` header.
struct Token(String);

impl Params for Token {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values((token,): Self::Values) -> Self {
        Self(token)
    }
}

/// Runs before every route under `/v1`.
#[dependency]
async fn signed_in(Header(Token(token)): Header<Token>) -> Result<(), StatusError<401>> {
    if token == "secret" || token == "admin" {
        Ok(())
    } else {
        Err(StatusError::new("Invalid token"))
    }
}

/// Runs before one route only.
#[dependency]
async fn admin(Header(Token(token)): Header<Token>) -> Result<(), StatusError<403>> {
    if token == "admin" {
        Ok(())
    } else {
        Err(StatusError::new("Only for administrators"))
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Schema)]
#[serde(rename_all = "lowercase")]
enum Color {
    Red,
    Green,
}

#[derive(Serialize, Schema)]
struct Item {
    id: u32,
    color: Color,
}

/// The `color` query parameter.
struct Filter(Option<Color>);

impl Params for Filter {
    type Values = (Option<Color>,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("color"),)
    }

    fn from_values((color,): Self::Values) -> Self {
        Self(color)
    }
}

/// Lists the users.
///
/// This comment is the description of the route in `/docs`.
#[get("")]
async fn list_users() -> Json<Vec<String>> {
    Json(vec!["ada".to_owned(), "grace".to_owned()])
}

#[get("/{id}", summary = "One user")]
async fn read_user(Path(id): Path<u32>) -> String {
    format!("user {id}")
}

/// Lists the items, of one color or of all.
#[get("")]
async fn list_items(Query(Filter(color)): Query<Filter>) -> Json<Vec<Item>> {
    let all = [(1, Color::Red), (2, Color::Green), (3, Color::Green)];
    let items = all.into_iter().map(|(id, color)| Item { id, color });
    Json(
        items
            .filter(|item| color.is_none_or(|color| item.color == color))
            .collect(),
    )
}

#[delete("/{id}", tags = ["admin"], dependencies = [admin])]
async fn delete_item(Path(id): Path<u32>) -> String {
    format!("deleted item {id}")
}

fn users() -> ApiRouter {
    ApiRouter::new()
        .prefix("/users")
        .tag("users")
        .add_route::<list_users>()
        .add_route::<read_user>()
}

fn items() -> ApiRouter {
    ApiRouter::new()
        .prefix("/items")
        .tag("items")
        .add_route::<list_items>()
        .add_route::<delete_item>()
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    let v1 = ApiRouter::new()
        .prefix("/v1")
        .depends::<signed_in>()
        .include_router(users())
        .include_router(items());
    FastApi::new()
        .title("Routers")
        .include_router(v1)
        .serve("127.0.0.1:8000")
        .await
}
