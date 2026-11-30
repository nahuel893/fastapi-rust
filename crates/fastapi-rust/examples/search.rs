//! The FastAPI "query parameters" app, in fastapi-rust.
//!
//! Run it with `cargo run -p fastapi-rust --example search`, then try
//! <http://127.0.0.1:8000/search?q=rust&limit=25>,
//! <http://127.0.0.1:8000/search?q=rust&tags=web&tags=async&sort=name>,
//! <http://127.0.0.1:8000/search?limit=ten> (a `422` answer listing both
//! problems) and the OpenAPI document at <http://127.0.0.1:8000/openapi.json>.

use fastapi_rust::{FastApi, Field, Json, ParamValues, Params, Query, ServeError};
use serde_json::{Value, json};

/// The query parameters of `/search`.
struct Search {
    q: String,
    skip: u32,
    limit: u32,
    tags: Vec<String>,
    sort: Option<String>,
}

impl Params for Search {
    type Values = (String, u32, u32, Vec<String>, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("q"),
            Field::new("skip").default(0),
            Field::new("limit").default(10),
            Field::new("tags"),
            Field::new("sort"),
        )
    }

    fn from_values((q, skip, limit, tags, sort): Self::Values) -> Self {
        Self {
            q,
            skip,
            limit,
            tags,
            sort,
        }
    }
}

async fn search(Query(search): Query<Search>) -> Json<Value> {
    Json(json!({
        "q": search.q,
        "skip": search.skip,
        "limit": search.limit,
        "tags": search.tags,
        "sort": search.sort,
    }))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .title("Search API")
        .get("/search", search)
        .serve("127.0.0.1:8000")
        .await
}
