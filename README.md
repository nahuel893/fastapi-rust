# RastApi

A FastAPI-like web framework for Rust, built on [`axum`](https://github.com/tokio-rs/axum).

The goal is the developer experience of FastAPI: declare typed routes and get
conversion, validation, error responses and OpenAPI documentation from the
types.

## Status

Pre-release. The project skeleton exists; there is nothing usable yet.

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
