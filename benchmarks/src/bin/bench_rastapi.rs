//! The benchmark app written with RastApi.
//!
//! Every scenario in `benchmarks/run.py` has one route here, one in
//! `bench_axum.rs` and one in `fastapi/app.py`, all with the same behavior.

use std::net::SocketAddr;
use std::process::ExitCode;

use rastapi::{Field, Json, ParamValues, Params, Path, Query, RastApi};
use rastapi_bench::{config_from_env_or_exit, run_on_runtime};
use serde_json::{Value, json};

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

fn main() -> ExitCode {
    let config = config_from_env_or_exit();
    let app = RastApi::new()
        .get("/", plain_json)
        .get("/items/{item_id}", path_param)
        .get("/search", query_params);
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    match run_on_runtime(config.threads, app.serve(addr)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => {
            eprintln!("bench-rastapi: cannot serve on {addr}: {error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("bench-rastapi: cannot start the runtime: {error}");
            ExitCode::FAILURE
        }
    }
}
