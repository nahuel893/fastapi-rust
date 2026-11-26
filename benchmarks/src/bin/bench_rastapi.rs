//! The benchmark app written with RastApi.
//!
//! Every scenario in `benchmarks/run.py` has one route here, one in
//! `bench_axum.rs` and one in `fastapi/app.py`, all with the same behavior.

use std::net::SocketAddr;
use std::process::ExitCode;

use rastapi::{Json, Path, RastApi};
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

fn main() -> ExitCode {
    let config = config_from_env_or_exit();
    let app = RastApi::new()
        .get("/", plain_json)
        .get("/items/{item_id}", path_param);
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
