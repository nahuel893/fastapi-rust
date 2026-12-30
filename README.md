# fastapi-rust

**The FastAPI developer experience, at Rust speed.** Declare typed routes and get
conversion, validation, error responses and OpenAPI documentation from the
types. Built on [`axum`](https://github.com/tokio-rs/axum).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/speedup-dark.svg">
  <img src="docs/assets/speedup-light.svg" alt="16x the requests per second of FastAPI, validation included: 114,518 against 7,131 on one core" width="100%">
</picture>

| | fastapi-rust | FastAPI | |
|---|---:|---:|---|
| **Requests per second** | **114,518** | 7,131 | **16x** |
| **p99 latency** | **0.9 ms** | 16.2 ms | **18x lower** |
| **Peak memory** | **6 MiB** | 58 MiB | **about 10x less** |
| **Startup** | **3 ms** | 265 ms | **88x faster** |

<sub>One core, `GET` with two validated query parameters. Across the eight scenarios measured the speedup goes from 14x to 18x on one core, and from 9x to 12x on twelve. [All the numbers](#performance).</sub>

## The code

```rust
use fastapi_rust::{FastApi, Json, Path, Schema, ServeError, StatusError, get};
use serde::Serialize;

#[derive(Serialize, Schema)]
struct Item {
    id: u32,
    name: String,
}

#[get("/items/{id}")]
async fn read_item(Path(id): Path<u32>) -> Result<Json<Item>, StatusError<404>> {
    if id > 100 {
        return Err(StatusError::new("Item not found"));
    }
    Ok(Json(Item { id, name: "Widget".to_owned() }))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new().add_route::<read_item>().serve("127.0.0.1:8000").await
}
```

```bash
curl http://127.0.0.1:8000/items/7      # {"id":7,"name":"Widget"}
curl http://127.0.0.1:8000/items/101    # 404 {"detail":"Item not found"}
curl http://127.0.0.1:8000/items/abc    # 422 {"detail":[{"type":"int_parsing","loc":["path","id"],...}]}
curl http://127.0.0.1:8000/openapi.json # the OpenAPI 3.1 document, with the 200, 404 and 422 responses
```

Open <http://127.0.0.1:8000/docs> for the Swagger UI page.

## Why fastapi-rust

- **Fast.** 14 to 18 times FastAPI's requests per second on one core, and on
  average level with `axum` written by hand.
- **Familiar.** `Path`, `Query`, `Header`, `Cookie`, `#[get("/items/{id}")]`,
  `/docs`, and FastAPI's `422` format with Pydantic's error names.
- **One `422` with every error.** Every invalid argument and every invalid
  field of the body, in one answer.
- **Mistakes show up at startup.** A malformed or clashing route is a typed
  error when the app is built, never a panic.
- **Tough.** 20,000 hostile requests, not one 5xx. FastAPI answered 383 of them
  with a 500.
- **Proved.** 1135 tests, and 254 Lean 4 theorems about models of the critical
  algorithms.

## Performance

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/scenarios-dark.svg">
  <img src="docs/assets/scenarios-light.svg" alt="Requests per second on one core in eight scenarios: fastapi-rust serves between 14.1 and 17.7 times the requests of FastAPI" width="100%">
</picture>

The same app is written three times: with fastapi-rust, with plain `axum`, and
with FastAPI on `uvicorn` with `uvloop` and `httptools`. `oha` sends requests
over 64 connections for 10 s after a 3 s warm-up, on the same machine as the
server.

- **Against `axum`:** between 8% below and 5% above in each cell, about the
  difference between two runs. Validation, error collection and documentation
  show no measurable cost per request.
- **On twelve cores:** up to 294,093 requests per second with 8 MiB, against
  31,580 with 735 MiB for FastAPI's twelve workers.
- **What this measures:** the framework. The handlers do almost no work, so an
  app that waits for a database will see a smaller difference.

<details>
<summary><b>Every scenario, on 1 and 12 cores</b></summary>

| Scenario | Cores | fastapi-rust (req/s) | axum (req/s) | FastAPI (req/s) | fastapi-rust vs FastAPI | p99 ms (fastapi-rust / FastAPI) | Peak memory MiB (fastapi-rust / FastAPI) |
|---|---|---|---|---|---|---|---|
| `plain-json` | 1 | 133,252 | 129,389 | 9,462 | 14.08x | 0.768 / 9.040 | 6.1 / 58.3 |
| `plain-json` | 12 | 294,093 | 293,070 | 31,580 | 9.31x | 0.761 / 7.017 | 8.1 / 735.1 |
| `path-param` | 1 | 119,834 | 124,943 | 8,209 | 14.60x | 0.929 / 13.513 | 6.2 / 58.4 |
| `path-param` | 12 | 259,697 | 281,687 | 26,112 | 9.95x | 0.896 / 8.604 | 8.4 / 736.1 |
| `query-params` | 1 | 119,930 | 114,275 | 6,785 | 17.68x | 0.897 / 17.414 | 6.1 / 58.4 |
| `query-params` | 12 | 276,044 | 272,465 | 22,123 | 12.48x | 0.817 / 9.964 | 8.5 / 736.5 |
| `json-body` | 1 | 108,685 | 105,190 | 7,134 | 15.23x | 1.036 / 14.932 | 6.2 / 58.5 |
| `json-body` | 12 | 269,893 | 264,094 | 23,411 | 11.53x | 0.901 / 8.966 | 8.4 / 736.9 |
| `response-model` | 1 | 119,667 | 122,575 | 8,362 | 14.31x | 0.952 / 12.497 | 6.3 / 58.4 |
| `response-model` | 12 | 282,760 | 284,738 | 26,844 | 10.53x | 0.803 / 8.268 | 7.9 / 736.9 |
| `headers-cookies` | 1 | 110,555 | 110,338 | 6,808 | 16.24x | 1.066 / 17.610 | 6.3 / 58.5 |
| `headers-cookies` | 12 | 267,266 | 273,687 | 22,587 | 11.83x | 0.863 / 10.082 | 8.6 / 736.2 |
| `validation` | 1 | 114,518 | 113,784 | 7,131 | 16.06x | 0.914 / 16.231 | 6.1 / 58.3 |
| `validation` | 12 | 275,174 | 274,941 | 23,312 | 11.80x | 0.822 / 9.308 | 8.2 / 735.6 |
| `http-error` | 1 | 122,865 | 127,196 | 7,962 | 15.43x | 0.853 / 13.956 | 6.2 / 58.4 |
| `http-error` | 12 | 284,485 | 288,780 | 24,820 | 11.46x | 0.793 / 9.514 | 8.1 / 736.3 |

</details>

Measured with version 0.1.0, one run per cell, on an AMD Ryzen 5 4600G (12
logical CPUs, 15.5 GiB), Linux 6.18, rustc 1.100.0, Python 3.14.10 and FastAPI
0.165.0. Full output in [docs/benchmarks.md](docs/benchmarks.md), method in
[the benchmark guide](docs/guide/01b-benchmarks.md). To reproduce:

```bash
uv run --project benchmarks/fastapi python benchmarks/run.py
```

## Features

| Feature | Example | Guide |
|---|---|---|
| App and routes; a malformed or clashing route is a typed error when the app is built, never a panic | `hello` | [step 1](docs/guide/01-app-and-routes.md) |
| OpenAPI 3.1 document at `/openapi.json` | `hello` | [step 2](docs/guide/02-openapi.md) |
| `Schema` trait: a type describes itself | | [step 3](docs/guide/03-schema-trait.md) |
| Path parameters, with FastAPI-style `422` errors | `items` | [step 4](docs/guide/04-path-parameters.md) |
| Query parameters, defaults, optional and repeated values | `search` | [step 5](docs/guide/05-query-parameters.md) |
| JSON bodies and named schemas | `json_body` | [step 6](docs/guide/06-json-body.md) |
| `#[derive(Schema)]`: struct schemas generated from the struct and its `serde` attributes | `json_body` | [step 7](docs/guide/07-derive-schema.md) |
| Value constraints (`gt`, `ge`, `lt`, `le`, `min_length`, `max_length`), checked on each request and published in the schema | `validation` | [step 8](docs/guide/08-validation.md) |
| Documented responses and status codes | `responses` | [step 9](docs/guide/09-responses.md) |
| HTTP errors (`HttpError`, `StatusError<CODE>`), FastAPI's `HTTPException` | `errors` | [step 10](docs/guide/10-errors.md) |
| Headers and cookies | `headers_cookies` | [step 11](docs/guide/11-headers-and-cookies.md) |
| Swagger UI at `/docs` | `hello` | [step 12](docs/guide/12-docs.md) |
| Route attributes: `#[get]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]` | `macros` | [step 13](docs/guide/13-route-macros.md) |
| One `422` reporting every argument that failed | any of the above | [step 14](docs/guide/14-error-collection.md) |
| Every error of a JSON body in one `422`, with Pydantic's names; `307` for a trailing slash | `json_body` | [step 15](docs/guide/15-v1-gaps.md) |
| Routers with a prefix, tags and dependencies; route options; enums | `routers` | [step 17](docs/guide/17-routers.md) |
| Dependencies (`Depends`): sub-dependencies, one run per request, cleanup, overrides for tests; shared `State` | [`examples/database`](examples/database) | [step 16](docs/guide/16-dependencies.md) |

Run an example with `cargo run -p fastapi-axum --example <name>`; the database
one with `cargo run` in its directory.

### Dependencies

A transaction per request, committed before the answer is sent:

```rust
#[dependency]
async fn db(State(pool): State<SqlitePool>, cleanup: Cleanup) -> Result<Db, HttpError> {
    let db = Db::begin(&pool).await?;
    let used = db.clone();
    cleanup.add(|outcome| async move {
        match outcome {
            Outcome::Success => used.commit().await,
            Outcome::Failure => used.rollback().await,
        }
    });
    Ok(db)
}

#[get("/notes")]
async fn notes(
    Depends(user): Depends<current_user>,
    Depends(db): Depends<db>,
) -> Result<Json<Vec<Note>>, HttpError> {
    db.notes_of(user).await
}
```

If the commit fails, the client gets the error and not a `200`.

### Routers

```rust
/// Lists the users.
#[get("", summary = "Everybody")]
async fn list_users() -> Json<Vec<User>> { /* ... */ }

fn users() -> ApiRouter {
    ApiRouter::new()
        .prefix("/users")
        .tag("users")
        .depends::<current_user>()
        .add_route::<list_users>()
}

FastApi::new().include_router(ApiRouter::new().prefix("/v1").include_router(users()))
```

## Status

Version 0.3.0: the v1 roadmap is complete, and dependencies and routers are
in. It is not published on crates.io: use the crates from this repository. The
crate named `fastapi-rust` there is another project, so the package of this one
is `fastapi-axum`; the code still says `use fastapi_rust::...`.

Not there yet: security helpers, middleware helpers, constraints as derive
attributes, generic structs and enums with data in `#[derive(Schema)]`.

## Reliability

Both frameworks serve the same 13 routes and get four attacks in a row. After
each one, their ordinary requests must still succeed.

| Attack | fastapi-rust | FastAPI |
|---|---|---|
| 20,000 damaged requests | **no 5xx** | 383 answered 500 |
| 19 kinds of bytes that are not valid HTTP | no 5xx, no hang | no 5xx, no hang |
| 2,000 clients that leave halfway | no descriptor leaked | no descriptor leaked |
| 60 s of constant load per route | memory flat at 7.0 MB | memory flat at 83.1 MB |

Measured with version 0.1.0 on the machine above. Every table is in
[docs/reliability.md](docs/reliability.md).

## Conformance with FastAPI

[rust-anything](https://github.com/erkamyaman/rust-anything) recorded what a
FastAPI app answers to 599 requests, half of them edge cases, and replayed them
against the same app written with fastapi-rust. **496 of 599 answers (82.8%) are
identical**: status, headers and body, byte for byte.

The other 103 are explained one by one in
[docs/conformance.md](docs/conformance.md). In 5 of them FastAPI answers 500; in
the rest fastapi-rust is stricter or follows HTTP or JSON more closely by
design. The ones you are most likely to meet:

- `1.0` is not an integer and `"5"` in a JSON body is not a number: both get a `422`.
- A JSON body without `Content-Type: application/json` gets a `415`, not a `422`.
- A `GET` route also answers `HEAD`.

## Tests and proofs

`cargo test --workspace` runs 1135 tests. Clippy runs in pedantic mode with
`unwrap`, `expect` and `panic` denied, and `unsafe` is forbidden. The critical
algorithms are also modelled in [Lean 4](https://lean-lang.org/), with 254
theorems that build with no `sorry` and no axioms of our own.

<details>
<summary><b>What is proved</b></summary>

| | Algorithm | Property proved | File |
|---|---|---|---|
| C1 | Path template parsing | Parsing then printing returns the original template; malformed templates are rejected | `PathTemplate.lean` |
| C2 | Route registry | A (method, path) pair is registered at most once; the OpenAPI output does not depend on registration order | `Registry.lean` |
| C3 | Schema component collection | It terminates on recursive types; every reference points to a definition that exists; two types never share a name | `SchemaComponents.lean` |
| C4 | Constraint checking | An accepted value satisfies every constraint; every violated constraint is reported exactly once | `Constraints.lean` |
| C5 | Validator and schema agree | A value is accepted exactly when it conforms to the JSON Schema published for it | `Constraints.lean` |
| C6 | Error locations | Every reported `loc` is a real path into the input | `ErrorLoc.lean` |
| C7 | Cookie header parsing | Never fails on arbitrary input; parsing a serialized cookie list returns the same list | `Cookie.lean` |
| C8 | Collection of argument rejections | The handler runs exactly when every argument was read; otherwise every validation error is reported, in argument order | `Collect.lean` |
| C9 | Errors of a JSON body | An error is reported exactly when the body does not conform to the schema, at a real location | `BodyErrors.lean` |
| C10 | Trailing slash redirect | The target always has a route, so a redirect never leads to another | `Redirect.lean` |
| C11 | Dependency resolution | No dependency runs twice in a request, and each runs after the ones it needs | `Dependencies.lean` |
| C12 | Cleanup | Every cleanup runs once, the last added first; a success is answered only if all succeed | `Cleanup.lean` |
| C13 | Joining a prefix and a path | The whole path has the segments of both; it is refused only for a repeated name or too many parameters | `Routers.lean` |
| C14 | Router inheritance | Every route comes out once, with what exactly the routers around it set, from the outside in | `Routers.lean` |

The files are in `proofs/FastapiRustProofs/`. A proof is about the Lean model;
property tests tie each model to the Rust code. C4 and C5 are proved for
integers and text lengths; floating-point constraints are tested, not proved.

</details>

## Documentation

- [Guide](docs/guide/): one chapter per roadmap step, explaining what was built
  and the concept behind it.
- [Design and roadmap](docs/superpowers/specs/2026-11-25-rastapi-v1-design.md)
- [Proofs](proofs/): the Lean 4 models and their theorems.
- [Benchmarks](docs/benchmarks.md), [reliability](docs/reliability.md) and
  [conformance](docs/conformance.md) reports.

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

The benchmarks need [`uv`](https://docs.astral.sh/uv/) and
[`oha`](https://github.com/hatoo/oha); the conformance replay needs
[`rust-anything`](https://github.com/erkamyaman/rust-anything).

`python3 benchmarks/readme_charts.py` redraws the charts of this page from
`docs/benchmarks.md`.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
