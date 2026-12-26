//! What a handler answers, and how its return type documents it.
//!
//! When a route is registered, the handler's return type is asked to
//! [`describe`](OperationOutput::describe) the responses it produces, after
//! the arguments have described what they read. [`Json<T>`](crate::Json)
//! documents a `200` with the schema of `T`, [`Status<CODE, T>`] moves what
//! `T` documents to `CODE` and answers with `CODE`, and a `Result` documents
//! both of its sides. A return type whose status is only known when the
//! handler runs (`StatusCode`, `Response`, `(StatusCode, T)`) documents
//! nothing; [`Undocumented`] does the same for any other response.

use std::borrow::Cow;

use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use crate::json::JsonRejection;
use crate::operation::{Operation, OperationError, ResponseDoc, RouteInfo, is_body_less};
use crate::path::PathRejection;
use crate::schema::{JsonSchema, ObjectSchema, Schema};
use crate::validation::ValidationError;

/// The content type `axum` sends for text: `String`, `&str` and `Cow<str>`.
const TEXT_PLAIN: &str = "text/plain; charset=utf-8";
/// The content type `axum` sends for [`Html`].
const TEXT_HTML: &str = "text/html; charset=utf-8";

/// A handler return type that documents the response it produces.
///
/// Every return type of a handler registered on [`FastApi`](crate::fastapi-rust)
/// must implement it: when the route is registered, its `describe` runs once,
/// after the arguments', to document the route's responses. It is
/// implemented for:
///
/// | Return type | Documented as |
/// |-------------|---------------|
/// | [`Json<T>`](crate::Json), `T: Schema` | `200`, `application/json`, the schema of `T` |
/// | `String`, `&'static str`, `Cow<'static, str>` | `200`, `text/plain; charset=utf-8`, a string |
/// | [`Html<T>`] | `200`, `text/html; charset=utf-8`, a string |
/// | `()` | `200`, no content |
/// | [`Status<CODE, T>`] | what `T` documents, under `CODE`; `CODE` without content when `T` documents no response |
/// | `Result<T, E>` | what `T` documents and what `E` documents |
/// | [`ValidationError`](crate::ValidationError) | `422 Validation Error`, the entry validating extractors add (a documented response: no default `200` beside it) |
/// | [`PathRejection`](crate::PathRejection) | `422` and `500` (text) |
/// | [`JsonRejection`](crate::JsonRejection) | `400` and `413` (text), `415` (`{"detail": string}`) and `422` |
/// | [`StatusError<CODE>`](crate::StatusError) | `CODE`, `application/json`, the named schema `HTTPError` (`{"detail": ...}`) |
/// | `StatusCode`, `Response`, `(StatusCode, T)`, [`HttpError`](crate::HttpError), [`Undocumented<T>`], `Infallible` | nothing |
///
/// A route whose return type documents nothing is documented as
/// `200 Successful Response` without content.
///
/// # Examples
///
/// A return type written outside the crate, always answered with `201`:
///
/// ```
/// use axum::http::StatusCode;
/// use axum::response::{IntoResponse, Response};
/// use fastapi_rust::{FastApi, Json, Operation, OperationError, OperationOutput, ResponseDoc, RouteInfo, Schema};
///
/// /// The id of a new resource.
/// struct NewId(u64);
///
/// impl IntoResponse for NewId {
///     fn into_response(self) -> Response {
///         (StatusCode::CREATED, Json(self.0)).into_response()
///     }
/// }
///
/// impl OperationOutput for NewId {
///     fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         operation.add_response(201, ResponseDoc::content("application/json", u64::schema()))
///     }
/// }
///
/// let app = FastApi::new().post("/ids", || async { NewId(7) });
/// ```
///
/// `impl IntoResponse` names no type that could document itself, so it is
/// not accepted as a return type:
///
/// ```compile_fail
/// use axum::response::IntoResponse;
/// use fastapi_rust::FastApi;
///
/// async fn hello() -> impl IntoResponse {
///     "hello"
/// }
///
/// let app = FastApi::new().get("/", hello);
/// ```
///
/// Wrapped in [`Undocumented`], it is, and left out of the document:
///
/// ```
/// use axum::response::IntoResponse;
/// use fastapi_rust::{FastApi, Undocumented};
///
/// async fn hello() -> Undocumented<impl IntoResponse> {
///     Undocumented("hello")
/// }
///
/// let app = FastApi::new().get("/", hello);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be returned by a fastapi-rust handler: it does not document its response",
    label = "does not implement `OperationOutput`",
    note = "wrap it in `fastapi_rust::Undocumented<{Self}>` to leave it out of the OpenAPI document, or implement `OperationOutput` for a type of your own"
)]
pub trait OperationOutput {
    /// Documents the responses this type produces in `operation`.
    ///
    /// # Errors
    ///
    /// Returns the [`OperationError`] of the `Operation` method that refused
    /// the description, such as [`OperationError::ConflictingResponse`]; the
    /// route is then rejected with
    /// [`RouteError::InvalidHandler`](crate::RouteError::InvalidHandler).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Created, Json, Method, Operation, OperationOutput, PathTemplate, RouteInfo};
    ///
    /// let template = PathTemplate::parse("/items")?;
    /// let route = RouteInfo::new(Method::Post, &template);
    /// let mut operation = Operation::default();
    /// <Created<Json<String>> as OperationOutput>::describe(&route, &mut operation)?;
    ///
    /// assert_eq!(
    ///     operation.to_value()["responses"]["201"]["content"]["application/json"]["schema"]["type"],
    ///     "string",
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;

    /// True when this value is an error, what FastAPI would `raise`: the
    /// [cleanups](crate::Cleanup) of the request then get
    /// [`Outcome::Failure`](crate::Outcome::Failure).
    ///
    /// `Err` is one, and so is an error type returned alone. Everything else
    /// is an answer, whatever its status. Implement it for a type of yours
    /// that is sometimes an error, such as an enum.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{HttpError, OperationOutput, StatusError};
    ///
    /// assert!(Err::<(), _>(StatusError::<404>::new("no")).is_raised());
    /// assert!(!Ok::<(), HttpError>(()).is_raised());
    /// ```
    fn is_raised(&self) -> bool {
        false
    }
}

/// `T` answered with the status `CODE`: `Status<201, Json<Item>>`.
///
/// The response carries `CODE` whatever status `T` would have given, a
/// server error answered on purpose (an [`HttpError`](crate::HttpError) or a
/// [`StatusError`](crate::StatusError) of `5xx`) included. Only a failure of
/// the framework itself, such as `Json` failing to serialize its value, is
/// sent untouched, as the `500` it is. The documentation lists what `T`
/// documents under `CODE` instead of its own status: for a
/// [`ValidationError`], its body as `application/json` content, in place of
/// the `422` entry. Build it with `Status(value)`; the code comes
/// from the return type. [`Created`], [`Accepted`] and [`NoContent`] name the
/// common codes.
///
/// `CODE` must be between 100 and 999, or the program does not compile. The
/// check runs when the code is generated, so `cargo build` and `cargo test`
/// report it; `cargo check` does not.
/// Content under a status whose responses have no body (`1xx`, `204`, `205`,
/// `304`), such as `Status<204, Json<T>>`, is rejected when the route is
/// registered with [`OperationError::ResponseContentNotAllowed`]; whatever
/// `T` answers, such a status is sent without a body, `Content-Type` or
/// `Content-Length`.
///
/// Since `CODE` replaces any status `T` answers, wrapping a `Result` in
/// `Status` sends its error side with `CODE` too. Wrap each side instead:
/// `Result<Status<201, Json<Item>>, Status<409, String>>`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Json, Status};
///
/// async fn create() -> Status<201, Json<u32>> {
///     Status(Json(1))
/// }
///
/// let app = FastApi::new().post("/items", create);
/// ```
///
/// A code outside `100..=999` is a compile error:
///
/// ```compile_fail
/// use fastapi_rust::{FastApi, Status};
///
/// async fn create() -> Status<1000, String> {
///     Status(String::new())
/// }
///
/// let app = FastApi::new().post("/items", create);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Status<const CODE: u16, T>(pub T);

/// `T` answered with `201 Created`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Created, FastApi, Json, Status};
///
/// async fn create() -> Created<Json<u32>> {
///     Status(Json(1))
/// }
///
/// let app = FastApi::new().post("/items", create);
/// ```
pub type Created<T> = Status<201, T>;

/// `T` answered with `202 Accepted`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Accepted, FastApi, Status};
///
/// async fn enqueue() -> Accepted<&'static str> {
///     Status("queued")
/// }
///
/// let app = FastApi::new().post("/jobs", enqueue);
/// ```
pub type Accepted<T> = Status<202, T>;

/// An empty `204 No Content` answer.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, NoContent, Status};
///
/// async fn remove() -> NoContent {
///     Status(())
/// }
///
/// let app = FastApi::new().delete("/items/{id}", remove);
/// ```
pub type NoContent = Status<204, ()>;

impl<const CODE: u16, T> Status<CODE, T> {
    /// Fails to compile for a `CODE` outside `100..=999`, the range `http`
    /// accepts. Evaluated wherever it is used, for each `CODE`.
    const VALID: () = assert!(
        CODE >= 100 && CODE <= 999,
        "the status code of `Status` must be between 100 and 999"
    );
}

impl<const CODE: u16, T: IntoResponse> IntoResponse for Status<CODE, T> {
    /// Builds `T`'s response and gives it the status `CODE`.
    ///
    /// A `500` the framework built for its own failure, such as `Json`
    /// failing to serialize, is sent untouched: it is a failure, not the
    /// answer `CODE` names. Any other status, a `5xx` answered on purpose
    /// included, becomes `CODE`. For a status whose responses have no body
    /// (`1xx`, `204`, `205`, `304`), the body and its `Content-Type` and
    /// `Content-Length` are dropped.
    fn into_response(self) -> Response {
        let () = Self::VALID;
        let mut response = self.0.into_response();
        if response.extensions().get::<InternalFailure>().is_some() {
            return response;
        }
        let Ok(status) = StatusCode::from_u16(CODE) else {
            // `VALID` makes this unreachable; answer 500 rather than panic.
            return internal_server_error();
        };
        *response.status_mut() = status;
        if is_body_less(CODE) {
            let headers = response.headers_mut();
            headers.remove(header::CONTENT_TYPE);
            headers.remove(header::CONTENT_LENGTH);
            *response.body_mut() = Body::empty();
        }
        response
    }
}

/// Marks a response the framework built for its own failure, such as a
/// value `Json` could not serialize: [`Status`] keeps its status, where it
/// replaces any status a value answered on purpose.
#[derive(Clone, Copy)]
pub(crate) struct InternalFailure;

/// Marks the response of an error that was raised, for the cleanups of the
/// request.
#[derive(Clone, Copy)]
pub(crate) struct Raised;

/// Marks `response` as the answer to a raised error.
pub(crate) fn raised(mut response: Response) -> Response {
    response.extensions_mut().insert(Raised);
    response
}

/// Marks `response` as the framework's own failure, which is a raised error
/// too.
pub(crate) fn internal_failure(mut response: Response) -> Response {
    response.extensions_mut().insert(InternalFailure);
    raised(response)
}

/// `500 Internal Server Error`, marked as the framework's own failure.
pub(crate) fn internal_server_error() -> Response {
    internal_failure(StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

impl<const CODE: u16, T: OperationOutput> OperationOutput for Status<CODE, T> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let () = Self::VALID;
        operation.with_status(CODE, |inner| T::describe(route, inner))
    }

    fn is_raised(&self) -> bool {
        self.0.is_raised()
    }
}

/// Any response, left out of the documentation on purpose.
///
/// Use it for a return type that does not implement [`OperationOutput`],
/// such as a type from another crate, or to keep a response out of the
/// document. The route is then documented as `200 Successful Response`
/// without content, whatever it answers.
///
/// What it holds is not known to be an answer or an error either, so for the
/// [cleanups](crate::Cleanup) of the request a `4xx` or a `5xx` is an error.
/// Write `Result<Undocumented<T>, E>` rather than `Undocumented<Result<T, E>>`.
///
/// # Examples
///
/// ```
/// use axum::http::StatusCode;
/// use fastapi_rust::{FastApi, Undocumented};
///
/// async fn legacy() -> Undocumented<(StatusCode, [(&'static str, &'static str); 1], &'static str)> {
///     Undocumented((StatusCode::OK, [("x-legacy", "1")], "old"))
/// }
///
/// let app = FastApi::new().get("/legacy", legacy);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Undocumented<T>(pub T);

impl<T: IntoResponse> IntoResponse for Undocumented<T> {
    fn into_response(self) -> Response {
        let response = self.0.into_response();
        let status = response.status();
        if status.is_client_error() || status.is_server_error() {
            raised(response)
        } else {
            response
        }
    }
}

impl<T> OperationOutput for Undocumented<T> {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}

// The schema goes through `schema_of`, so a struct's named schema is
// registered and published under `components.schemas`.
impl<T: Schema> OperationOutput for crate::Json<T> {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let schema = operation.schema_of::<T>();
        operation.add_response(200, ResponseDoc::content("application/json", schema))
    }
}

/// Implements `OperationOutput` for text types, documented as a `200` plain
/// text string.
macro_rules! documents_text {
    ($($ty:ty),*) => {
        $(
            impl OperationOutput for $ty {
                fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
                    operation.add_response(200, ResponseDoc::content(TEXT_PLAIN, JsonSchema::String))
                }
            }
        )*
    };
}

documents_text!(String, &'static str, Cow<'static, str>);

impl<T> OperationOutput for Html<T> {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_response(200, ResponseDoc::content(TEXT_HTML, JsonSchema::String))
    }
}

impl OperationOutput for () {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_response(200, ResponseDoc::empty())
    }
}

impl<T: OperationOutput, E: OperationOutput> OperationOutput for Result<T, E> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        T::describe(route, operation)?;
        E::describe(route, operation)
    }

    fn is_raised(&self) -> bool {
        self.as_ref().map_or(true, T::is_raised)
    }
}

/// Implements `OperationOutput`, documenting nothing, for responses whose
/// status is only known when the handler runs.
macro_rules! documents_nothing {
    ($($ty:ty),*) => {
        $(
            impl OperationOutput for $ty {
                fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
                    Ok(())
                }
            }
        )*
    };
}

documents_nothing!(StatusCode, Response);

impl<T> OperationOutput for (StatusCode, T) {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}

// fastapi-rust's own answers document what they send.

// The `422` of a [`ValidationError`] is the entry the extractors that
// validate add, so a route documents it once whoever adds it. Answered by
// the handler, it is a documented response: no default `200` beside it.
impl OperationOutput for ValidationError {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.answers_validation();
        Ok(())
    }

    fn is_raised(&self) -> bool {
        true
    }
}

// `422` for values that do not convert; `500` with a text message for a
// route whose parameter count does not match, which only happens outside
// `FastApi`.
impl OperationOutput for PathRejection {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        ValidationError::describe(route, operation)?;
        operation.add_response(500, ResponseDoc::content(TEXT_PLAIN, JsonSchema::String))
    }

    fn is_raised(&self) -> bool {
        true
    }
}

// `415` with `{"detail": ...}` for a wrong `Content-Type`; `400` and `413`
// with `axum`'s text message for a body that cannot be read or is over the
// limit; `422` for a body that is not the expected JSON.
impl OperationOutput for JsonRejection {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_response(400, ResponseDoc::content(TEXT_PLAIN, JsonSchema::String))?;
        operation.add_response(413, ResponseDoc::content(TEXT_PLAIN, JsonSchema::String))?;
        let detail = ObjectSchema::new().required("detail", JsonSchema::String);
        operation.add_response(
            415,
            ResponseDoc::content("application/json", JsonSchema::Object(detail)),
        )?;
        ValidationError::describe(route, operation)
    }

    fn is_raised(&self) -> bool {
        true
    }
}

// The error side of a handler that cannot fail is never answered.
impl OperationOutput for std::convert::Infallible {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}
