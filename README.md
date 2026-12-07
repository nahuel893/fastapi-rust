# fastapi-rust

A FastAPI-like web framework for Rust, built on [`axum`](https://github.com/tokio-rs/axum).

The goal is the developer experience of FastAPI: declare typed routes and get
conversion, validation, error responses and OpenAPI documentation from the
types.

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

## Status

Version 0.1.0: the v1 roadmap is complete. It is not published on crates.io.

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

Run an example with `cargo run -p fastapi-rust --example <name>`.

Not in v1: route options (`tags`, `summary`), dependencies, routers with a
prefix, middleware helpers, constraints as derive attributes, enums and generic
structs in `#[derive(Schema)]`. The differences with FastAPI found by the
conformance run are listed [below](#conformance-with-fastapi).

## Results

Everything below was measured on one machine: AMD Ryzen 5 4600G with Radeon Graphics, 12 logical CPUs, 15.5 GiB, Linux 6.18.63-3-MANJARO, rustc 1.100.0, Python 3.14.10, FastAPI 0.165.0. Each section names the
command that produced it and the file with the full output.

### Tests and proofs

| Check | Result |
|---|---|
| `cargo test --workspace` | 903 tests pass |
| `cargo clippy --workspace --all-targets -- -D warnings` (pedantic, `unwrap`, `expect` and `panic` denied, `unsafe` forbidden) | clean |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | clean |
| `cd proofs && lake build` (Lean 4, no `sorry`, no axioms) | 204 theorems build |

The proofs cover the critical algorithms, as models written in Lean next to the
Rust code:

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

The files are in `proofs/FastapiRustProofs/`. A proof is about the Lean model; property tests tie each model to the Rust
code. C4 and C5 are proved for integers and text lengths; floating-point
constraints are tested, not proved.

### Performance

`uv run --project benchmarks/fastapi python benchmarks/run.py`; full output with
every latency percentile in [docs/benchmarks.md](docs/benchmarks.md), method in
[the benchmark guide](docs/guide/01b-benchmarks.md).

The same app is written three times: with fastapi-rust, with plain `axum` (the
floor: what the framework costs on top of it), and with FastAPI on `uvicorn`
with `uvloop` and `httptools`. `oha` sends requests over 64 connections for
10 s after a 3 s warm-up, on the same machine as the server. Each cell is one
run.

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

Reading it: fastapi-rust is between 8% below and 5% above hand-written
`axum`, with no scenario where it is consistently slower. One run per cell
varies by that much (in an earlier run the cell 8% below, `path-param` on 12
cores, was 0.6% below), so validation, error collection and documentation show no measurable
cost per request. Against FastAPI it serves 14 to 18 times the requests on
one core and 9 to 12 times on twelve, with under a tenth of the p99 latency and
about a tenth of the memory on one core.

### Reliability

`uv run --project benchmarks/fastapi python benchmarks/reliability.py`; full
output in [docs/reliability.md](docs/reliability.md).

Both frameworks serve the conformance app (13 routes) as one process, and get
four attacks in a row. After each one the app's 19 ordinary requests are sent
again and must succeed.

#### Hostile requests

20000 damaged requests, each on its own connection. Anything but a complete 2xx, 3xx
or 4xx answer is a failure of the server.

| App | 2xx | 3xx | 4xx | 5xx | Closed without answer | Timeout | Other | Ordinary requests failing afterwards |
|---|---|---|---|---|---|---|---|---|
| fastapi-rust | 5587 | 0 | 14413 | 0 | 0 | 0 | 0 | 0 |
| FastAPI | 6342 | 211 | 13064 | 383 | 0 | 0 | 0 | 0 |

Status codes received:

- fastapi-rust: 200: 5343, 201: 165, 204: 79, 403: 35, 404: 475, 405: 3481, 413: 26, 415: 227, 422: 10169
- FastAPI: 200: 6005, 201: 257, 204: 80, 307: 211, 400: 1100, 403: 34, 404: 402, 405: 3540, 422: 7988, 500: 383

#### Broken protocol

Bytes that are not HTTP. `closed` means the server closed the connection without answering,
which is a valid reaction; a 5xx or a timeout is not.

| Input | fastapi-rust | FastAPI |
|---|---|---|
| lowercase method and no target | 400 | 400 |
| no HTTP version | 400 | 200 |
| unknown HTTP version | 400 | 400 |
| binary garbage | 400 | 400 |
| space in the target | 400 | 400 |
| NUL in the target | 400 | 400 |
| header without a colon | 400 | 400 |
| NUL in a header value | 400 | 400 |
| bare LF line endings | 200 | 400 |
| target of 100 kB | 414 | 400 |
| header of 100 kB | 200 | 200 |
| 2000 headers | 431 | 200 |
| negative Content-Length | 400 | 400 |
| text Content-Length | 400 | 400 |
| two Content-Length values | 400 | 400 |
| invalid chunk size | 415 | 400 |
| unknown transfer encoding | 400 | 400 |
| TLS client hello | 400 | 400 |
| HTTP/2 preface | closed | 400 |

#### Abandoned connections

2000 clients send part of a request and leave, half of them with a reset.

| App | Open descriptors before | Open descriptors after | Connections refused | Ordinary requests failing afterwards |
|---|---|---|---|---|
| fastapi-rust | 7 | 7 | 0 | 0 |
| FastAPI | 14 | 14 | 0 | 0 |

#### Soak

60 s of constant load per route with 64 connections. Memory is the resident
set of the server: after a fifth of the run, and at its end.

| App | Route | Requests | Wrong status | Transport errors | Requests/s | p99 (ms) | Memory early (MB) | Memory end (MB) |
|---|---|---|---|---|---|---|---|---|
| fastapi-rust | `GET /catalog?q=rust&limit=25` (200) | 6708015 | 0 | 0 | 111,798 | 0.95 | 7.0 | 7.0 |
| fastapi-rust | `GET /catalog?q=&limit=0` (422) | 4535915 | 0 | 0 | 75,596 | 1.35 | 7.0 | 7.0 |
| fastapi-rust | `GET /orders/101` (404) | 7267198 | 0 | 0 | 121,115 | 0.84 | 7.0 | 7.0 |
| FastAPI | `GET /catalog?q=rust&limit=25` (200) | 411912 | 0 | 0 | 6,864 | 14.88 | 83.1 | 83.1 |
| FastAPI | `GET /catalog?q=&limit=0` (422) | 327239 | 0 | 0 | 5,453 | 21.02 | 83.1 | 83.1 |
| FastAPI | `GET /orders/101` (404) | 463049 | 0 | 0 | 7,716 | 12.55 | 83.1 | 83.1 |

#### Summary

| App | Verdict | Failures |
|---|---|---|
| fastapi-rust | pass | none |
| FastAPI | fail | 383 hostile requests answered 5xx |

Reading it: fastapi-rust answered every hostile request with a complete 2xx or
4xx. FastAPI answered 383 of them with 500; the conformance run below
shows two causes (it accepts `inf` and `nan` as floats and a lone surrogate
inside a JSON string, then fails writing the answer). Neither server hung,
leaked a descriptor, grew in memory or died. The script exits with an error if
fastapi-rust fails any of these checks.

### Conformance with FastAPI

`rust-anything app replay`; method, every difference and how to reproduce it in
[docs/conformance.md](docs/conformance.md).

fastapi-rust is not a translation of FastAPI's source, so what is compared is
behavior: [rust-anything](https://github.com/erkamyaman/rust-anything) recorded
what the FastAPI app answers to 599 requests (299 written for this project, 300
edge cases the tool adds) and replayed them against the fastapi-rust app,
comparing status, headers and body byte for byte.

Identical answers: 448 of 599 (74.8%).

| Difference | Cases | Kind | What differs | Example |
|---|---|---|---|---|
| `fastapi-500` | 5 | FastAPI fails | FastAPI answers 500 (a lone surrogate in a JSON string; `inf` or `nan` it accepted as a `float` and then cannot write as JSON). fastapi-rust answers 422. | `body-014` |
| `lax-number-text` | 51 | by design | Pydantic's lax mode accepts number text that fastapi-rust rejects with 422: `1.0` and `-0.0` as integers, digit separators (`1_000`), surrounding spaces, integers outside `i64` (Python integers have no bound), and `1e400`, `inf` and `nan` as floats. | `path-012` |
| `lax-json` | 9 | by design | Pydantic's lax mode and Python's JSON reader accept bodies that fastapi-rust rejects with 422: a string or a boolean where a number is expected, `1.0` for an integer, a repeated key, the non-standard `NaN`, a number that overflows a double, a leading byte order mark. | `body-010` |
| `error-type-names` | 19 | not implemented | Same status and same error locations; the `type` and `msg` of a body type error are `value_error` and serde's message, where Pydantic has one type per case (`string_type`, `float_parsing`, ...). | `body-004` |
| `first-body-error-only` | 23 | not implemented | A body with several missing or mistyped fields: FastAPI lists every one, fastapi-rust lists the first (serde stops at the first error). Constraint violations are all listed. | `body-003` |
| `invalid-json-with-other-errors` | 4 | by design | Invalid JSON together with an invalid parameter: FastAPI reports only the JSON error, fastapi-rust reports both. | `body-064` |
| `json-error-text` | 9 | by design | Invalid JSON: same status, same `json_invalid` type; the parser's message and, by one character, the position differ (Python's `json` and `serde_json` word and count them differently). | `body-002` |
| `nesting-limit` | 1 | by design | JSON nested deeper than 128 levels: `serde_json` refuses it as invalid JSON, Python's reader accepts it and FastAPI reports the type error it would report for a flat value. | `body-016` |
| `content-type-415` | 9 | by design | A JSON route called without `Content-Type: application/json`: FastAPI answers 422, fastapi-rust answers 415 Unsupported Media Type. | `body-017` |
| `head-and-allow` | 6 | by design | A `GET` route also answers `HEAD`, as HTTP asks; FastAPI answers 405 to `HEAD`. So `Allow` lists `HEAD` too. | `route-004` |
| `allow-every-method` | 6 | by design | A path with several routes (`GET`, `PUT` and `DELETE /items/{item_id}`) called with a method it does not have: fastapi-rust lists every method of the path in `Allow`, FastAPI lists only `GET`. | `route-005` |
| `trailing-slash-redirect` | 6 | not implemented | FastAPI redirects (307) a path with an extra trailing slash to the route without it; fastapi-rust answers 404. | `path-024` |
| `encoded-slash` | 2 | by design | `%2F` inside a path segment: Starlette decodes it before routing, so it splits the segment; fastapi-rust keeps it inside the parameter. | `route-014` |
| `header-latin1` | 1 | by design | A header value with non-ASCII bytes: Starlette reads it as Latin-1 (`cafÃ©`), fastapi-rust as UTF-8 (`café`). | `header-008` |

Kinds: **FastAPI fails** means FastAPI answers 500 to a request it should
refuse; **by design** means fastapi-rust is stricter or follows HTTP or JSON
more closely; **not implemented** is FastAPI behavior v1 does not have yet.

The 19 requests that every route must accept and the HTTP error routes match
byte for byte.

## Documentation

- [Guide](docs/guide/): one chapter per roadmap step, explaining what was built
  and the concept behind it.
- [Design and roadmap](docs/superpowers/specs/2026-11-25-rastapi-v1-design.md)
- [Proofs](proofs/): Lean 4 models of the critical algorithms and their
  theorems.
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
