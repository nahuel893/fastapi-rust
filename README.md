# RastApi

A FastAPI-like web framework for Rust, built on [`axum`](https://github.com/tokio-rs/axum).

The goal is the developer experience of FastAPI: declare typed routes and get
conversion, validation, error responses and OpenAPI documentation from the
types.

## Status

Pre-release. The app registers routes and serves them; typed parameters,
validation and OpenAPI are the next steps of the roadmap.

## Quick start

```rust
use rastapi::{Json, RastApi};
use serde_json::{Value, json};

async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    RastApi::new().get("/", root).serve("127.0.0.1:8000").await
}
```

```bash
cargo run -p rastapi --example hello
curl http://127.0.0.1:8000/
# {"message":"Hello World"}
```

## Documentation

- [Design and roadmap](docs/superpowers/specs/2026-11-25-rastapi-v1-design.md)
- [Guide](docs/guide/): one chapter per roadmap step, explaining what was built
  and the concept behind it.

## Development

Every change must pass the four quality gates:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```
