//! Errors reported when an app is built or served.

use std::fmt;

use crate::definitions::SchemaError;
use crate::docs::DOCS_PATH;
use crate::openapi::OPENAPI_PATH;
use crate::operation::OperationError;
use crate::path_template::PathTemplateError;
use crate::registry::Method;

/// Why one route of an app was rejected.
///
/// Every variant carries the method and the path text exactly as they were
/// passed to the route method, so the message points at the line to fix.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Method, RouteError};
///
/// let error = FastApi::new()
///     .get("/openapi.json", || async { "mine" })
///     .into_router()
///     .unwrap_err();
///
/// assert_eq!(
///     error.errors(),
///     [RouteError::ReservedPath {
///         method: Method::Get,
///         path: "/openapi.json".to_owned(),
///     }]
/// );
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    /// The prefix of an [`ApiRouter`](crate::ApiRouter) cannot go before a
    /// path. The routes of that router are not looked at.
    InvalidPrefix {
        /// The prefix as it was given.
        prefix: String,
        /// What is wrong with it.
        error: PrefixError,
    },
    /// The `operation_id` given to a route is also the one of another route.
    DuplicateOperationId {
        /// The method of the second route with the id.
        method: Method,
        /// Its path.
        path: String,
        /// The repeated id.
        operation_id: String,
    },
    /// The path is not a valid template.
    InvalidPath {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// What is wrong with it.
        error: PathTemplateError,
    },
    /// This method is already registered for this path.
    DuplicateRoute {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
    },
    /// A path of the same shape is registered with other parameter names, as
    /// `/items/{id}` and `/items/{item_id}`.
    ConflictingParamNames {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// The registered path it clashes with.
        existing: String,
    },
    /// The path is one fastapi-rust serves itself: `/openapi.json` or `/docs`.
    ReservedPath {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
    },
    /// The handler's arguments or return type do not describe a consistent
    /// operation, for example two `Path` arguments, or a `Result` whose two
    /// sides document the same status with different content.
    InvalidHandler {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// What is wrong with the arguments or the return type.
        error: OperationError,
    },
    /// A named schema the handler's types register cannot be published:
    /// two different types claim one name (also across routes), a name is
    /// not valid, or a schema refers to a name nothing defines. A route with
    /// several problems has one error per problem.
    InvalidSchema {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// What is wrong with the schemas.
        error: SchemaError,
    },
    /// The route asks for a [`State`](crate::State) the app was not given.
    /// Add it with [`FastApi::state`](crate::FastApi::state).
    MissingState {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// The type of the value, as `std::any::type_name` writes it.
        type_name: &'static str,
    },
    /// Dependencies of the route need each other, because of an
    /// [override](crate::FastApi::override_dependency): without one, a cycle
    /// does not compile.
    DependencyCycle {
        /// The method of the route.
        method: Method,
        /// The path text.
        path: String,
        /// The dependencies, as `std::any::type_name` writes them: each one
        /// asks for the next, and the last for the first.
        dependencies: Vec<&'static str>,
    },
}

/// Every route error of an app, in the order the routes were registered;
/// then, in the same order, what the accepted routes need and do not have.
///
/// Returned by [`FastApi::into_router`](crate::FastApi::into_router) and,
/// inside [`ServeError::Build`], by [`FastApi::serve`](crate::FastApi::serve).
/// It is never empty.
///
/// # Examples
///
/// ```
/// use fastapi_rust::FastApi;
///
/// let error = FastApi::new()
///     .get("items", || async { "no slash" })
///     .get("/x?y", || async { "question mark" })
///     .into_router()
///     .unwrap_err();
///
/// assert_eq!(error.errors().len(), 2);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    errors: Vec<RouteError>,
}

/// Why [`FastApi::serve`](crate::FastApi::serve) stopped.
///
/// Its message is the message of the error it wraps.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, ServeError};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let result = FastApi::new()
///     .get("items", || async { "no slash" })
///     .serve("127.0.0.1:0")
///     .await;
///
/// assert!(matches!(result, Err(ServeError::Build(_))));
/// # }
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub enum ServeError {
    /// The app has invalid routes; nothing was bound.
    Build(BuildError),
    /// Binding the address or serving failed.
    Io(std::io::Error),
}

impl BuildError {
    pub(crate) fn new(errors: Vec<RouteError>) -> Self {
        Self { errors }
    }

    /// The route errors, in registration order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{FastApi, Method, PathTemplateError, RouteError};
    ///
    /// let error = FastApi::new()
    ///     .get("items", || async { "no slash" })
    ///     .into_router()
    ///     .unwrap_err();
    ///
    /// assert_eq!(
    ///     error.errors(),
    ///     [RouteError::InvalidPath {
    ///         method: Method::Get,
    ///         path: "items".to_owned(),
    ///         error: PathTemplateError::MissingLeadingSlash,
    ///     }]
    /// );
    /// ```
    #[must_use]
    pub fn errors(&self) -> &[RouteError] {
        &self.errors
    }
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPrefix { prefix, error } => {
                write!(f, "router prefix `{prefix}`: {error}")
            }
            Self::DuplicateOperationId {
                method,
                path,
                operation_id,
            } => write!(
                f,
                "{method} `{path}`: another route has the operation id `{operation_id}`"
            ),
            Self::InvalidPath {
                method,
                path,
                error,
            } => write!(f, "{method} `{path}`: {error}"),
            Self::DuplicateRoute { method, path } => {
                write!(f, "{method} `{path}`: this route is already registered")
            }
            Self::ConflictingParamNames {
                method,
                path,
                existing,
            } => write!(
                f,
                "{method} `{path}`: names its parameters differently from the \
                 registered `{existing}`; use the same names"
            ),
            Self::ReservedPath { method, path } => {
                write!(f, "{method} `{path}`: this path is reserved")?;
                match path.as_str() {
                    DOCS_PATH => f.write_str(" for the Swagger UI page"),
                    OPENAPI_PATH => f.write_str(" for the OpenAPI document"),
                    _ => Ok(()),
                }
            }
            Self::InvalidHandler {
                method,
                path,
                error,
            } => write!(f, "{method} `{path}`: {error}"),
            Self::InvalidSchema {
                method,
                path,
                error,
            } => write!(f, "{method} `{path}`: {error}"),
            Self::MissingState {
                method,
                path,
                type_name,
            } => write!(
                f,
                "{method} `{path}`: needs a `{type_name}`; add it with `FastApi::state`"
            ),
            Self::DependencyCycle {
                method,
                path,
                dependencies,
            } => {
                write!(f, "{method} `{path}`: these dependencies need each other: ")?;
                for name in dependencies {
                    write!(f, "`{name}` -> ")?;
                }
                write!(f, "`{}`", dependencies.first().copied().unwrap_or_default())
            }
        }
    }
}

/// Why the prefix of an [`ApiRouter`](crate::ApiRouter) was refused.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{ApiRouter, FastApi, PrefixError, RouteError};
///
/// let error = FastApi::new()
///     .include_router(ApiRouter::new().prefix("/users/"))
///     .into_router()
///     .unwrap_err();
///
/// assert_eq!(
///     error.errors(),
///     [RouteError::InvalidPrefix {
///         prefix: "/users/".to_owned(),
///         error: PrefixError::TrailingSlash,
///     }]
/// );
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefixError {
    /// It is not a valid path.
    Path(PathTemplateError),
    /// It ends with `/`, and the paths after it start with one.
    TrailingSlash,
}

impl fmt::Display for PrefixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => error.fmt(f),
            Self::TrailingSlash => f.write_str(
                "a prefix must not end with `/`, because the paths after it start with one",
            ),
        }
    }
}

impl std::error::Error for PrefixError {}

// The message already includes the path or operation error, so it is not
// repeated as the source.
impl std::error::Error for RouteError {}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.errors.len();
        let noun = if count == 1 { "route" } else { "routes" };
        write!(f, "{count} invalid {noun}:")?;
        for error in &self.errors {
            write!(f, "\n- {error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for BuildError {}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
        }
    }
}

// Transparent: the message is the inner error's, so the source is the inner
// error's source, not the inner error itself.
impl std::error::Error for ServeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Build(error) => error.source(),
            Self::Io(error) => error.source(),
        }
    }
}

impl From<BuildError> for ServeError {
    fn from(error: BuildError) -> Self {
        Self::Build(error)
    }
}

impl From<std::io::Error> for ServeError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
