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
//! `proofs/RastapiProofs/ErrorLoc.lean`; [`PathParams`] for tuples follows
//! it, one position at a time.

use std::fmt;

use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{FromRequestParts, RawPathParams};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::param::FromParam;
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
/// convert is reported in one `422` answer ([`PathRejection::Invalid`]).
///
/// # Examples
///
/// ```
/// use rastapi::{Path, RastApi};
///
/// async fn read_item(Path(id): Path<u32>) -> String {
///     format!("item {id}")
/// }
///
/// async fn read_user_item(Path((user_id, name)): Path<(u64, String)>) -> String {
///     format!("{user_id}: {name}")
/// }
///
/// let app = RastApi::new()
///     .get("/items/{id}", read_item)
///     .get("/users/{user_id}/items/{name}", read_user_item);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Path<T>(pub T);

/// Values that [`Path`] can read: one [`FromParam`] value, or a tuple of 1
/// to 16 of them.
///
/// # Examples
///
/// ```
/// use rastapi::{JsonSchema, PathParams, Schema};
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
    /// use rastapi::{PathParams, Schema};
    ///
    /// assert_eq!(u32::schemas(), [u32::schema()]);
    /// ```
    fn schemas() -> Vec<JsonSchema>;

    /// Converts the `(name, value)` pairs of the matched route, in template
    /// order and already percent-decoded.
    ///
    /// # Errors
    ///
    /// - [`PathRejection::Invalid`] with one detail per value that does not
    ///   convert, in order, located at `["path", name]`.
    /// - [`PathRejection::WrongCount`] when the number of pairs is not the
    ///   number of values `Self` holds. `RastApi` rules this out when the
    ///   route is registered.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{PathParams, PathRejection};
    ///
    /// let error = <(u8, bool)>::from_params([("a", "x"), ("b", "maybe")]).unwrap_err();
    ///
    /// let PathRejection::Invalid(error) = error else { unreachable!() };
    /// assert_eq!(error.details().len(), 2);
    /// ```
    fn from_params<'a>(
        params: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, PathRejection>;
}

/// Why [`Path`] rejected a request.
///
/// # Examples
///
/// ```
/// use axum::response::IntoResponse;
/// use rastapi::{PathParams, PathRejection};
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
    /// possible when the handler is mounted outside `RastApi`, which checks
    /// the count when the route is registered. Answered `500`.
    WrongCount {
        /// How many values `T` holds.
        expected: usize,
        /// How many parameters the route has.
        found: usize,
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
        }
    }
}

impl std::error::Error for PathRejection {}

impl IntoResponse for PathRejection {
    fn into_response(self) -> Response {
        match self {
            Self::Invalid(error) => error.into_response(),
            Self::WrongCount { .. } => {
                (StatusCode::INTERNAL_SERVER_ERROR, self.to_string()).into_response()
            }
        }
    }
}

/// The location of a path parameter: `["path", name]`.
fn path_loc(name: &str) -> Loc {
    Loc::new().key("path").key(name)
}

/// Reads the next pair as a `T`, counting it in `found`. A pair that does
/// not convert adds its error to `errors` and gives `None`, so the next
/// positions are still read and every bad parameter is reported.
fn next_param<'a, T: FromParam>(
    params: &mut impl Iterator<Item = (&'a str, &'a str)>,
    found: &mut usize,
    errors: &mut Vec<ErrorDetail>,
) -> Option<T> {
    let (name, text) = params.next()?;
    *found += 1;
    match T::from_param(text) {
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(ErrorDetail::from_param(path_loc(name), text, &error));
            None
        }
    }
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

    fn from_params<'a>(
        params: impl IntoIterator<Item = (&'a str, &'a str)>,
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

            #[allow(non_snake_case)]
            fn from_params<'a>(
                params: impl IntoIterator<Item = (&'a str, &'a str)>,
            ) -> Result<Self, PathRejection> {
                let mut params = params.into_iter();
                let mut found = 0;
                let mut errors = Vec::new();
                $(let $ty = next_param::<$ty>(&mut params, &mut found, &mut errors);)+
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
        operation.set_path_parameters(route, T::schemas())?;
        operation.may_fail_validation();
        Ok(())
    }
}

impl<S: Send + Sync, T: PathParams> FromRequestParts<S> for Path<T> {
    type Rejection = PathRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match RawPathParams::from_request_parts(parts, state).await {
            Ok(params) => T::from_params(&params).map(Path),
            Err(RawPathParamsRejection::InvalidUtf8InPathParam(error)) => {
                Err(PathRejection::Invalid(ValidationError::new(not_unicode(
                    &error.to_string(),
                    parts.uri.path(),
                ))))
            }
            // No parameters at all: the handler is not behind a router.
            Err(_) => T::from_params([]).map(Path),
        }
    }
}

/// The error for a parameter that is not valid UTF-8 once percent-decoded.
///
/// `axum` keeps the parameter's name private and only shows it in its
/// message, ``Invalid UTF-8 in `name` ``, so the name is read from there;
/// if the message ever changes, the location falls back to `["path"]`. The
/// input is the first raw path segment that does not decode to UTF-8: only
/// parameter segments can (a template literal never holds `%`), and `axum`
/// reports the first such parameter.
fn not_unicode(message: &str, raw_path: &str) -> ErrorDetail {
    let loc = message
        .strip_prefix("Invalid UTF-8 in `")
        .and_then(|rest| rest.strip_suffix('`'))
        .map_or_else(|| Loc::new().key("path"), path_loc);
    let input = raw_path
        .split('/')
        .find(|segment| std::str::from_utf8(&percent_decode(segment)).is_err())
        .unwrap_or_default();
    ErrorDetail::new(
        "string_unicode",
        loc,
        "Input should be a valid string, unable to parse raw data as a unicode string",
        input,
    )
}

/// Decodes `%XX` escapes; anything else, including a malformed escape, is
/// kept as it is.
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
