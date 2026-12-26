//! Errors a handler answers on purpose: FastAPI's `HTTPException`.
//!
//! [`HttpError`] carries its status as a value, chosen when the handler
//! runs, so it documents nothing; [`StatusError<CODE>`] carries it in its
//! type, so it documents itself. Both answer FastAPI's format: the status,
//! `content-type: application/json`, the body `{"detail": <detail>}` and the
//! extra headers.

use std::fmt;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::definitions::Definitions;
use crate::operation::{Operation, OperationError, ResponseDoc, RouteInfo, is_body_less};
use crate::response::{OperationOutput, internal_server_error};
use crate::schema::{JsonSchema, ObjectSchema, Schema};

/// The content type of an error's body, as `Json` sends it.
const APPLICATION_JSON: &str = "application/json";

/// The headers added to an error, boxed and only when there are some: an
/// error is the `Err` side of a `Result`, and a `HeaderMap` inline would make
/// every such `Result` several times larger.
type Headers = Option<Box<HeaderMap>>;

/// An error answered with a status chosen when the handler runs: FastAPI's
/// `raise HTTPException(status_code, detail, headers)`.
///
/// It answers `status` with `content-type: application/json` and the body
/// `{"detail": <detail>}`, where the detail is any JSON value (a string in
/// the common case), plus the headers added with
/// [`with_header`](HttpError::with_header). A status whose responses have no
/// body (`1xx`, `204`, `205`, `304`) is sent without a body, `Content-Type`
/// or `Content-Length`, with the other headers.
///
/// The status is a [`StatusCode`], so it is always a valid one. Since it is
/// only known when the handler runs, `HttpError` documents nothing in the
/// OpenAPI document; use [`StatusError<CODE>`] for an error whose status is
/// fixed, which documents itself.
///
/// Return it as the error side of a `Result`; `?` converts any error that
/// implements `From<E> for HttpError`, such as an enum of your own or a
/// [`StatusError`].
///
/// # Examples
///
/// ```
/// use axum::http::{HeaderName, HeaderValue, StatusCode};
/// use fastapi_rust::{FastApi, HttpError, Json, Path};
///
/// async fn read_item(Path(id): Path<u32>) -> Result<Json<u32>, HttpError> {
///     if id == 1 {
///         Ok(Json(id))
///     } else {
///         Err(HttpError::new(StatusCode::NOT_FOUND, "Item not found").with_header(
///             HeaderName::from_static("x-error"),
///             HeaderValue::from_static("There goes my error"),
///         ))
///     }
/// }
///
/// let app = FastApi::new().get("/items/{id}", read_item);
/// ```
///
/// An error enum of your own, turned into an `HttpError` by `?`:
///
/// ```
/// use axum::http::StatusCode;
/// use fastapi_rust::{HttpError, Json};
///
/// enum StoreError {
///     Missing(u32),
///     Locked,
/// }
///
/// impl From<StoreError> for HttpError {
///     fn from(error: StoreError) -> Self {
///         match error {
///             StoreError::Missing(id) => HttpError::new(StatusCode::NOT_FOUND, format!("item {id} not found")),
///             StoreError::Locked => HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "locked"),
///         }
///     }
/// }
///
/// fn find(id: u32) -> Result<u32, StoreError> {
///     if id == 1 { Ok(10) } else { Err(StoreError::Missing(id)) }
/// }
///
/// async fn price(id: u32) -> Result<Json<u32>, HttpError> {
///     Ok(Json(find(id)?))
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    status: StatusCode,
    detail: Value,
    headers: Headers,
}

impl HttpError {
    /// An error answered with `status` and the body `{"detail": <detail>}`.
    ///
    /// `detail` is anything that converts into a JSON value: a `&str` or a
    /// `String`, a number, a [`serde_json::Value`] built with `json!`.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::HttpError;
    /// use serde_json::json;
    ///
    /// let error = HttpError::new(StatusCode::CONFLICT, json!({"field": "name", "msg": "taken"}));
    ///
    /// assert_eq!(error.detail()["field"], "name");
    /// ```
    #[must_use]
    pub fn new(status: StatusCode, detail: impl Into<Value>) -> Self {
        Self {
            status,
            detail: detail.into(),
            headers: None,
        }
    }

    /// Adds a header to the answer, after any value already added for
    /// `name`.
    ///
    /// A `content-type` header replaces `application/json`, as in FastAPI
    /// (for a status whose responses have no body, it is dropped with the
    /// body). `content-length` and `transfer-encoding` are never sent as
    /// given: the framework frames the body itself, with its real length, so
    /// a value that disagrees with it cannot corrupt the connection.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::{HeaderValue, StatusCode, header};
    /// use axum::response::IntoResponse;
    /// use fastapi_rust::HttpError;
    ///
    /// let response = HttpError::new(StatusCode::UNAUTHORIZED, "Not authenticated")
    ///     .with_header(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))
    ///     .into_response();
    ///
    /// assert_eq!(response.headers()["www-authenticate"], "Bearer");
    /// ```
    #[must_use]
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers
            .get_or_insert_with(Box::default)
            .append(name, value);
        self
    }

    /// The status the error is answered with.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::HttpError;
    ///
    /// assert_eq!(HttpError::new(StatusCode::GONE, "gone").status(), StatusCode::GONE);
    /// ```
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// The detail sent as `{"detail": <detail>}`.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::HttpError;
    ///
    /// assert_eq!(HttpError::new(StatusCode::GONE, "gone").detail(), "gone");
    /// ```
    #[must_use]
    pub fn detail(&self) -> &Value {
        &self.detail
    }
}

impl fmt::Display for HttpError {
    /// The status and the detail as JSON: `404 Not Found: "Item not found"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.status, self.detail)
    }
}

impl std::error::Error for HttpError {}

impl IntoResponse for HttpError {
    /// Answers `status` with `{"detail": <detail>}` as `application/json`,
    /// then the headers, except `content-length` and `transfer-encoding`;
    /// no body, `content-type` or `content-length` for a status whose
    /// responses have none.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use axum::response::IntoResponse;
    /// use fastapi_rust::HttpError;
    ///
    /// let response = HttpError::new(StatusCode::NOT_FOUND, "Item not found").into_response();
    ///
    /// assert_eq!(response.status(), StatusCode::NOT_FOUND);
    /// assert_eq!(response.headers()["content-type"], "application/json");
    /// ```
    fn into_response(self) -> Response {
        let body_less = is_body_less(self.status.as_u16());
        let mut response = if body_less {
            Response::new(Body::empty())
        } else {
            let Ok(body) = detail_body(&self.detail) else {
                // A `Value` always serializes; answer 500 rather than panic.
                return internal_server_error();
            };
            let mut response = Response::new(Body::from(body));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(APPLICATION_JSON),
            );
            response
        };
        *response.status_mut() = self.status;
        let headers = response.headers_mut();
        if let Some(added) = self.headers {
            // The first value of each name replaces what is there, so a
            // `content-type` of the error's replaces `application/json`.
            headers.extend(*added);
        }
        // The framing follows the body actually sent: a length or an
        // encoding that disagrees with it would corrupt the connection.
        headers.remove(header::CONTENT_LENGTH);
        headers.remove(header::TRANSFER_ENCODING);
        if body_less {
            headers.remove(header::CONTENT_TYPE);
        }
        response
    }
}

// The status is only known when the handler runs.
impl OperationOutput for HttpError {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }

    fn is_raised(&self) -> bool {
        true
    }
}

/// `{"detail": <detail>}`, written in one buffer.
fn detail_body(detail: &Value) -> serde_json::Result<Vec<u8>> {
    let mut body = Vec::with_capacity(64);
    body.extend_from_slice(br#"{"detail":"#);
    serde_json::to_writer(&mut body, detail)?;
    body.push(b'}');
    Ok(body)
}

/// An error answered with the status `CODE`: `StatusError<404>`.
///
/// It answers as [`HttpError`] does, with the status `CODE`, and documents
/// itself: a `CODE` response whose content is the named schema `HTTPError`,
/// `{"detail": <any JSON value>}`, published once under
/// `components.schemas`. Build it with `StatusError::new(detail)`; the code
/// comes from the type. `?` turns it into an `HttpError`.
///
/// `CODE` must be between 100 and 999, or the program does not compile (the
/// check runs when the code is generated: `cargo build` and `cargo test`
/// report it, `cargo check` does not). A `CODE` whose responses have no body
/// (`1xx`, `204`, `205`, `304`) is rejected when the route is registered with
/// [`OperationError::ResponseContentNotAllowed`].
///
/// An error enum of your own documents each status it answers by calling
/// `StatusError::<CODE>::describe` from its
/// [`OperationOutput`] implementation.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Json, Path, StatusError};
///
/// async fn read_item(Path(id): Path<u32>) -> Result<Json<u32>, StatusError<404>> {
///     if id == 1 { Ok(Json(id)) } else { Err(StatusError::new("Item not found")) }
/// }
///
/// let app = FastApi::new().get("/items/{id}", read_item);
/// ```
///
/// An error enum that documents both statuses it answers:
///
/// ```
/// use axum::response::{IntoResponse, Response};
/// use fastapi_rust::{Operation, OperationError, OperationOutput, RouteInfo, StatusError};
///
/// enum UpdateError {
///     Missing,
///     Stale,
/// }
///
/// impl IntoResponse for UpdateError {
///     fn into_response(self) -> Response {
///         match self {
///             UpdateError::Missing => StatusError::<404>::new("Item not found").into_response(),
///             UpdateError::Stale => StatusError::<409>::new("Item changed").into_response(),
///         }
///     }
/// }
///
/// impl OperationOutput for UpdateError {
///     fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         StatusError::<404>::describe(route, operation)?;
///         StatusError::<409>::describe(route, operation)
///     }
/// }
/// ```
///
/// A code outside `100..=999` is a compile error:
///
/// ```compile_fail
/// use fastapi_rust::{FastApi, StatusError};
///
/// let app = FastApi::new().get("/", || async { StatusError::<1000>::new("no") });
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusError<const CODE: u16> {
    detail: Value,
    headers: Headers,
}

impl<const CODE: u16> StatusError<CODE> {
    /// Fails to compile for a `CODE` outside `100..=999`, the range `http`
    /// accepts. Evaluated wherever it is used, for each `CODE`.
    const VALID: () = assert!(
        CODE >= 100 && CODE <= 999,
        "the status code of `StatusError` must be between 100 and 999"
    );

    /// An error answered with `CODE` and the body `{"detail": <detail>}`.
    ///
    /// Building one with a `CODE` outside `100..=999` does not compile.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::StatusError;
    ///
    /// let error = StatusError::<404>::new("Item not found");
    ///
    /// assert_eq!(error.detail(), "Item not found");
    /// ```
    ///
    /// ```compile_fail
    /// use fastapi_rust::StatusError;
    ///
    /// let error = StatusError::<1000>::new("too high");
    /// ```
    #[must_use]
    pub fn new(detail: impl Into<Value>) -> Self {
        let () = Self::VALID;
        Self {
            detail: detail.into(),
            headers: None,
        }
    }

    /// Adds a header to the answer, as [`HttpError::with_header`] does.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::{HeaderName, HeaderValue};
    /// use axum::response::IntoResponse;
    /// use fastapi_rust::StatusError;
    ///
    /// let response = StatusError::<404>::new("Item not found")
    ///     .with_header(HeaderName::from_static("x-error"), HeaderValue::from_static("missing"))
    ///     .into_response();
    ///
    /// assert_eq!(response.status(), 404);
    /// assert_eq!(response.headers()["x-error"], "missing");
    /// ```
    #[must_use]
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers
            .get_or_insert_with(Box::default)
            .append(name, value);
        self
    }

    /// The detail sent as `{"detail": <detail>}`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::StatusError;
    ///
    /// assert_eq!(StatusError::<410>::new("gone").detail(), "gone");
    /// ```
    #[must_use]
    pub fn detail(&self) -> &Value {
        &self.detail
    }
}

impl<const CODE: u16> From<StatusError<CODE>> for HttpError {
    /// The same error, with `CODE` as its status.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::{HttpError, StatusError};
    ///
    /// let error = HttpError::from(StatusError::<404>::new("Item not found"));
    ///
    /// assert_eq!(error.status(), StatusCode::NOT_FOUND);
    /// ```
    fn from(error: StatusError<CODE>) -> Self {
        let () = StatusError::<CODE>::VALID;
        // `VALID` makes the fallback unreachable; answer 500 rather than panic.
        let status = StatusCode::from_u16(CODE).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        Self {
            status,
            detail: error.detail,
            headers: error.headers,
        }
    }
}

impl<const CODE: u16> fmt::Display for StatusError<CODE> {
    /// The status and the detail as JSON: `404 Not Found: "Item not found"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match StatusCode::from_u16(CODE) {
            Ok(status) => write!(f, "{status}: {}", self.detail),
            Err(_) => write!(f, "{CODE}: {}", self.detail),
        }
    }
}

impl<const CODE: u16> std::error::Error for StatusError<CODE> {}

impl<const CODE: u16> IntoResponse for StatusError<CODE> {
    fn into_response(self) -> Response {
        HttpError::from(self).into_response()
    }
}

impl<const CODE: u16> OperationOutput for StatusError<CODE> {
    /// Documents `CODE` with the content `application/json` and the schema
    /// `HTTPError`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, Operation, OperationOutput, PathTemplate, RouteInfo, StatusError};
    ///
    /// let template = PathTemplate::parse("/items")?;
    /// let mut operation = Operation::default();
    /// StatusError::<404>::describe(&RouteInfo::new(Method::Get, &template), &mut operation)?;
    ///
    /// assert_eq!(
    ///     operation.to_value()["responses"]["404"]["content"]["application/json"]["schema"]["$ref"],
    ///     "#/components/schemas/HTTPError",
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let () = Self::VALID;
        let schema = operation.schema_of::<DetailBody>();
        operation.add_response(CODE, ResponseDoc::content(APPLICATION_JSON, schema))
    }

    fn is_raised(&self) -> bool {
        true
    }
}

/// The body of an error, `{"detail": <any JSON value>}`, documented under
/// the name `HTTPError`.
struct DetailBody;

impl Schema for DetailBody {
    fn schema() -> JsonSchema {
        JsonSchema::reference("HTTPError")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("HTTPError", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().required("detail", definitions.schema_of::<Value>()),
            )
        });
    }
}
