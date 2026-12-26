//! `State`: a value the app shares with every request.

use std::future::ready;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::Response;

use crate::context::RequestContext;
use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::response::internal_server_error;

/// A value added to the app with [`FastApi::state`](crate::FastApi::state):
/// a connection pool, the configuration, an HTTP client.
///
/// The argument gets a clone of the value, found by its type, so a large one
/// goes in an [`Arc`](std::sync::Arc). It is not part of the OpenAPI
/// document. A route that asks for a type the app does not have is a startup
/// error, [`RouteError::MissingState`](crate::RouteError::MissingState).
///
/// It is not `axum::extract::State`, which does not compile in a
/// fastapi-rust handler: import this one.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, State};
///
/// #[derive(Clone)]
/// struct Config {
///     greeting: &'static str,
/// }
///
/// async fn root(State(config): State<Config>) -> &'static str {
///     config.greeting
/// }
///
/// let router = FastApi::new()
///     .state(Config { greeting: "Hello World" })
///     .get("/", root)
///     .into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State<T>(pub T);

impl<T: 'static> OperationInput for State<T> {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.wiring_mut().require_state::<T>();
        Ok(())
    }
}

impl<T: Clone + Send + Sync + 'static> FromRequestParts<()> for State<T> {
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        (): &(),
    ) -> impl Future<Output = Result<Self, Response>> + Send {
        let value = RequestContext::of(parts).and_then(|context| context.state());
        ready(value.map(State).ok_or_else(internal_server_error))
    }
}
