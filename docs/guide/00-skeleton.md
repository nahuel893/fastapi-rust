# Step 0: the skeleton

This step adds no behavior. It sets up the project so that every later step
starts from the same rules.

## A workspace with two crates

A *crate* is Rust's unit of compilation: one library or one program. A
*workspace* is a set of crates that are built together and share one
`Cargo.lock` and one `target/` directory.

fastapi-rust has two crates:

| Crate | Holds |
|-------|-------|
| `fastapi-rust` | The framework itself: what users add to their project |
| `fastapi-rust-macros` | Procedural macros such as `#[derive(Schema)]` and `#[get("/...")]` |

Why two? A procedural macro is a program that the compiler runs while
compiling *your* code: it receives source code and returns source code. Rust
requires such programs to be compiled as a special kind of crate
(`proc-macro = true`) that can export nothing but macros. So the macros cannot
live next to the framework's ordinary types; `fastapi-rust` will re-export them, and
users will only ever depend on `fastapi-rust`.

FastAPI has no equivalent split, because Python decorators are ordinary
functions that run at import time.

## The four quality gates

| Gate | Command | What it catches |
|------|---------|-----------------|
| Format | `cargo fmt --all --check` | Style differences, so reviews are about behavior |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | Likely mistakes and unidiomatic code |
| Test | `cargo test --workspace` | Wrong behavior, including examples in doc comments |
| Docs | `cargo doc --workspace --no-deps` | Broken links and undocumented public items |

The same four run in CI on every pull request.

## Lints that are stricter than the defaults

They are declared once in the root `Cargo.toml` and inherited by both crates.

- `unsafe_code = "forbid"`: the framework never bypasses Rust's memory safety.
- `missing_docs = "deny"`: a public item without documentation does not
  compile.
- `unwrap_used`, `expect_used`, `panic` denied: these abort the current task
  when something goes wrong. A web framework must turn failures into HTTP
  responses instead. Tests are exempt (see `clippy.toml`), because a panic is
  how a test fails.
