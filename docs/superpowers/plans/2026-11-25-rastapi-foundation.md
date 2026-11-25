# RastApi Foundation (steps 0 and 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Cargo workspace with the project's quality gates, and a `RastApi` app type that registers routes for the five HTTP methods and serves them.

**Architecture:** `RastApi` is a thin builder that owns an `axum::Router`. Route methods forward to `axum`; nothing FastAPI-specific exists yet. Later steps attach an OpenAPI document next to the router.

**Tech Stack:** Rust 1.99 (edition 2024), `axum` 0.8, `tokio` 1, `tower` 0.5 and `http-body-util` 0.1 for in-process tests.

**Spec:** `docs/superpowers/specs/2026-11-25-rastapi-v1-design.md` (roadmap steps 0 and 1). Each later roadmap step gets its own plan in this directory, written when its dependencies are merged.

## Global Constraints

- `rustfmt` and `clippy` (with `-D warnings`) pass on every commit.
- `#![forbid(unsafe_code)]` in both crates.
- No `unwrap`, `expect` or `panic!` in library code paths that handle a request.
- `#![deny(missing_docs)]`: every public item has a doc comment with a runnable example.
- Tests go through the public API. HTTP behavior is tested in-process by sending requests to the router, with no network socket.
- Red, green, refactor: the failing test is written and seen failing before the implementation.
- Built on `axum` 0.8+, whose path syntax is `/items/{id}`.
- One pull request per roadmap step; conventional commits; no AI attribution in commits.
- `docs/guide/` gets one short chapter per roadmap step.

## Review Focus

1. **Request to an unknown path** returns 404, not a panic or an empty 200. Test in Task 2.
2. **Known path, wrong method** returns 405 with an `Allow` header. Test in Task 2.
3. **Two methods on the same path** (`get` and `post` on `/items`) both work; the second registration must not replace the first. Test in Task 2.
4. **Address already in use** makes `serve` return an `Err`, not panic. Test in Task 2.
5. **Trailing slash** (`/items/` when `/items` is registered) returns 404. FastAPI redirects with 307 here; this is a known difference, pinned by a test in Task 2 and listed in the guide chapter.

Known gaps owned by step 2, not this plan: registering the same method and path twice, and a malformed path template, both panic inside `axum` at startup. Step 2 introduces the route registry (critical algorithm C2) and path template parsing (C1), which turn them into typed errors.

---

### Task 1: Workspace skeleton (roadmap step 0)

Branch: `feat/00-skeleton`.

**Files:**
- Create: `Cargo.toml` (workspace)
- Create: `clippy.toml`
- Create: `.gitignore`
- Create: `crates/rastapi/Cargo.toml`, `crates/rastapi/src/lib.rs`
- Create: `crates/rastapi-macros/Cargo.toml`, `crates/rastapi-macros/src/lib.rs`
- Create: `.github/workflows/ci.yml`
- Create: `README.md`
- Create: `docs/guide/00-skeleton.md`

**Interfaces:**
- Consumes: nothing.
- Produces: crate `rastapi` (library, empty apart from crate docs) and crate `rastapi-macros` (`proc-macro = true`, empty apart from crate docs). Workspace lint table that both crates inherit with `[lints] workspace = true`.

There is no behavior to test in this task, so there is no red test; its proof is that the four gate commands pass.

- [ ] **Step 1: Root `Cargo.toml`**

Workspace with `resolver = "3"`, members `crates/rastapi` and `crates/rastapi-macros`. `[workspace.package]`: `version = "0.1.0"`, `edition = "2024"`, `rust-version = "1.85"`. `[workspace.lints.rust]`: `unsafe_code = "forbid"`, `missing_docs = "deny"`. `[workspace.lints.clippy]`: `all` and `pedantic` at `warn` with `priority = -1`; `unwrap_used`, `expect_used`, `panic` at `deny`.

- [ ] **Step 2: `clippy.toml`**

`allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`, `allow-panic-in-tests = true`.

- [ ] **Step 3: The two crates**

Each `Cargo.toml` inherits `version`, `edition`, `rust-version` and lints from the workspace. Each `lib.rs` holds only a crate-level doc comment saying what the crate is for. `rastapi-macros` sets `[lib] proc-macro = true`.

- [ ] **Step 4: `.gitignore`** with `/target`.

- [ ] **Step 5: CI workflow**

`.github/workflows/ci.yml`, on push to `main` and on pull requests, one job on `ubuntu-latest` with the stable toolchain running, in order: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`.

- [ ] **Step 6: `README.md` and `docs/guide/00-skeleton.md`**

README: one paragraph on what RastApi is, its status (pre-release, nothing usable yet), and links to the design document and the guide. Guide chapter: what a workspace is, why macros need their own crate, and what each quality gate catches.

- [ ] **Step 7: Run the gates**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
Expected: all four succeed; `cargo test` reports 0 tests.

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "chore: add workspace skeleton and quality gates"
```

---

### Task 2: App and basic routes (roadmap step 1)

Branch: `feat/01-app-routes`, from `feat/00-skeleton`.

**Files:**
- Create: `crates/rastapi/src/app.rs`
- Modify: `crates/rastapi/src/lib.rs` (declare `mod app`, re-export)
- Modify: `crates/rastapi/Cargo.toml` (dependencies)
- Create: `crates/rastapi/tests/routes.rs`
- Create: `crates/rastapi/examples/hello.rs`
- Modify: `README.md` (quick start)
- Create: `docs/guide/01-app-and-routes.md`

**Interfaces:**
- Consumes: the skeleton of Task 1.
- Produces, all in `rastapi::`:

```rust
pub struct RastApi { /* private: axum::Router */ }

impl RastApi {
    pub fn new() -> Self;
    pub fn get<H, T>(self, path: &str, handler: H) -> Self
    where H: axum::handler::Handler<T, ()>, T: 'static;
    // post, put, patch, delete: same signature as get
    pub fn into_router(self) -> axum::Router;
    pub async fn serve(self, addr: impl tokio::net::ToSocketAddrs) -> std::io::Result<()>;
}
impl Default for RastApi; // same as new()

pub use axum::Json; // replaced by RastApi's own type of the same name in step 6
```

Dependencies: `axum = "0.8"`, `tokio = { version = "1", features = ["net", "rt-multi-thread", "macros"] }`. Dev-dependencies: `tower = { version = "0.5", features = ["util"] }`, `http-body-util = "0.1"`, `serde_json = "1"`.

Tests send requests with `tower::ServiceExt::oneshot` on `app.into_router()`. Put a small helper in `tests/routes.rs`: `async fn send(app: RastApi, method: &str, path: &str) -> (StatusCode, HeaderMap, String)`.

- [ ] **Step 1: Write the failing tests** in `crates/rastapi/tests/routes.rs`

| Test | Setup | Request | Asserts |
|------|-------|---------|---------|
| `get_route_returns_handler_output` | `get("/", \|\| async { "hello" })` | `GET /` | 200, body `hello` |
| `each_method_reaches_its_own_handler` | `/items` with `get`, `post`, `put`, `patch`, `delete`, each returning its method name | one request per method | 200 and the matching name, five times |
| `json_response_has_json_content_type` | `get("/", \|\| async { Json(json!({"message": "Hello"})) })` | `GET /` | 200, `content-type: application/json`, body `{"message":"Hello"}` |
| `unknown_path_is_404` | `get("/", ..)` | `GET /missing` | 404 |
| `wrong_method_is_405_with_allow` | `get("/items", ..)` | `POST /items` | 405, `allow` header contains `GET` |
| `trailing_slash_is_not_the_same_route` | `get("/items", ..)` | `GET /items/` | 404 |
| `default_is_an_empty_app` | `RastApi::default()` | `GET /` | 404 |
| `serve_returns_error_when_address_is_taken` | bind a `std::net::TcpListener` to `127.0.0.1:0`, pass its address to `serve` | — | `Err` with kind `AddrInUse` |

- [ ] **Step 2: Run them and see them fail**

Run: `cargo test -p rastapi --test routes`
Expected: compile error, `RastApi` not found in `rastapi`.

- [ ] **Step 3: Implement `RastApi`** in `crates/rastapi/src/app.rs` with the signatures above

Each route method calls `self.router.route(path, axum::routing::<method>(handler))`. `serve` binds a `tokio::net::TcpListener` and runs `axum::serve`. Every public item gets a doc comment with a runnable example.

- [ ] **Step 4: Run the tests and see them pass**

Run: `cargo test -p rastapi`
Expected: 8 integration tests and all doc tests pass.

- [ ] **Step 5: Example and docs**

`examples/hello.rs`: the FastAPI first-steps app (`GET /` returning `{"message": "Hello World"}`) served on `127.0.0.1:8000`. README quick start shows the same code. Guide chapter `01-app-and-routes.md`: how `axum` matches a request to a handler, what the `Handler` trait bound means, the FastAPI equivalent side by side, and the known differences (trailing slash; duplicate route panics until step 2).

- [ ] **Step 6: Run the gates**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
Expected: all succeed.

- [ ] **Step 7: Adversarial verification**

Per the spec's "Adversarial verification" section: Gemini 4 Neon (high) through `agy`, read-only, tries to break the feature. Confirmed bugs become failing tests, then fixes, in this branch.

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "feat: add RastApi app with basic routes"
```

---

## Inputs for the step 2 plan (from the adversarial verification of step 1)

The path template parser (critical algorithm C1) and the route registry (C2) must decide each of these cases, which today are forwarded unchecked to `axum`:

| Case | Today | Step 2 must |
|------|-------|-------------|
| Path without leading `/` | `axum` panics | Typed error |
| Same method and path twice | `axum` panics | Typed error |
| Same path shape, different parameter names (`/items/{id}`, `/items/{item_id}`) | `axum` panics | Typed error, or support it |
| More than one parameter in a segment (`/items/{a}-{b}`) | `axum` panics | Typed error |
| Segment starting with `:` or `*` | `axum` panics | Support it as a literal, or typed error |
| `?` or `#` in a route path | Registers, never matches | Typed error |
| FastAPI converter (`/files/{file_path:path}`) | Registers, name is `file_path:path`, matches one segment | Typed error, until catch-all parameters are designed |
