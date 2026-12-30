//! fastapi-rust: a FastAPI-like web framework for Rust, built on `axum`.
//!
//! Declare typed routes and get conversion, validation, error responses and
//! OpenAPI documentation from the types.
//!
//! The crate is in its first steps: it checks and registers routes, serves
//! them, serves an OpenAPI document listing them at `/openapi.json`, and
//! serves Swagger UI, interactive documentation drawn from that document, at
//! `/docs`. Typed path parameters ([`Path`]) are converted, rejected with a
//! FastAPI-style `422` ([`ValidationError`]) when invalid, and documented.
//! Every handler argument describes itself through [`OperationInput`], the
//! extension point later extractors plug into; every return type documents
//! the responses it produces through [`OperationOutput`], and [`Status`]
//! sets their status code. Errors are answered in FastAPI's
//! `{"detail": ...}` format with [`HttpError`] or, documented,
//! [`StatusError`]. Handlers ask for a database or a user with [`Depends`],
//! and for shared values with [`State`]. See the design document in
//! `docs/superpowers/specs/` for the roadmap.
//!
//! # Examples
//!
//! ```no_run
//! use fastapi_rust::{FastApi, Json, ServeError};
//!
//! async fn root() -> Json<&'static str> {
//!     Json("Hello World")
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), ServeError> {
//!     FastApi::new().get("/", root).serve("127.0.0.1:8000").await
//! }
//! ```

// First: the others use its macro.
#[macro_use]
mod collect;

mod app;
mod body_errors;
mod cleanup;
mod constraints;
mod context;
mod definitions;
mod dependency;
mod docs;
mod endpoint;
mod error;
mod header;
mod http_error;
mod json;
mod named_path;
mod openapi;
mod operation;
mod param;
pub mod params;
mod path;
mod path_template;
mod query;
mod redirect;
mod registry;
mod response;
mod route;
mod router;
mod schema;
mod state;
mod validation;
mod wiring;

pub mod cookie;

pub use app::FastApi;
pub use cleanup::{Cleanup, Outcome};
pub use constraints::{At, Bound, Constrainable, ConstraintError, Constraints, Measure};
pub use cookie::{Cookie, CookieSource};
pub use definitions::{Definitions, SchemaError};
pub use dependency::{Dependency, DependencyFn, DependencyResult, Depends};
pub use endpoint::Endpoint;
pub use error::{BuildError, PrefixError, RouteError, ServeError};
pub use header::{Header, HeaderSource};
pub use http_error::{HttpError, StatusError};
pub use json::{Json, JsonRejection};
pub use named_path::NamedPath;
pub use operation::ResponseDoc;
pub use operation::{
    Operation, OperationError, OperationInput, Parameter, ParameterLocation, RequestBody, RouteInfo,
};
pub use param::{FromParam, ParamError};
pub use params::{Field, ParamSource, ParamValue, ParamValues, Params, RawParam};
pub use path::{Path, PathParams, PathRejection, PathSegment};
pub use path_template::{PathTemplate, PathTemplateError, Segment};
pub use query::{Query, QuerySource};
pub use registry::{Method, RegistryError, RouteRegistry};
pub use response::{Accepted, Created, NoContent, OperationOutput, Status, Undocumented};
pub use schema::ObjectSchema;
pub use schema::{JsonSchema, Schema};
// The derive lives in the macro namespace, so `use fastapi_rust::Schema;`
// brings both the trait and the derive.
pub use fastapi_rust_macros::Schema;
pub use route::Route;
pub use router::{ApiRouter, RouteOptions};
pub use state::State;
pub use validation::{ErrorDetail, Loc, LocSegment, ValidationError};
// The route attributes, `#[get("/...")]` and the others: sugar over the
// methods of `FastApi` named after them.
pub use fastapi_rust_macros::dependency;
pub use fastapi_rust_macros::{delete, get, patch, post, put};

/// Names the code of the macros needs, so that it does not depend on which
/// version of `axum` the application has. Not part of the API.
#[doc(hidden)]
pub mod __private {
    pub use axum::http::request::Parts;
    pub use axum::response::Response;
    pub use serde_json::Value;
}
