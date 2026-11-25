//! RastApi: a FastAPI-like web framework for Rust, built on `axum`.
//!
//! Declare typed routes and get conversion, validation, error responses and
//! OpenAPI documentation from the types.
//!
//! The crate is in its first steps: it checks and registers routes, serves
//! them, and serves an OpenAPI document listing them at `/openapi.json`. See
//! the design document in `docs/superpowers/specs/` for the roadmap.
//!
//! # Examples
//!
//! ```no_run
//! use rastapi::{Json, RastApi, ServeError};
//!
//! async fn root() -> Json<&'static str> {
//!     Json("Hello World")
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), ServeError> {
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

mod error;
mod openapi;

pub use error::{BuildError, RouteError, ServeError};
