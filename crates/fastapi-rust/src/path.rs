//! Typed path parameters: `Path<T>`.
//!
//! `Path<T>` reads the parameters of the matched path template, converts
//! each one with [`FromParam`], and documents them in OpenAPI with their
//! types' schemas. A request whose parameters do not convert is answered
//! `422` with one error per bad parameter, in template order.
//!
//! Collecting the errors is part of critical algorithm C6: every reported
//! `(name, input)` is a parameter of the request that failed, every failing
//! parameter is reported, in template order, and its `loc`
//! (`["path", name]`) resolves to its input. The Lean model is `collect` in
//! `proofs/FastapiRustProofs/ErrorLoc.lean`; [`PathParams`] for tuples follows
//! it, one position at a time.

use std::fmt;

use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{FromRequestParts, MatchedPath, OriginalUri, RawPathParams};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::param::FromParam;
use crate::response::internal_failure;
use crate::schema::JsonSchema;
use crate::validation::{ErrorDetail, Loc, ValidationError};

/// Typed path parameters: the extractor for `/items/{id}`-style routes.
///
/// `T` is one [`FromParam`] type for a template with one parameter, or a
/// tuple of them, in template order, for several. The values are
/// percent-decoded before they are converted.
///
/// When the route is registered, `Path<T>` documents each parameter with
/// its type's schema, and the route is rejected with
/// [`OperationError::PathParameterCount`] if `T` does not hold one value per
/// template parameter. At request time, every parameter that does not
/// convert is reported in one `422` answer ([`PathRejection::Invalid`]),
/// including parameters that are not valid UTF-8 once decoded
/// (`string_unicode`, with the raw segment as `input`).
///
/// # Nesting
///
/// Mounting the router of an app under a prefix that has parameters of its
/// own, as `axum::Router::nest("/tenants/{tenant}", router)`, is not
/// supported: `axum` hands the prefix's parameters to the inner routes too,
/// so `Path<T>` sees more values than its template declares and answers
/// `500` ([`PathRejection::WrongCount`]). `axum`'s own `Path` has the same
/// limit. A prefix without parameters (`nest("/api", router)`) works.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Path};
///
/// async fn read_item(Path(id): Path<u32>) -> String {
///     format!("item {id}")
/// }
///
/// async fn read_user_item(Path((user_id, name)): Path<(u64, String)>) -> String {
///     format!("{user_id}: {name}")
/// }
///
/// let app = FastApi::new()
///     .get("/items/{id}", read_item)
///     .get("/users/{user_id}/items/{name}", read_user_item);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Path<T>(pub T);

/// The value of one path parameter, as [`Path`] receives it.
///
/// # Examples
///
/// ```
/// use fastapi_rust::PathSegment;
///
/// assert_eq!(PathSegment::from("café"), PathSegment::Text("café"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathSegment<'a> {
    /// The percent-decoded text.
    Text(&'a str),
    /// A segment that is not valid UTF-8 once percent-decoded, as it appears
    /// in the URL (still percent-encoded, as `a%FFb`).
    NotUnicode(&'a str),
}

impl<'a> From<&'a str> for PathSegment<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

/// Values that [`Path`] can read: one [`FromParam`] value, or a tuple of 1
/// to 16 of them.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{JsonSchema, PathParams, Schema};
///
/// assert_eq!(<(u8, String)>::schemas(), [u8::schema(), JsonSchema::String]);
///
/// let parsed = <(u8, String)>::from_params([("id", "7"), ("name", "shoes")]);
/// assert_eq!(parsed.unwrap(), (7, "shoes".to_owned()));
/// ```
pub trait PathParams: Sized {
    /// The schema of each parameter, in template order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{PathParams, Schema};
    ///
    /// assert_eq!(u32::schemas(), [u32::schema()]);
    /// ```
    fn schemas() -> Vec<JsonSchema>;

    /// [`schemas`](Self::schemas), each read through
    /// [`Operation::schema_of`], so that the named schemas they refer to are
    /// registered in `operation` and published. The default returns
    /// `schemas()` and registers nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Operation, PathParams, Schema};
    ///
    /// let mut operation = Operation::default();
    ///
    /// assert_eq!(<(u8, String)>::schemas_in(&mut operation), <(u8, String)>::schemas());
    /// ```
    fn schemas_in(operation: &mut Operation) -> Vec<JsonSchema> {
        let _ = operation;
        Self::schemas()
    }

    /// Converts the `(name, value)` pairs of the matched route, in template
    /// order. A value is a `&str` (percent-decoded text) or a
    /// [`PathSegment`].
    ///
    /// # Errors
    ///
    /// - [`PathRejection::Invalid`] with one detail per value that does not
    ///   convert, in order, located at `["path", name]`. A
    ///   [`PathSegment::NotUnicode`] value is a `string_unicode` error whose
    ///   `input` is the raw segment.
    /// - [`PathRejection::WrongCount`] when the number of pairs is not the
    ///   number of values `Self` holds. `FastApi` rules this out when the
    ///   route is registered.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{PathParams, PathRejection};
    ///
    /// let error = <(u8, bool)>::from_params([("a", "x"), ("b", "maybe")]).unwrap_err();
    ///
    /// let PathRejection::Invalid(error) = error else { unreachable!() };
    /// assert_eq!(error.details().len(), 2);
    /// ```
    fn from_params<'a, V: Into<PathSegment<'a>>>(
        params: impl IntoIterator<Item = (&'a str, V)>,
    ) -> Result<Self, PathRejection>;
}

/// Why [`Path`] rejected a request.
///
/// # Examples
///
/// ```
/// use axum::response::IntoResponse;
/// use fastapi_rust::{PathParams, PathRejection};
///
/// let invalid = u8::from_params([("id", "abc")]).unwrap_err();
/// let count = u8::from_params([("a", "1"), ("b", "2")]).unwrap_err();
///
/// assert!(matches!(invalid, PathRejection::Invalid(_)));
/// assert_eq!(count, PathRejection::WrongCount { expected: 1, found: 2 });
/// assert_eq!(invalid.into_response().status(), 422);
/// assert_eq!(count.into_response().status(), 500);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum PathRejection {
    /// Some values do not convert, or are not valid UTF-8 once decoded.
    /// Answered `422`.
    Invalid(ValidationError),
    /// The route has another number of parameters than `Path<T>` reads. Only
    /// possible when the handler is mounted outside `FastApi`, which checks
    /// the count when the route is registered. Answered `500`.
    WrongCount {
        /// How many values `T` holds.
        expected: usize,
        /// How many parameters the route has.
        found: usize,
    },
    /// The route does not have a parameter that [`NamedPath`](crate::NamedPath)
    /// reads. Only possible when the handler is mounted outside `FastApi`,
    /// which checks the names when the app is built. Answered `500`.
    UnknownParameter {
        /// The name that is not in the route.
        name: String,
    },
}

impl fmt::Display for PathRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => error.fmt(f),
            Self::WrongCount { expected, found } => write!(
                f,
                "wrong number of path parameters: `Path` reads {expected}, the route has {found}"
            ),
            Self::UnknownParameter { name } => {
                write!(f, "the route has no path parameter `{name}`")
            }
        }
    }
}

impl std::error::Error for PathRejection {}

impl IntoResponse for PathRejection {
    fn into_response(self) -> Response {
        match self {
            Self::Invalid(error) => error.into_response(),
            Self::WrongCount { .. } | Self::UnknownParameter { .. } => internal_failure(
                (StatusCode::INTERNAL_SERVER_ERROR, self.to_string()).into_response(),
            ),
        }
    }
}

/// The location of a path parameter: `["path", name]`.
fn path_loc(name: &str) -> Loc {
    Loc::new().key("path").key(name)
}

/// Reads the next pair as a `T`, counting it in `found`, and checks it
/// against the constraints of `T`'s schema (its `validate`). A pair that
/// does not convert or breaks them adds its errors to `errors` and gives
/// `None`, so the next positions are still read and every bad parameter is
/// reported.
fn next_param<'a, T: FromParam, V: Into<PathSegment<'a>>>(
    params: &mut impl Iterator<Item = (&'a str, V)>,
    found: &mut usize,
    errors: &mut Vec<ErrorDetail>,
) -> Option<T> {
    let (name, value) = params.next()?;
    *found += 1;
    match value.into() {
        PathSegment::Text(text) => match T::from_param(text) {
            Ok(value) => crate::params::validate_param(&value, text, &|| path_loc(name), errors)
                .then_some(value),
            Err(error) => {
                errors.push(ErrorDetail::from_param(path_loc(name), text, &error));
                None
            }
        },
        PathSegment::NotUnicode(raw) => {
            errors.push(not_unicode(path_loc(name), raw));
            None
        }
    }
}

/// The error for a value that is not valid UTF-8 once percent-decoded.
/// Shared with the other parameter sources, so the message is the same
/// wherever such a value is found.
pub(crate) fn not_unicode(loc: Loc, raw: &str) -> ErrorDetail {
    ErrorDetail::new(
        "string_unicode",
        loc,
        "Input should be a valid string, unable to parse raw data as a unicode string",
        raw,
    )
}

/// The rejection once every position was read: a count mismatch first,
/// since the values cannot be trusted to line up with the template then.
fn rejection(
    expected: usize,
    found: usize,
    remaining: usize,
    errors: Vec<ErrorDetail>,
) -> PathRejection {
    let found = found + remaining;
    if found != expected {
        return PathRejection::WrongCount { expected, found };
    }
    ValidationError::from_details(errors).map_or(
        PathRejection::WrongCount { expected, found },
        PathRejection::Invalid,
    )
}

impl<T: FromParam> PathParams for T {
    fn schemas() -> Vec<JsonSchema> {
        vec![T::schema()]
    }

    fn schemas_in(operation: &mut Operation) -> Vec<JsonSchema> {
        vec![operation.schema_of::<T>()]
    }

    fn from_params<'a, V: Into<PathSegment<'a>>>(
        params: impl IntoIterator<Item = (&'a str, V)>,
    ) -> Result<Self, PathRejection> {
        <(T,)>::from_params(params).map(|(value,)| value)
    }
}

/// Implements `PathParams` for the tuple of the listed types.
macro_rules! impl_path_params {
    ($count:literal; $($ty:ident),+) => {
        impl<$($ty: FromParam,)+> PathParams for ($($ty,)+) {
            fn schemas() -> Vec<JsonSchema> {
                vec![$($ty::schema(),)+]
            }

            fn schemas_in(operation: &mut Operation) -> Vec<JsonSchema> {
                vec![$(operation.schema_of::<$ty>(),)+]
            }

            #[allow(non_snake_case)]
            fn from_params<'a, V: Into<PathSegment<'a>>>(
                params: impl IntoIterator<Item = (&'a str, V)>,
            ) -> Result<Self, PathRejection> {
                let mut params = params.into_iter();
                let mut found = 0;
                let mut errors = Vec::new();
                $(let $ty = next_param::<$ty, V>(&mut params, &mut found, &mut errors);)+
                let remaining = params.count();
                match ($($ty,)+) {
                    ($(Some($ty),)+) if remaining == 0 => Ok(($($ty,)+)),
                    _ => Err(rejection($count, found, remaining, errors)),
                }
            }
        }
    };
}

impl_path_params!(1; T1);
impl_path_params!(2; T1, T2);
impl_path_params!(3; T1, T2, T3);
impl_path_params!(4; T1, T2, T3, T4);
impl_path_params!(5; T1, T2, T3, T4, T5);
impl_path_params!(6; T1, T2, T3, T4, T5, T6);
impl_path_params!(7; T1, T2, T3, T4, T5, T6, T7);
impl_path_params!(8; T1, T2, T3, T4, T5, T6, T7, T8);
impl_path_params!(9; T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_path_params!(10; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_path_params!(11; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_path_params!(12; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
impl_path_params!(13; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
impl_path_params!(14; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
impl_path_params!(15; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15);
impl_path_params!(16; T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16);

impl<T: PathParams> OperationInput for Path<T> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let schemas = T::schemas_in(operation);
        operation.set_path_parameters(route, schemas)?;
        operation.may_fail_validation();
        Ok(())
    }
}

impl<S: Send + Sync, T: PathParams> FromRequestParts<S> for Path<T> {
    type Rejection = PathRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match RawPathParams::from_request_parts(parts, state).await {
            Ok(params) => T::from_params(&params).map(Path),
            Err(RawPathParamsRejection::InvalidUtf8InPathParam(_)) => {
                from_raw_segments::<T>(parts).map(Path)
            }
            // No parameters at all: the handler is not behind a router.
            Err(_) => T::from_params::<&str>([]).map(Path),
        }
    }
}

/// Reads the parameters again when `axum` refused one as not UTF-8:
/// [`decoded_segments`], given to `PathParams`, which reports all the bad
/// ones, in template order.
fn from_raw_segments<T: PathParams>(parts: &Parts) -> Result<T, PathRejection> {
    let decoded = decoded_segments(parts)?;
    T::from_params(decoded.iter().map(|(name, value)| {
        let segment = match value {
            Ok(text) => PathSegment::Text(text.as_str()),
            Err(raw) => PathSegment::NotUnicode(raw),
        };
        (*name, segment)
    }))
}

/// A path parameter: its name, and its text or, when that is not UTF-8, the
/// raw segment.
type DecodedSegment<'p> = (&'p str, Result<String, &'p str>);

/// The path parameters, decoded here because `axum` refused one as not UTF-8.
///
/// `axum` stops at the first such parameter and keeps its name private, so
/// the `(name, raw segment)` pairs are rebuilt from the matched route pattern
/// and the request's path: fastapi-rust templates only have whole-segment
/// parameters, so the segments line up. When the pattern is not available, or does not line up, the answer is one
/// `string_unicode` error at `["path"]` with an empty input: less precise,
/// never wrong.
pub(crate) fn decoded_segments(parts: &Parts) -> Result<Vec<DecodedSegment<'_>>, PathRejection> {
    let raw_path = parts
        .extensions
        .get::<OriginalUri>()
        .map_or_else(|| parts.uri.path(), |original| original.0.path());
    let pairs = parts
        .extensions
        .get::<MatchedPath>()
        .and_then(|matched| raw_segments(matched.as_str(), raw_path));
    let Some(pairs) = pairs else {
        return Err(PathRejection::Invalid(ValidationError::new(not_unicode(
            Loc::new().key("path"),
            "",
        ))));
    };
    Ok(pairs
        .into_iter()
        .map(|(name, raw)| {
            let text = String::from_utf8(percent_decode(raw));
            (name, text.map_err(|_| raw))
        })
        .collect())
}

/// Pairs each `{name}` segment of a route pattern with the raw segment of
/// `path` at the same position. `None` when the two do not have the same
/// number of segments, or the pattern has a segment this function cannot
/// read: a catch-all (`{*rest}`) or a parameter mixed with literal text.
fn raw_segments<'p, 'r>(pattern: &'p str, path: &'r str) -> Option<Vec<(&'p str, &'r str)>> {
    let mut pattern_segments = pattern.split('/');
    let mut path_segments = path.split('/');
    let mut pairs = Vec::new();
    loop {
        match (pattern_segments.next(), path_segments.next()) {
            (None, None) => return Some(pairs),
            (Some(pattern), Some(raw)) => match pattern_segment(pattern)? {
                PatternSegment::Param(name) => pairs.push((name, raw)),
                PatternSegment::Literal => {}
            },
            _ => return None,
        }
    }
}

/// What one segment of an `axum` route pattern is.
enum PatternSegment<'p> {
    Literal,
    Param(&'p str),
}

/// Reads one segment of an `axum` route pattern. `None` for a catch-all and
/// for a parameter mixed with literal text.
///
/// `axum` writes a literal brace twice, so `{{ns}}` is the literal `{ns}`,
/// not a parameter.
fn pattern_segment(segment: &str) -> Option<PatternSegment<'_>> {
    let unescaped = segment.replace("{{", "").replace("}}", "");
    if !unescaped.contains(['{', '}']) {
        return Some(PatternSegment::Literal);
    }
    let name = segment.strip_prefix('{')?.strip_suffix('}')?;
    if name.starts_with('*') || name.contains(['{', '}']) {
        return None;
    }
    Some(PatternSegment::Param(name))
}

/// Decodes `%XX` escapes; anything else, including a malformed escape, is
/// kept as it is, as `axum` does.
fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = match (byte, bytes.get(index + 1), bytes.get(index + 2)) {
            (b'%', Some(&high), Some(&low)) => hex(high).zip(hex(low)),
            _ => None,
        };
        if let Some((high, low)) = escaped {
            decoded.push(high << 4 | low);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    decoded
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}
