//! RastApi: a FastAPI-like web framework for Rust, built on `axum`.
//!
//! Declare typed routes and get conversion, validation, error responses and
//! OpenAPI documentation from the types.
//!
//! The crate is in its first steps: it registers routes and serves them. See
//! the design document in `docs/superpowers/specs/` for the roadmap.
//!
//! # Examples
//!
//! ```no_run
//! use rastapi::{Json, RastApi};
//!
//! async fn root() -> Json<&'static str> {
//!     Json("Hello World")
//! }
//!
//! #[tokio::main]
//! async fn main() -> std::io::Result<()> {
//!     RastApi::new().get("/", root).serve("127.0.0.1:8000").await
//! }
//! ```

mod app;
mod schema;

pub use app::RastApi;
pub use axum::Json;
pub use schema::{JsonSchema, Schema};

mod path_template;

pub use path_template::{PathTemplate, PathTemplateError, Segment};

mod registry;

pub use registry::{Method, RegistryError, RouteRegistry};
