# RastApi wave: steps 1b, 2 and 3 — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Three independent features built in parallel on top of step 1: a benchmark harness against FastAPI (1b), route validation with `/openapi.json` (2), and the `Schema` trait (3).

**Architecture:** Each task is one pull request on its own branch and git worktree, all starting from `feat/01-app-routes`. The tasks do not import from each other. Task 2 puts RastApi's own path template parser and route registry in front of `axum`, so bad routes become typed errors instead of panics.

**Tech Stack:** Rust 1.99 (edition 2024), `axum` 0.8, `tokio` 1, `serde_json` 1, `proptest` 1; Lean 4.36 with Lake and no Mathlib (`~/.elan/bin` holds `lean` and `lake`; it is not on `PATH`); Python 3.14 with `uv`, FastAPI, `uvicorn`; `oha` as load generator (`~/.cargo/bin/oha`).

**Spec:** `docs/superpowers/specs/2026-11-25-rastapi-v1-design.md`. Read all of it. Sections that bind every task: "Engineering standards". Task 1b: "Benchmarks against FastAPI". Task 2: "Formal verification with Lean" (critical algorithms C1 and C2). The end of `docs/superpowers/plans/2026-11-25-rastapi-foundation.md` lists the route cases Task 2 must decide.

## Global Constraints

- `rustfmt` and `clippy` (with `-D warnings`) pass on every commit.
- `#![forbid(unsafe_code)]`; no `unwrap`, `expect` or `panic!` in library code.
- `#![deny(missing_docs)]`: every public item has a doc comment with a runnable example.
- Red, green, refactor: the failing test is written and seen failing before the implementation. Report the observed failure.
- Tests go through the public API and assert every observable effect (status, body, headers).
- Core logic is pure: plain functions from input to output with no I/O.
- Lean: no `sorry`, no added axioms. If a proof cannot be completed, stop and report it as open; never weaken a theorem silently and never leave `sorry`.
- Each task writes its guide chapter in `docs/guide/` (what was built, the concept behind it, how FastAPI does the same thing), in English, for a reader who is learning Rust.
- Conventional commits, no AI attribution. Commit in your own worktree; do not push and do not open pull requests.
- Stay inside your task's allowed files. Do not run workspace-wide formatters or generators outside them.
- `clippy.toml` already accepts `RastApi`, `FastAPI` and `OpenAPI` in doc comments. A non-`#[test]` helper in an integration test file needs `#![allow(clippy::unwrap_used)]` at the top of that file.

## Review Focus

1. **A route path containing `%`, spaces or non-ASCII text** registers and matches the percent-decoded request path, or is rejected with a typed error; it must not panic. Test in Task 2.
2. **An app with errors in several routes** reports all of them at once, not just the first. Test in Task 2.
3. **A user route at `/openapi.json`** is a typed error, not a silent override. Test in Task 2.
4. **`Option<Option<T>>` and `Vec<Option<T>>`** produce valid, non-redundant JSON Schema. Test in Task 3.
5. **A benchmark server that fails to start** (port taken, build error) makes the harness stop with a clear message instead of recording zeros. Test by hand in Task 1b and say so in its report.

---

### Task 1b: Benchmark harness

Branch `feat/01b-benchmarks`.

**Files (allowed):**
- Create: `benchmarks/**`
- Create: `docs/benchmarks.md`
- Create: `docs/guide/01b-benchmarks.md`

**Interfaces:**
- Consumes: `rastapi::{RastApi, Json}` as they exist on `feat/01-app-routes` (path dependency `../crates/rastapi`).
- Produces: one command, run from the repository root, that builds everything, runs every scenario and rewrites `docs/benchmarks.md`: `uv run --project benchmarks/fastapi python benchmarks/run.py`. Later steps add a scenario by adding one entry to a scenario table in `benchmarks/run.py` and one route to each of the three apps.

Decisions:

- `benchmarks/` is its own Cargo workspace (its `Cargo.toml` has a `[workspace]` table), so the root workspace and CI are untouched. One package, `rastapi-bench`, with two binaries: `bench-rastapi` and `bench-axum`. Each takes `--port <n>` and `--threads <n>`; `--threads 1` uses a current-thread runtime, more uses a multi-thread runtime with that many workers. It has the same lints as the root workspace.
- `benchmarks/fastapi/`: a `uv` project (`pyproject.toml`, committed `uv.lock`) with `fastapi`, `uvicorn`, `uvloop`, `httptools`. `app.py` holds the FastAPI app. It is started with `uvicorn app:app --loop uvloop --http httptools --no-access-log --workers <n>`.
- Scenario in this task: `plain-json`, `GET /` returning `{"message":"Hello World"}` from all three apps. The harness checks that the three apps return the same status and the same JSON value before measuring; a mismatch stops the run.
- Two modes per scenario: `single-core` (1 thread, 1 worker) and `all-cores` (one per CPU).
- Per run: start the server, wait until it answers, record the startup time (process start to first successful response), warm up for 3 seconds, measure for 10 seconds with `oha` at 64 connections, sample resident memory of the server's whole process tree during the measurement and keep the peak, then stop the server. Durations and connections are constants at the top of `run.py`, overridable by environment variables so a quick smoke run is possible.
- Metrics reported: requests per second, latency p50, p99 and maximum, peak memory, startup time. Any non-2xx response or `oha` error makes the run fail.
- `docs/benchmarks.md` is generated: date, machine (CPU model, core count, kernel), versions (rustc, Python, FastAPI, uvicorn, axum, oha), one table per scenario and mode, and for each row the ratio against FastAPI. Raw `oha` JSON goes to `benchmarks/results/`, which is ignored by `benchmarks/.gitignore` together with `target/` and `.venv/`.
- `run.py` uses only the Python standard library. Check `oha --help` for the real flag names before writing the invocation.
- No red/green cycle applies to the harness itself; its proof is a full run that produces `docs/benchmarks.md`, plus the failure-mode check of Review Focus 5.

Steps:

- [ ] **Step 1:** `benchmarks/Cargo.toml` and the two binaries; `cargo build --release` inside `benchmarks/` succeeds and both answer `GET /`.
- [ ] **Step 2:** `benchmarks/fastapi/` project; `uv sync` succeeds and the app answers `GET /`.
- [ ] **Step 3:** `benchmarks/run.py` with the scenario table, the equality check, the measurement loop and the report writer.
- [ ] **Step 4:** Full run. Commit the generated `docs/benchmarks.md`.
- [ ] **Step 5:** Fail on purpose (occupy a port; break one app's response) and confirm the harness stops with a clear message. Report what you observed.
- [ ] **Step 6:** `docs/guide/01b-benchmarks.md`: what is measured and why, the fairness rules, how to read p99, why FastAPI is not "pure Python" underneath, how to add a scenario.
- [ ] **Step 7:** `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` inside `benchmarks/`. Commit: `feat: add benchmark harness against FastAPI`.

---

### Task 2: Route validation and `/openapi.json`

Branch `feat/02-openapi`.

**Files (allowed):**
- Create: `crates/rastapi/src/path_template.rs`, `crates/rastapi/src/registry.rs`, `crates/rastapi/src/openapi.rs`, `crates/rastapi/src/error.rs`
- Modify: `crates/rastapi/src/app.rs`, `crates/rastapi/src/lib.rs`, `crates/rastapi/Cargo.toml`, `Cargo.lock`
- Modify: `crates/rastapi/tests/routes.rs`, `crates/rastapi/examples/hello.rs`
- Create: `crates/rastapi/tests/path_template.rs`, `crates/rastapi/tests/registry.rs`, `crates/rastapi/tests/openapi.rs`
- Create: `proofs/**`
- Modify: `.github/workflows/ci.yml`, `README.md`, `docs/guide/01-app-and-routes.md`
- Create: `docs/guide/02-openapi.md`

**Interfaces:**
- Consumes: `RastApi` as built in step 1.
- Produces, all re-exported from `rastapi::`:

```rust
// path_template.rs — critical algorithm C1, pure
pub enum Segment { Literal(String), Param(String) }
pub struct PathTemplate { /* private: Vec<Segment> */ }
impl PathTemplate {
    pub fn parse(template: &str) -> Result<Self, PathTemplateError>;
    pub fn segments(&self) -> &[Segment];
    pub fn param_names(&self) -> impl Iterator<Item = &str>;
}
impl std::fmt::Display for PathTemplate; // prints the template back
pub enum PathTemplateError { /* one variant per cause below; Display + Error */ }

// registry.rs — critical algorithm C2, pure
pub enum Method { Get, Put, Post, Delete, Patch } // declared in this order
pub struct RouteRegistry { /* private */ }
impl RouteRegistry {
    pub fn new() -> Self;
    pub fn register(&mut self, method: Method, template: PathTemplate) -> Result<(), RegistryError>;
    pub fn routes(&self) -> impl Iterator<Item = (&PathTemplate, Method)>; // sorted: path text, then Method order
}
pub enum RegistryError { /* DuplicateRoute, ConflictingParamNames */ }

// error.rs
pub enum RouteError { /* invalid path, duplicate, conflict, reserved path; each carries the method and the path text */ }
pub struct BuildError { /* every RouteError, in registration order */ }
pub enum ServeError { Build(BuildError), Io(std::io::Error) }

// app.rs — changed
impl RastApi {
    pub fn title(self, title: &str) -> Self;      // default "RastApi"
    pub fn version(self, version: &str) -> Self;  // default "0.1.0"
    pub fn into_router(self) -> Result<axum::Router, BuildError>;
    pub async fn serve(self, addr: impl ToSocketAddrs) -> Result<(), ServeError>;
    // get/post/put/patch/delete keep their signatures and stay chainable
}
```

Decisions:

- **Path template grammar (C1).** A template starts with `/`. It is split on `/` into segments. A segment is either a parameter, written `{name}` and filling the whole segment, or a literal. A name matches `[A-Za-z_][A-Za-z0-9_]*`. A literal contains no `{`, `}`, `?` or `#` and does not start with `:` or `*`; it may be empty (so `/`, `/items/` and `/a//b` are valid). Parameter names are unique within a template.
- **Each rejected case is its own `PathTemplateError` variant** carrying what the user needs to fix it: missing leading slash; unbalanced or misplaced brace; empty parameter name; invalid parameter name (this is where `{file_path:path}` lands); parameter mixed with other text in a segment (covers `/items/{a}-{b}`); duplicate parameter name; forbidden character (`?`, `#`); reserved prefix (`:`, `*`).
- **Registry (C2).** Two templates have the same *shape* when they are equal after erasing parameter names. `register` fails with `DuplicateRoute` when the method and shape are already registered with the same names, and with `ConflictingParamNames` when the shape is registered (under any method) with different names. A failed `register` leaves the registry unchanged.
- **Errors are collected, not thrown.** Route methods never panic and never return `Result`: they record a `RouteError` and keep chaining, and they forward a route to `axum` only when it was accepted, so `axum` never panics. `into_router` and `serve` return every recorded error.
- **`/openapi.json`** is reserved: registering it is `RouteError`'s reserved-path case. `into_router` builds the document once, serializes it once, and serves the cached bytes with `content-type: application/json`.
- **Document content**, OpenAPI 3.1.0, keys in this order: `openapi`, `info` (`title`, `version`), `paths`. `paths` lists templates sorted by their text; under each, operations in `Method` order with lowercase keys. Every operation is exactly `{"responses":{"200":{"description":"Successful Response"}}}`. Parameters are not listed yet; step 4 adds them. An app with no routes has `"paths":{}`.
- **Dependencies:** `serde_json = { version = "1", features = ["preserve_order"] }` in `[dependencies]`; `proptest = "1"` in `[dev-dependencies]`.
- **Existing tests** in `tests/routes.rs` change only as far as the new `into_router` signature requires; their assertions stay.

Lean (`proofs/`, Lake project named `RastapiProofs`, no Mathlib):

- `RastapiProofs/PathTemplate.lean`: the model of `parse` and of printing, over `List Char`, mirroring the Rust function step by step. Theorems:
  - `parse_print`: if `parse s = .ok t` then `print t = s`.
  - `print_parse`: if `t` is well formed (names valid and unique, literals valid) then `parse (print t) = .ok t`.
  - `parse_params_nodup`: if `parse s = .ok t` then the parameter names of `t` have no duplicates.
- `RastapiProofs/Registry.lean`: the model of `register` and of the sorted listing. Theorems:
  - `register_unique`: in any registry reachable from the empty one, no two entries share a method and a shape.
  - `register_error_unchanged`: a failed `register` returns the registry it was given.
  - `routes_order_independent`: if registering a list of routes one by one never fails, registering any permutation of it yields the same sorted listing.
- Each theorem has a `proptest` test in Rust with the same name and a comment naming the Lean theorem it mirrors. Shared example vectors (at least: `/`, `/items/{id}`, `/a//b`, `/items/{a}-{b}`, `/files/{file_path:path}`, `/x?y`, `/:x`) are checked with `#guard`/`example` in Lean and with unit tests in Rust.
- CI: a second job runs `lake build` in `proofs/` and fails if `sorry` appears in `proofs/**/*.lean`.

Steps:

- [ ] **Step 1 (C1, red then green):** `tests/path_template.rs` with one test per grammar rule and per error variant, plus the shared vectors. See them fail, implement `path_template.rs`, see them pass.
- [ ] **Step 2 (C2, red then green):** `tests/registry.rs`: duplicate, conflicting names, same path with different methods allowed, failed register leaves `routes()` unchanged, sorted listing. Implement `registry.rs`.
- [ ] **Step 3 (app, red then green):** in `tests/routes.rs` and `tests/openapi.rs`: every case from the foundation plan's "Inputs for the step 2 plan" table now yields its typed error from `into_router` and never panics; several bad routes yield several errors (Review Focus 2); `/openapi.json` reserved (Review Focus 3); a path with `%`, a space and non-ASCII text (Review Focus 1); the exact document for an empty app, for one route, and for two apps that register the same routes in different orders (byte-identical bodies); `title` and `version`; `serve` returning `ServeError::Build`. Then change `app.rs`, add `error.rs` and `openapi.rs`.
- [ ] **Step 4 (Lean):** the two models and six theorems; `lake build` passes with no `sorry`.
- [ ] **Step 5 (mirrors):** the six `proptest` tests and the shared vectors on both sides.
- [ ] **Step 6 (docs):** doc comments with examples; `docs/guide/02-openapi.md` (what an OpenAPI document is, why errors are collected instead of thrown, what the Lean proofs do and do not guarantee, with one proof walked through for a reader new to Lean); update the "Known differences" table in `docs/guide/01-app-and-routes.md` and the README.
- [ ] **Step 7:** the four cargo gates, `lake build`, and the CI job. Commit in reviewable slices: path template, registry, app and OpenAPI, proofs, docs.

---

### Task 3: `Schema` trait

Branch `feat/03-schema`.

**Files (allowed):**
- Create: `crates/rastapi/src/schema.rs`, `crates/rastapi/tests/schema.rs`, `docs/guide/03-schema-trait.md`
- Modify: `crates/rastapi/src/lib.rs` (one `mod` line, one `pub use` line), `crates/rastapi/Cargo.toml` (one dependency line), `Cargo.lock`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces, re-exported from `rastapi::`:

```rust
/// A JSON Schema fragment in the OpenAPI 3.1 dialect.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum JsonSchema {
    Boolean,
    Integer { format: Option<&'static str>, minimum: Option<i128>, maximum: Option<i128> },
    Number { format: Option<&'static str> },
    String,
    Array { items: Box<JsonSchema> },
    Nullable(Box<JsonSchema>),
}
impl JsonSchema {
    pub fn nullable(inner: JsonSchema) -> JsonSchema; // never nests Nullable in Nullable
    pub fn to_value(&self) -> serde_json::Value;
}

/// A type that can describe itself as JSON Schema.
pub trait Schema {
    fn schema() -> JsonSchema;
}
```

Decisions:

- Implemented for: `bool`; `i8`, `i16`, `i32`, `i64`, `isize`; `u8`, `u16`, `u32`, `u64`, `usize`; `f32`, `f64`; `String`; `Option<T>` and `Vec<T>` where `T: Schema`.
- Rendering (`to_value`), with keys in this order:

| Rust type | JSON Schema |
|-----------|-------------|
| `bool` | `{"type":"boolean"}` |
| `i32` | `{"type":"integer","format":"int32"}` |
| `i64` | `{"type":"integer","format":"int64"}` |
| `i8` | `{"type":"integer","minimum":-128,"maximum":127}` |
| `i16` | `{"type":"integer","minimum":-32768,"maximum":32767}` |
| `u8` | `{"type":"integer","minimum":0,"maximum":255}` |
| `u16` | `{"type":"integer","minimum":0,"maximum":65535}` |
| `u32` | `{"type":"integer","minimum":0,"maximum":4294967295}` |
| `u64`, `usize` | `{"type":"integer","minimum":0}` |
| `isize` | `{"type":"integer"}` |
| `f32` | `{"type":"number","format":"float"}` |
| `f64` | `{"type":"number","format":"double"}` |
| `String` | `{"type":"string"}` |
| `Vec<T>` | `{"type":"array","items":<T>}` |
| `Option<T>` | `{"anyOf":[<T>,{"type":"null"}]}` (the shape Pydantic produces) |

- `Option<Option<T>>` renders the same as `Option<T>`.
- **Amendment after adversarial verification (2026-11-25).** The integer rows of the table above were replaced: `format` is only an annotation in JSON Schema 2020-12, so a schema with `int32` alone accepted values `serde` rejects. Every fixed-width integer now publishes its exact `minimum` and `maximum`; `i32` and `i64` keep their `format` before the bounds; `isize` and `usize` publish the bounds of the platform. A bound that does not fit in `i64`/`u64` is omitted, never rounded. `JsonSchema::nullable` removes every existing `Nullable` layer. The guide chapter holds the current table and a "Known gaps" section (non-finite floats, owned by step 9; `1.0` accepted as integer by JSON Schema, owned by step 8).
- Dependency: `serde_json = { version = "1", features = ["preserve_order"] }` in `[dependencies]`, written exactly like this (Task 2 adds the same line).
- `JsonSchema` is `#[non_exhaustive]` because steps 6 and 7 add objects and references.

Steps:

- [ ] **Step 1 (red):** `tests/schema.rs`: one test per row of the table asserting the exact serialized string; `Vec<Vec<i32>>`; `Vec<Option<String>>`; `Option<Vec<u8>>`; `Option<Option<bool>>` equals `Option<bool>` (Review Focus 4); `JsonSchema::nullable` applied twice equals applied once. See them fail.
- [ ] **Step 2 (green):** implement `schema.rs`; add the `mod` and `pub use` lines.
- [ ] **Step 3 (docs):** doc comments with examples on every public item; `docs/guide/03-schema-trait.md`: what a trait is, how `impl<T: Schema> Schema for Vec<T>` composes (generics and trait bounds), why the function takes no `self`, how Pydantic does the same job at run time, and what JSON Schema is.
- [ ] **Step 4:** the four cargo gates. Commit: `feat: add Schema trait for primitive, optional and list types`.
