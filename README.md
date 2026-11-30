# fastapi-rust

A FastAPI-like web framework for Rust, built on [`axum`](https://github.com/tokio-rs/axum).

The goal is the developer experience of FastAPI: declare typed routes and get
conversion, validation, error responses and OpenAPI documentation from the
types.

## Status

Pre-release. The app checks and registers routes, serves them, publishes an
OpenAPI 3.1 document listing them at `/openapi.json`, and serves interactive
Swagger UI documentation drawn from it at `/docs`. A malformed or
clashing route is a typed error reported when the app is built, never a panic.
Typed inputs are converted, answered with FastAPI-style `422` errors when
invalid, and documented: path parameters (`Path<T>`), query parameters
(`Query<T>`), headers and cookies (`Header<T>`, `Cookie<T>`) and JSON bodies
(`Json<T>`). Return types document their responses and status codes
(`Json<T>`, `Status<CODE, T>`, `Result<T, E>`), and structs are published once
under `components.schemas`. `#[derive(Schema)]`, validation constraints and
custom errors are the next steps of the roadmap.

## Quick start

```rust
use fastapi_rust::{FastApi, Json, ServeError};
use serde_json::{Value, json};

async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new().get("/", root).serve("127.0.0.1:8000").await
}
```

```bash
cargo run -p fastapi-rust --example hello
curl http://127.0.0.1:8000/
# {"message":"Hello World"}
curl http://127.0.0.1:8000/openapi.json
# {"openapi":"3.1.0","info":{"title":"fastapi-rust","version":"0.1.0"},"paths":{"/":{"get":{"responses":{"200":{"description":"Successful Response","content":{"application/json":{"schema":{}}}}}}}}}
```

Open <http://127.0.0.1:8000/docs> in a browser for the Swagger UI page. Its
assets load from a CDN, so it needs network access; see
[step 12 of the guide](docs/guide/12-docs.md).

### Path parameters

```rust
use fastapi_rust::{FastApi, Json, Path, ServeError};
use serde_json::{Value, json};

async fn read_item(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .get("/items/{item_id}", read_item)
        .serve("127.0.0.1:8000")
        .await
}
```

```bash
cargo run -p fastapi-rust --example items
curl http://127.0.0.1:8000/items/42
# {"item_id":42}
curl http://127.0.0.1:8000/items/abc
# {"detail":[{"type":"int_parsing","loc":["path","item_id"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"abc"}]}
```

See [step 4 of the guide](docs/guide/04-path-parameters.md) for how handler
arguments describe themselves, and how to write your own extractor.

### More inputs and outputs

Each has a runnable example in `crates/fastapi-rust/examples/` and a guide chapter:

| Feature | Example | Guide |
|---|---|---|
| Query parameters, defaults, optional and repeated values | `search` | [step 5](docs/guide/05-query-parameters.md) |
| JSON bodies and named schemas | `json_body` | [step 6](docs/guide/06-json-body.md) |
| Documented responses and status codes | `responses` | [step 9](docs/guide/09-responses.md) |
| Headers and cookies | `headers_cookies` | [step 11](docs/guide/11-headers-and-cookies.md) |
| One `422` reporting every argument that failed | any of the above | [step 14](docs/guide/14-error-collection.md) |

## Documentation

- [Design and roadmap](docs/superpowers/specs/2026-11-25-rastapi-v1-design.md)
- [Guide](docs/guide/): one chapter per roadmap step, explaining what was built
  and the concept behind it.
- [Proofs](proofs/): Lean 4 models of the critical algorithms and their
  theorems. See [step 2 of the guide](docs/guide/02-openapi.md) for what they
  guarantee.

## Development

Every change must pass the four quality gates:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

The proofs need [Lean 4](https://lean-lang.org/) through `elan`; the
toolchain is pinned in `proofs/lean-toolchain`. They must build with no
`sorry`:

```bash
cd proofs && lake build
```
