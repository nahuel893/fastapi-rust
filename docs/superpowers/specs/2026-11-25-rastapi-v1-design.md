# fastapi-rust v1 — Design

Date: 2026-11-25
Status: design approved 2026-11-25; engineering standards section added the same day

## Intent

fastapi-rust is a web framework for Rust that offers the developer experience of
FastAPI: declare typed routes, get conversion, validation, error responses and
OpenAPI documentation for free.

There are two reasons to build it, and both shape the design:

1. **Use it for real.** It must be a working framework, so it is built on
   `axum` (and therefore `tokio`/`hyper`) instead of reimplementing an HTTP
   server.
2. **Learn from it.** The author wants to understand both what FastAPI hides
   (routing, extraction, validation, schema generation) and what it offers on
   the surface. So the FastAPI-like layer is written by hand in this project
   instead of being delegated to existing crates such as `utoipa`.

## Goals

- Cover the core of FastAPI in v1: app and routes, typed path/query/body
  parameters, validation, response models, errors, headers and cookies,
  generated OpenAPI and a `/docs` page.
- Every step is small, works on its own, and ships as one small pull request.
- Each step teaches one concept; the code stays readable enough to learn from.

## Non-goals (v1)

- Dependency injection (`Depends`).
- Routers with prefix and tags (`APIRouter`).
- Security helpers (OAuth2, API keys, JWT).
- Middleware and CORS helpers, background tasks, WebSockets, lifespan events,
  static files, a test client.
- `Form` and `File` parameters (file upload is a topic of its own).
- `/redoc`.

These are the natural content of later versions; see "After v1".

## Anti-goals

- A thin re-export of `utoipa` or similar: it would work, but defeat the
  learning purpose.
- Reimplementing the HTTP server or async runtime: large effort, no value for
  the "use it for real" goal.
- Large pull requests that mix several concepts.

## Constraints

- Built on `axum` 0.8+, whose path syntax (`/items/{id}`) already matches
  FastAPI's.
- Deserialization uses `serde`.
- The directory is not yet a git repository; a GitHub repository is needed
  before the pull-request workflow can start.

## Approaches

How the code of a fastapi-rust user looks was the main decision.

**A. Decorator-style macros.**
`#[get("/items/{id}")]` on the handler; the macro reads the function signature
and generates the route and its documentation. Closest to FastAPI, but
procedural macros are the hardest place to start and give cryptic errors.

**B. Traits only, no route macros.**
`app.get("/items/{id}", read_item)`; each parameter and response type describes
itself for OpenAPI through a trait. Less magic and teaches the type system, but
looks less like FastAPI.

**C. Hybrid: trait engine first, macros as sugar on top.** *(chosen)*
Build B as the real, testable engine. Then add the macros of A, which only
generate calls into that engine.

C was chosen by the author: something works early, the macro is written after
its output has already been written by hand, and the end result still looks
like FastAPI.

## Design

### User-facing shape (phase B)

```rust
use fastapi_rust::{FastApi, Json, Path, Query, Schema};

#[derive(Schema, serde::Deserialize, serde::Serialize)]
struct Item {
    name: String,
    price: f64,
}

async fn read_item(Path(id): Path<u32>) -> Json<Item> { /* ... */ }

#[tokio::main]
async fn main() {
    FastApi::new()
        .get("/items/{id}", read_item)
        .serve("127.0.0.1:8000")
        .await
        .unwrap();
}
```

### User-facing shape (phase A)

```rust
#[get("/items/{id}")]
async fn read_item(Path(id): Path<u32>) -> Json<Item> { /* ... */ }
```

### How it works

- `FastApi` wraps an `axum::Router` and, next to it, an OpenAPI document that
  grows as routes are registered.
- A `Schema` trait lets a type describe itself as JSON Schema.
- Parameter types (`Path<T>`, `Query<T>`, `Json<T>`, headers, cookies) are
  fastapi-rust's own extractors. Each one does two jobs: extract and validate the
  value at request time, and describe itself to the OpenAPI document at
  registration time.
- Response types describe their schema and status code the same way.
- Conversion and validation failures return `422` with a FastAPI-style body:
  `{"detail": [{"loc": [...], "msg": "...", "type": "..."}]}`.
- `/openapi.json` serves the document; `/docs` serves Swagger UI pointing at it.

### Decisions made by the assistant (open to change)

- OpenAPI starts at step 2, not at the end, so every later step adds behavior
  and its documentation together.
- OpenAPI version 3.1.
- Cargo workspace with two crates: `fastapi-rust` (engine) and `fastapi-rust-macros`
  (procedural macros must live in their own crate).
- `/docs` loads Swagger UI from a CDN, as FastAPI does, instead of embedding
  the assets.

## Roadmap: one pull request per step

### Phase B — trait engine

| PR | Adds | Concept learned |
|----|------|-----------------|
| 0 | Skeleton: Cargo workspace, tests, formatter, linter | Crate structure |
| 1 | App and basic routes: `app.get("/", handler)`, running server | How `axum` routes |
| 1b | Benchmark harness: equivalent FastAPI app, load script, first results | How to measure a server honestly |
| 2 | Minimal `/openapi.json`: lists routes and methods | The OpenAPI document |
| 3 | `Schema` trait for `u32`, `String`, `Option`, `Vec`, etc. | Traits and generics |
| 4 | Path parameters: `Path<u32>`, 422 on bad input, documented | Extractors |
| 5 | Query parameters: optional and defaulted | Deserialization with `serde` |
| 6 | JSON body: `Json<Item>`, documented, schema written by hand | Struct schemas |
| 7 | `#[derive(Schema)]`: generates what step 6 wrote by hand | Derive macros |
| 8 | Validation: `gt`, `max_length`, etc., FastAPI-style 422 errors | Validation without Pydantic |
| 9 | Responses: response model and status code documented | Return types as contract |
| 10 | Errors: equivalent of `HTTPException` | Error handling in Rust |
| 11 | Headers and cookies | Reusing the extractor pattern |
| 12 | `/docs` with Swagger UI | Serving a page |

### Phase A — decorators

| PR | Adds | Concept learned |
|----|------|-----------------|
| 13 | `#[get("/items/{id}")]` and the other HTTP methods | Attribute macros |

Each pull request includes its tests and documentation, and leaves the project
in a working state.

## Dependency graph

The roadmap numbers give a valid sequential order. The real dependencies are
looser, so several steps can be built in parallel.

### Hard dependencies

| PR | Feature | Depends on | Why |
|----|---------|------------|-----|
| 0 | Skeleton | — | |
| 1 | App and routes | 0 | |
| 1b | Benchmark harness | 1 | Needs a running server to measure |
| 2 | Minimal `/openapi.json` | 1 | Needs the route registry |
| 3 | `Schema` trait | 0 | Pure trait, no HTTP involved |
| 4 | Path parameters | 2, 3 | First extractor; introduces the mechanism by which a handler's parameters describe themselves to OpenAPI, and the 422 error format |
| 5 | Query parameters | 4 | Reuses the mechanism of 4 |
| 6 | JSON body | 4 | Reuses the mechanism of 4 |
| 7 | `#[derive(Schema)]` | 3 | Only generates `Schema` implementations |
| 8 | Validation | 5, 6 | Constrains path, query and body values |
| 9 | Responses | 4 | Extends the mechanism of 4 to return types |
| 10 | Errors | 9 | Error responses are documented like any response |
| 11 | Headers and cookies | 4 | Reuses the mechanism of 4 |
| 12 | `/docs` | 2 | Only needs `/openapi.json` to exist |
| 13 | Route macros | 1–11 | Sugar over the complete engine |

Soft dependencies (order preferred, not required):

- 7 after 6: the derive macro is easier to understand once a struct schema has
  been written by hand.
- 8 after 7: if step 8 chooses to declare constraints as derive attributes, it
  builds on the macro of 7.

### Tree

```
0 Skeleton
├── 1 App and routes
│   ├── 1b Benchmark harness
│   └── 2 Minimal /openapi.json
│       ├── 12 /docs
│       └── 4 Path parameters            (also needs 3)
│           ├── 5 Query parameters ──┐
│           ├── 6 JSON body ─────────┴── 8 Validation
│           ├── 9 Responses ──────────── 10 Errors
│           └── 11 Headers and cookies
└── 3 Schema trait
    └── 7 #[derive(Schema)]

13 Route macros: after everything above
```

### Parallel waves

Steps in the same wave do not depend on each other.

| Wave | Steps | Unlocked by |
|------|-------|-------------|
| 1 | 0 | — |
| 2 | 1, 3 | 0 |
| 3 | 1b, 2, 7 | 1 and 3 |
| 4 | 4, 12 | 2 |
| 5 | 5, 6, 9, 11 | 4 |
| 6 | 8, 10 | 5 + 6, and 9 |
| 7 | 13 | all |

Seven waves instead of fourteen sequential steps. Wave 5 is the widest: four
independent features.

### Rules for parallel work

Parallel steps are meant to be delegated to subagents (Opus 5.5), one writer
per step.

- **Step 4 is the bottleneck and must not be rushed.** It defines the extension
  point that 5, 6, 9 and 11 plug into. Its acceptance criterion includes: a new
  extractor can be added by creating a new file, without editing existing ones.
- **One file per feature.** Each parallel step owns its own module file and
  test file.
- **Shared files have one owner.** Files that every step touches (the crate
  root that re-exports types, `Cargo.toml`) are edited by the coordinator when
  merging, not by the parallel writers.
- **Steps 0–4 run sequentially** (apart from 3 alongside 1–2): they establish
  the structure everything else relies on.

## Engineering standards

These apply to every pull request. They were set by the author as key points:
clean, scalable and optimized code; test-driven development; formal proofs for
critical algorithms; generated documentation.

### Clean code

- `rustfmt` and `clippy` (with `-D warnings`) pass on every commit.
- `#![forbid(unsafe_code)]` in both crates.
- No `unwrap`, `expect` or `panic!` in library code paths that handle a
  request. Failures are typed errors that become HTTP responses.
- Errors are enums with one variant per cause, not strings.
- Small modules with one responsibility; one module per feature.
- The public API is the minimum needed. Everything else is private or
  `pub(crate)`.
- Names say what a thing is for. Comments explain why, not what.

### Scalable design

- New features plug in through traits, without editing existing modules
  (see the rule for step 4 in "Rules for parallel work").
- No global mutable state. The app owns its route registry and OpenAPI
  document.
- Core logic (parsing, validation, schema generation) is pure: plain functions
  from input to output with no I/O. This is what makes it testable, provable
  and reusable.
- The HTTP layer is a thin adapter around that pure core.

### Performance

- Do the work once at startup, not per request: the OpenAPI document is built
  and serialized when the app starts, and served as cached bytes.
- No allocation or cloning in the request path that registration time could
  have done. Shared data is behind `Arc`.
- Validation checks borrow the value; they do not copy it.
- Optimize from measurements. Hot paths get a `criterion` benchmark before
  anyone optimizes them, and fastapi-rust is compared against plain `axum` and
  against FastAPI (see "Benchmarks against FastAPI").

### Test-driven development

- Red, green, refactor: the failing test is written and seen failing before
  the implementation.
- Tests go through the public API. HTTP behavior is tested in-process by
  sending requests to the router, with no network socket.
- Each test asserts every observable effect: status code, body, headers, and
  the resulting OpenAPI fragment.
- Critical algorithms additionally get property tests (`proptest`) that mirror
  their Lean theorems (see below).
- Examples in documentation comments are compiled and run as tests.

### Documentation

- `#![deny(missing_docs)]`: every public item has a doc comment with a
  runnable example.
- `cargo doc` builds the API reference.
- `README.md` holds a quick start that mirrors FastAPI's first steps.
- `docs/guide/` gets one short chapter per roadmap step: what was built, the
  concept behind it, and how FastAPI does the same thing. This is the learning
  record of the project.
- Each pull request updates the docs for what it changes.

## Benchmarks against FastAPI

Measuring fastapi-rust against FastAPI is part of the workflow, not a final report.

### Why a difference is expected, and where

FastAPI is not pure Python underneath. With its standard install, HTTP parsing
(`httptools`) and the event loop (`uvloop`) are C, and validation
(`pydantic-core`) is Rust. What remains in Python is the glue: routing,
resolving parameters, calling the handler, building the response. That glue
runs under the interpreter and, because of the global interpreter lock, on one
core per process.

fastapi-rust removes the interpreter from the glue and uses all cores in one
process. The expected gain is therefore largest on small, fast endpoints and
shrinks when the handler's own work (a database query, for instance) dominates.
These are expectations; the numbers in `docs/benchmarks.md` are the claim.

### What is measured

- Throughput (requests per second).
- Latency: median, p99 and maximum.
- Memory (resident set size) under load.
- Startup time.

### Scenarios

One scenario per request-path feature, added by the step that builds it:

| Scenario | Added in step |
|----------|---------------|
| Plain JSON response | 1b |
| Path parameter | 4 |
| Query parameters | 5 |
| JSON body | 6 |
| JSON body with validation, valid input | 8 |
| JSON body with validation, invalid input (422) | 8 |
| Response model | 9 |
| Headers and cookies | 11 |

Each scenario exists three times with identical behavior: in fastapi-rust, in
FastAPI, and in plain `axum` (the ceiling: it shows what fastapi-rust's layer
costs).

### Fairness rules

- FastAPI runs in its best realistic setup: latest version, `uvicorn` with
  `uvloop` and `httptools`, Pydantic v2.
- Two comparisons are reported: one core each (one `uvicorn` worker against a
  single-threaded runtime), and all cores each (one worker per core against the
  multi-threaded runtime).
- fastapi-rust is built in release mode. Both servers are warmed up before
  measuring.
- Same machine, same load generator, same connection count; the hardware and
  versions are recorded next to the results.
- Results that favor FastAPI are published like any other.

### Where it lives and when it runs

- `benchmarks/` holds the three apps per scenario and one script that runs
  everything and writes `docs/benchmarks.md`.
- Every pull request that touches the request path adds its scenario, re-runs
  the script and commits the updated results.
- Benchmarks run locally, not in CI: shared CI machines are too noisy for the
  numbers to mean anything.
- A drop of more than 10% against the previous results in an existing scenario
  must be explained or fixed before merging.

## Formal verification with Lean

Critical algorithms are proven correct in Lean 4.

### What a proof covers

Lean does not verify Rust source code. A proof is about a **model**: the
algorithm rewritten as a Lean function. The link between the model and the
Rust code is kept in three ways:

1. **Same shape.** Critical algorithms are pure functions (see "Scalable
   design"), written in Rust so that they correspond line by line to the Lean
   model.
2. **Mirrored property tests.** Every Lean theorem has a `proptest` test in
   Rust that checks the same statement on thousands of random inputs. The test
   names the theorem it mirrors.
3. **Shared test vectors.** Concrete examples are checked in both Lean and
   Rust.

So the guarantee is: the algorithm is proven correct, and the Rust
implementation is tested to behave like the proven algorithm. It is not a
machine-checked proof of the Rust binary.

### Rules

- Lean code lives in `proofs/`, a Lake project in this repository.
- No `sorry` and no added axioms. CI runs `lake build` and fails otherwise.
- A critical algorithm is merged only together with its model, its theorems
  and its mirrored property tests.
- Changing a critical algorithm means changing the model and re-proving.
- Lean 4 is not installed on the development machine yet (`elan` is required);
  it must be set up before the first critical algorithm, in step 2.

### Critical algorithms

An algorithm is critical when a silent mistake would make the framework lie:
accept invalid data, or publish documentation that differs from behavior.

| # | Algorithm | Step | Properties to prove |
|---|-----------|------|---------------------|
| C1 | Path template parsing (`/items/{id}` into literal and parameter segments) | 2, 4 | Parsing then printing returns the original template; malformed templates (unbalanced braces, empty or duplicate names) are rejected; parameter names in the result are unique |
| C2 | Route registry | 2 | A (method, path) pair is registered at most once; the OpenAPI output does not depend on registration order |
| C3 | Schema component collection (gathering named schemas, including recursive types) | 6, 7 | It terminates on recursive types; every reference in the output points to a definition that exists; two different types never share a name |
| C4 | Constraint checking (`gt`, `ge`, `lt`, `le`, `min_length`, `max_length`) | 8 | Sound: an accepted value satisfies every constraint. Complete: every violated constraint is reported, exactly once |
| C5 | Agreement between validator and schema | 8 | A value is accepted by the validator if and only if it conforms to the JSON Schema published for it |
| C6 | Error location (`loc`) construction for nested values | 4, 8 | Every reported location is a real path into the input, pointing at the offending value |
| C7 | Cookie header parsing | 11 | Never fails on arbitrary input; parsing a serialized cookie list returns the same list |
| C8 | Collection of argument rejections | 14 | The first rejection that is not a validation error is the answer; the handler runs exactly when every argument was read; otherwise every validation error of every argument is reported, in argument order, and nothing else |

C5 is the central promise of a FastAPI-like framework: the documentation and
the behavior cannot drift apart.

Not critical, because they are delegated to proven-in-practice dependencies:
route matching (`axum`), JSON and query-string parsing (`serde`), HTTP parsing
(`hyper`).

The list is reviewed at each step; a step may add an entry, with a reason.

## Delegation

Work can be delegated to two kinds of workers:

- Claude subagents on Opus 5.5.
- Gemini 4 Neon at high effort through the Antigravity CLI:
  `agy --dangerously-skip-permissions --model gemini-4-neon-high --print "<task>"`.

Every delegated task receives this document, its roadmap step, the engineering
standards above and its allowed files. The coordinator reviews each result
against the standards before it is merged.

## Adversarial verification

No feature is closed until an independent verifier has tried to break it.

- **Who.** Gemini 4 Neon at high effort, through the Antigravity CLI. When its
  quota is exhausted, the verifier is a Claude subagent on Opus 5.5, also at
  high effort.
  The verifier is never the worker that wrote the feature.
- **When.** After the feature's own tests pass and before its pull request is
  closed.
- **Task.** Find a bug: an input that crashes, is wrongly accepted, is wrongly
  rejected, or makes the published OpenAPI differ from the behavior. The
  verifier reads the design document and the diff, and must back every finding
  with a reproduction (a failing test or an exact request and response).
- **Read-only.** The verifier does not edit the repository. It works in a
  scratch copy outside it.
- **Outcome.** Each confirmed bug becomes a failing regression test first, then
  a fix, inside the same pull request. Findings that are out of the feature's
  scope are recorded as follow-ups. One round of fixes and one recheck; what is
  still open after that is escalated to the author.
- **Record.** The pull request description states who verified, what was
  attacked and what was found.

## After v1

In rough order of value: dependency injection, routers, security, middleware
and CORS, `Form`/`File`, background tasks, WebSockets, lifespan events, test
client, `/redoc`.

## Left to the builder

- Internal module layout of each crate.
- Exact names of internal traits and helper types.
- How validation constraints are declared in phase B before macros exist
  (step 8 must propose this explicitly, since it affects the user-facing API).
