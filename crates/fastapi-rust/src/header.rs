//! Typed request headers: `Header<T>`.
//!
//! `Header<T>` reads the named group of parameters `T` ([`Params`]) from the
//! request headers, with the same parsers and errors as `Query` and `Path`,
//! and documents each one in OpenAPI with `in: header`. Every reading and
//! validation rule is the shared core's ([`params`]); this module only says
//! where the values come from.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName};

use crate::operation::{Operation, OperationError, OperationInput, ParameterLocation, RouteInfo};
use crate::params::{self, ParamSource, Params, RawParam};
use crate::validation::ValidationError;

/// Typed request headers: the extractor for `X-Token: secret`.
///
/// `T` is a named group of parameters, a type that implements [`Params`];
/// each field name is the header name, written in lowercase (`x-token`, not
/// `X-Token`; underscores are not turned into hyphens, unlike FastAPI's
/// `convert_underscores`). A field name that is not a valid lowercase header
/// name is rejected when the route is registered
/// ([`OperationError::InvalidHeaderName`]). Then:
///
/// - names are matched without regard to case: `X-TOKEN` fills `x-token`;
/// - a required header that is absent is a `missing` error, located at
///   `["header", name]`; a header with a default that is absent takes it;
/// - a header sent on several lines takes the last line, unless it is a
///   `Vec`, which takes one item per line, in order; a comma inside a line is
///   not a separator;
/// - a value is taken as sent: it is not trimmed or decoded;
/// - a value that is not valid UTF-8 is a `string_unicode` error, its
///   `input` written with `\xNN` for each invalid byte (FastAPI reads such
///   bytes as Latin-1 instead);
/// - headers `T` does not declare are ignored.
///
/// Every problem is reported in one `422` answer ([`ValidationError`]), in
/// declaration order.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Field, Header, Json, ParamValues, Params};
/// use serde_json::{Value, json};
///
/// struct Auth {
///     token: String,
///     agent: Option<String>,
/// }
///
/// impl Params for Auth {
///     type Values = (String, Option<String>);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("x-token"), Field::new("user-agent"))
///     }
///
///     fn from_values((token, agent): Self::Values) -> Self {
///         Self { token, agent }
///     }
/// }
///
/// async fn me(Header(auth): Header<Auth>) -> Json<Value> {
///     Json(json!({"token": auth.token, "agent": auth.agent}))
/// }
///
/// let app = FastApi::new().get("/me", me);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Header<T>(pub T);

/// The headers of a request, as a [`ParamSource`].
///
/// The values of a name are its lines, in request order, each one
/// [`RawParam::from_bytes`]: text when it is valid UTF-8.
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
///
/// use axum::http::{HeaderMap, HeaderValue};
/// use fastapi_rust::{HeaderSource, ParamSource, RawParam};
///
/// let mut headers = HeaderMap::new();
/// headers.append("x-tag", HeaderValue::from_static("a"));
/// headers.append("X-Tag", HeaderValue::from_static("b, c"));
///
/// let source = HeaderSource::new(&headers);
/// let tags: Vec<RawParam<'_>> = source.values("x-tag").collect();
///
/// assert_eq!(tags, [RawParam::Text(Cow::Borrowed("a")), RawParam::Text(Cow::Borrowed("b, c"))]);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct HeaderSource<'h> {
    headers: &'h HeaderMap,
}

impl<'h> HeaderSource<'h> {
    /// The source over `headers`.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::HeaderMap;
    /// use fastapi_rust::{HeaderSource, ParamSource, ParameterLocation};
    ///
    /// let headers = HeaderMap::new();
    ///
    /// assert_eq!(HeaderSource::new(&headers).location(), ParameterLocation::Header);
    /// ```
    #[must_use]
    pub fn new(headers: &'h HeaderMap) -> Self {
        Self { headers }
    }
}

impl ParamSource for HeaderSource<'_> {
    fn location(&self) -> ParameterLocation {
        ParameterLocation::Header
    }

    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
        // `HeaderMap` compares names without regard to case, and keeps the
        // lines of a header in request order.
        self.headers
            .get_all(name)
            .iter()
            .map(|value| RawParam::from_bytes(value.as_bytes()))
    }
}

/// True when `name` is a valid HTTP header name (a token) in lowercase, the
/// form `HeaderMap` stores and OpenAPI documents.
pub(crate) fn is_lowercase_name(name: &str) -> bool {
    HeaderName::from_bytes(name.as_bytes()).is_ok_and(|header| header.as_str() == name)
}

impl<T: Params> OperationInput for Header<T> {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        params::describe::<T>(ParameterLocation::Header, operation)
    }
}

// `T: Send` because the future holds the result; `axum` requires every
// extractor of a handler to be `Send` anyway.
impl<S: Send + Sync, T: Params + Send> FromRequestParts<S> for Header<T> {
    type Rejection = ValidationError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let source = HeaderSource::new(&parts.headers);
        std::future::ready(params::extract(&source).map(Header))
    }
}
