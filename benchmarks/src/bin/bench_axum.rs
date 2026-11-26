//! The benchmark app written with plain `axum`: the ceiling RastApi is
//! measured against, since RastApi is a layer on top of it.
//!
//! Every scenario in `benchmarks/run.py` has one route here, one in
//! `bench_rastapi.rs` and one in `fastapi/app.py`, all with the same behavior.

use std::net::SocketAddr;
use std::process::ExitCode;

use axum::extract::Path;
use axum::routing::get;
use axum::{Json, Router};
use rastapi_bench::{config_from_env_or_exit, run_on_runtime};
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// Scenario `plain-json`.
async fn plain_json() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

/// Scenario `path-param`.
async fn path_param(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

async fn serve(addr: SocketAddr) -> std::io::Result<()> {
    let router = Router::new()
        .route("/", get(plain_json))
        .route("/items/{item_id}", get(path_param));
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
