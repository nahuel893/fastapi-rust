//! `Json<T>`: a JSON request body read into `T`, and a JSON response.
//!
//! As an argument, `Json<T>` checks the `Content-Type`, reads the body
//! (within `axum`'s body limit) and deserializes it into `T` in one pass over
//! the bytes. When that fails, the body is parsed again, only then, to say
//! where and why, in FastAPI's `422` format. The route documents the body
//! with `T`'s schema.
//!
//! As a return value it is `axum`'s `Json`: the same bytes and headers.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::{fmt, str};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::de::{DeserializeOwned, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::body_errors::{MAX_ERRORS, body_errors};
use crate::constraints::At;
use crate::definitions::Definitions;
use crate::operation::{Operation, OperationError, OperationInput, RequestBody, RouteInfo};
use crate::response::internal_failure;
use crate::schema::Schema;
use crate::validation::{ErrorDetail, Loc, LocSegment, ValidationError};

/// The message of a `415` answer.
const UNSUPPORTED_MEDIA_TYPE: &str = "Expected request with `Content-Type: application/json`";

/// A JSON body, as a handler argument or as a return value.
///
/// As an argument (the last one, since it reads the body), `Json<T>`:
///
/// - answers `415` unless the request has exactly one `Content-Type` and it
///   is `application/json` or `application/<name>+json`, with any parameters
///   ([`JsonRejection::UnsupportedMediaType`]);
/// - answers `413` for a body over `axum`'s limit, 2 MiB unless changed with
///   [`DefaultBodyLimit`](axum::extract::DefaultBodyLimit)
///   ([`JsonRejection::Body`]);
/// - answers `422` ([`JsonRejection::Invalid`]) for an empty body (`missing`
///   at `["body"]`), a body that is not JSON (`json_invalid` at
///   `["body", <byte offset>]`) or JSON that is not a `T`: every missing
///   field (`missing`), every value of the wrong type (`string_type`,
///   `int_parsing`, ...) and every violated constraint, in one answer;
/// - then checks the constraints `T` declares ([`Schema::validate`]), and
///   answers `422` with every violation, each at the offending value and
///   with that value, as sent, as `input` ([`Json::from_body`]). For a
///   type that declares none, `validate` does nothing;
/// - documents the route's request body as `application/json`, required,
///   with the schema of `T`, and the `422` answer.
///
/// As an argument, `T` must implement [`Schema`] even where `Json<T>` is
/// used as a plain `axum` extractor outside [`FastApi`](crate::FastApi):
/// that is where its constraints come from. Before step 8 only
/// `DeserializeOwned` was needed there; for a type without a schema, use
/// `axum::Json`, which this type answers like except for the errors above.
///
/// As a return value, `T` is serialized with `serde_json` and sent with
/// `content-type: application/json`, exactly as `axum::Json` does.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Definitions, FastApi, Json, JsonSchema, ObjectSchema, Schema};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize, Deserialize)]
/// struct Item {
///     name: String,
///     price: f64,
/// }
///
/// impl Schema for Item {
///     fn schema() -> JsonSchema {
///         JsonSchema::reference("Item")
///     }
///
///     fn definitions(definitions: &mut Definitions) {
///         definitions.define::<Self>("Item", |definitions| {
///             JsonSchema::Object(ObjectSchema::new()
///                 .required("name", definitions.schema_of::<String>())
///                 .required("price", definitions.schema_of::<f64>()))
///         });
///     }
/// }
///
/// async fn create_item(Json(item): Json<Item>) -> Json<Item> {
///     Json(item)
/// }
///
/// let app = FastApi::new().post("/items", create_item);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Json<T>(pub T);

impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Json<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> From<T> for Json<T> {
    fn from(value: T) -> Self {
        Json(value)
    }
}

impl<T: DeserializeOwned> Json<T> {
    /// Reads a JSON body from its bytes into `T`, without checking the
    /// constraints `T` declares: [`from_body`](Json::from_body) does both,
    /// and reports every error instead of the first.
    ///
    /// # Errors
    ///
    /// The `422` error the extractor answers with for a body that is not a
    /// `T`: see [`Json`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Json;
    ///
    /// let Json(numbers) = Json::<Vec<u8>>::from_bytes(b"[1, 2]").unwrap();
    /// assert_eq!(numbers, [1, 2]);
    ///
    /// let error = Json::<Vec<u8>>::from_bytes(b"[1, 300]").unwrap_err();
    /// assert_eq!(
    ///     error.to_value().to_string(),
    ///     r#"{"detail":[{"type":"value_error","loc":["body",1],"msg":"invalid value: integer `300`, expected u8","input":300}]}"#,
    /// );
    /// ```
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ValidationError> {
        Self::read(bytes).map_err(|refused| ValidationError::new(refused.error))
    }

    /// Reads the body, or says why it was refused.
    #[inline]
    fn read(bytes: &[u8]) -> Result<Self, Box<Refused>> {
        if bytes.is_empty() {
            return Err(Box::new(Refused::unreadable(ErrorDetail::new(
                "missing",
                Loc::new().key("body"),
                "Field required",
                Value::Null,
            ))));
        }
        // The success path: one pass over the bytes, no intermediate value.
        serde_json::from_slice(bytes)
            .map(Json)
            .map_err(|error| Box::new(explain::<T>(bytes, &error)))
    }
}

/// Why a body was refused.
struct Refused {
    /// The first error: what `serde` stopped at.
    error: ErrorDetail,
    /// The body, when it is JSON that only has the wrong shape.
    body: Option<Value>,
}

impl Refused {
    /// A body with no value to look for more errors in.
    fn unreadable(error: ErrorDetail) -> Self {
        Self { error, body: None }
    }

    /// Every error of the body: what it does not meet of `T`'s schema
    /// ([`body_errors`]) and, last, the error of `serde` when none of those
    /// is about the same value. A `Deserialize` written by hand may refuse
    /// what its schema accepts.
    #[cold]
    fn into_errors<T: Schema>(self) -> ValidationError {
        let Some(body) = self.body else {
            return ValidationError::new(self.error);
        };
        let mut definitions = Definitions::new();
        let schema = definitions.schema_of::<T>();
        // A name two types claim: the walk could follow the wrong one.
        if definitions.has_conflicts() {
            return ValidationError::new(self.error);
        }
        let mut errors = body_errors(&schema, &definitions, &Arc::new(body));
        let explained = errors
            .iter()
            .any(|error| overlap(error.loc(), self.error.loc()));
        if !explained && errors.len() < MAX_ERRORS {
            errors.push(self.error.clone());
        }
        ValidationError::from_details(errors).unwrap_or_else(|| ValidationError::new(self.error))
    }
}

/// True when one location is the other or is inside it.
fn overlap(a: &Loc, b: &Loc) -> bool {
    a.segments().iter().zip(b.segments()).all(|(a, b)| a == b)
}

impl<T: DeserializeOwned + Schema> Json<T> {
    /// Reads a JSON body from its bytes, as the extractor does once the
    /// `Content-Type` is checked and the body is read: into `T`
    /// ([`from_bytes`](Json::from_bytes)), then against the constraints `T`
    /// declares ([`Schema::validate`]).
    ///
    /// When the body is JSON but not a `T`, it is compared with `T`'s schema
    /// and every difference is reported, in the order of the schema and in
    /// Pydantic's words, together with the constraints the schema publishes:
    /// at most 1000 errors. The error of `serde` is added when none of them
    /// is about the value it refused.
    ///
    /// Every violation is reported, in the order `validate` finds them,
    /// located under `["body"]`. On failure only, the body is parsed again
    /// as a JSON value to report each offending value exactly as it was
    /// sent (`0`, not `0.0`, for a float field sent as `0`):
    ///
    /// - a location the body has is kept, with the value there as `input`;
    /// - a field the body does not have under that name, inside an object
    ///   it has (a `#[serde(default)]` field left out, or one sent under an
    ///   alias), keeps its location, with that object as `input`, as
    ///   Pydantic reports it;
    /// - any other location, which only a `validate` that names a wrong
    ///   key can produce, is cut to its longest prefix the body has, so
    ///   that every location points at a real value.
    ///
    /// Details that are identical once located are reported once.
    ///
    /// When validation finds errors and the body cannot be read as a JSON
    /// value although `T` read it (a number beyond `f64` in a field `T`
    /// ignores, such as `1e500`), the answer is the `json_invalid` error
    /// of that second read, as for a body that is not JSON. A body that
    /// passes validation is never read twice.
    ///
    /// # Errors
    ///
    /// The `422` error the extractor answers with: see [`Json`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Json;
    ///
    /// let Json(names) = Json::<Vec<String>>::from_body(br#"["a", "b"]"#)?;
    /// assert_eq!(names, ["a", "b"]);
    /// # Ok::<(), fastapi_rust::ValidationError>(())
    /// ```
    pub fn from_body(bytes: &[u8]) -> Result<Self, ValidationError> {
        let Json(value) = Self::read(bytes).map_err(|refused| refused.into_errors::<T>())?;
        let mut errors = Vec::new();
        let root = At::root();
        value.validate(root.key("body"), &mut errors);
        if errors.is_empty() {
            return Ok(Json(value));
        }
        let body = serde_json::from_slice::<Value>(bytes)
            .map_err(|error| ValidationError::new(json_invalid(bytes, &error)))?;
        let mut located: Vec<ErrorDetail> = Vec::with_capacity(errors.len());
        for mut detail in errors {
            locate(&mut detail, &body);
            // An infinite default of a field the body leaves out: no number
            // was sent, and `serde` accepted it.
            if is_f32_range(&detail) && !detail.input().is_number() {
                continue;
            }
            if !located.contains(&detail) {
                located.push(detail);
            }
        }
        if located.is_empty() {
            return Ok(Json(value));
        }
        // `located` is not empty: the fallback is never taken.
        Err(ValidationError::from_details(located).unwrap_or_else(|| {
            ValidationError::new(ErrorDetail::new(
                "value_error",
                Loc::new().key("body"),
                "Value error",
                Value::Null,
            ))
        }))
    }
}

/// True for the error of a number beyond the range of `f32`.
fn is_f32_range(detail: &ErrorDetail) -> bool {
    let bound = |key| detail.ctx().and_then(|ctx| ctx.get(key)?.as_f64());
    bound("le") == Some(f64::from(f32::MAX)) || bound("ge") == Some(f64::from(f32::MIN))
}

/// Points `detail`, located under `["body"]`, at the value `body` has
/// there, as sent, by [`Loc::locate`].
fn locate(detail: &mut ErrorDetail, body: &Value) {
    let inside: Loc = detail.loc().segments().iter().skip(1).cloned().collect();
    let (at, input) = inside.locate(body);
    let mut loc = Loc::new().key("body");
    loc.extend(at.segments().iter().cloned());
    detail.relocate(loc, input.clone());
}

/// Why [`Json`] rejected a request.
///
/// # Examples
///
/// ```
/// use axum::response::IntoResponse;
/// use fastapi_rust::JsonRejection;
///
/// assert_eq!(JsonRejection::UnsupportedMediaType.into_response().status(), 415);
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub enum JsonRejection {
    /// The `Content-Type` is absent, sent more than once, or not
    /// `application/json` nor `application/<name>+json`. Answered `415` with
    /// `{"detail": "Expected request with `Content-Type: application/json`"}`.
    UnsupportedMediaType,
    /// The body could not be read: over the size limit (`413`) or a failure
    /// of the connection. Answered as `axum` answers it.
    Body(BytesRejection),
    /// The body is empty, not JSON, or not a `T`. Answered `422`.
    Invalid(ValidationError),
}

impl fmt::Display for JsonRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedMediaType => f.write_str(UNSUPPORTED_MEDIA_TYPE),
            Self::Body(rejection) => rejection.fmt(f),
            Self::Invalid(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for JsonRejection {}

impl IntoResponse for JsonRejection {
    fn into_response(self) -> Response {
        match self {
            Self::UnsupportedMediaType => {
                let mut body = Map::new();
                body.insert("detail".to_owned(), Value::from(UNSUPPORTED_MEDIA_TYPE));
                (
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    [(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("application/json"),
                    )],
                    Value::Object(body).to_string(),
                )
                    .into_response()
            }
            Self::Body(rejection) => rejection.into_response(),
            Self::Invalid(error) => error.into_response(),
        }
    }
}

impl<S: Send + Sync, T: DeserializeOwned + Schema> FromRequest<S> for Json<T> {
    type Rejection = JsonRejection;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if !is_json(request.headers()) {
            return Err(JsonRejection::UnsupportedMediaType);
        }
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(JsonRejection::Body)?;
        Json::from_body(&bytes).map_err(JsonRejection::Invalid)
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        let response = axum::Json(self.0).into_response();
        // `axum` answers `500` when the value cannot be serialized.
        if response.status().is_server_error() {
            internal_failure(response)
        } else {
            response
        }
    }
}

impl<T: Schema> OperationInput for Json<T> {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let schema = operation.schema_of::<T>();
        operation.set_request_body(RequestBody::new("application/json", true, schema))?;
        operation.may_fail_validation();
        Ok(())
    }
}

/// True when the request has exactly one `Content-Type`, and it is
/// `application/json` or `application/<name>+json`, in any case, with any
/// parameters after `;`. The type and the subtype must be HTTP tokens and
/// `<name>` must not be empty, so `application/+json` and a list of media
/// types are refused.
fn is_json(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return false;
    };
    let Ok(text) = value.to_str() else {
        return false;
    };
    let essence = text.split(';').next().unwrap_or_default().trim();
    let Some((kind, subtype)) = essence.split_once('/') else {
        return false;
    };
    let json_subtype = subtype.eq_ignore_ascii_case("json")
        || subtype
            .rsplit_once('+')
            .is_some_and(|(name, suffix)| !name.is_empty() && suffix.eq_ignore_ascii_case("json"));
    kind.eq_ignore_ascii_case("application") && is_token(subtype) && json_subtype
}

/// True for a non-empty HTTP token (RFC 9110, section 5.6.2).
fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// Why `serde_json` refused a body as a `T` with `error`. Only reached on failure, so it may parse the body again.
#[cold]
fn explain<T: DeserializeOwned>(bytes: &[u8], error: &serde_json::Error) -> Refused {
    // Not JSON at all: reported first, as FastAPI decodes before validating.
    let parsed = match serde_json::from_slice::<Parsed>(bytes) {
        Ok(parsed) => parsed,
        Err(syntax) => return Refused::unreadable(json_invalid(bytes, &syntax)),
    };
    // A `Value` keeps only the last of a repeated key, while serde may have
    // failed on the first, so no location in it can be trusted: the repeated
    // key is the error.
    if let Some(duplicate) = parsed.duplicate {
        return Refused::unreadable(duplicate.detail());
    }
    let value = parsed.value;
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let error = match serde_path_to_error::deserialize::<_, T>(&mut deserializer) {
        Err(located) => shape_error(path_segments(located.path()), located.inner(), &value),
        // Only a `Deserialize` that does not always give the same answer for
        // the same bytes gets here: report the first error at the body.
        Ok(_) => shape_error(Vec::new(), error, &value),
    };
    Refused {
        error,
        body: Some(value),
    }
}

/// A body parsed as a [`Value`], with the first key, in reading order, that
/// repeats a key of the same object, if any.
struct Parsed {
    value: Value,
    duplicate: Option<Duplicate>,
}

/// A key sent twice in one object.
struct Duplicate {
    /// The path to the object holding the key. No key on it was repeated
    /// before this one, so it names the object as it was sent.
    path: Vec<LocSegment>,
    key: String,
    /// The value of the first occurrence. It ended before the repeat began,
    /// so it repeats no key itself and the [`Value`] holds it exactly.
    first: Value,
}

impl Duplicate {
    /// The same key, seen from one level up.
    fn within(mut self, segment: LocSegment) -> Self {
        self.path.insert(0, segment);
        self
    }

    /// `value_error` at the key, with the value it was first sent with.
    fn detail(self) -> ErrorDetail {
        let mut loc = Loc::new().key("body");
        loc.extend(self.path);
        let message = format!("duplicate field `{}`", self.key);
        ErrorDetail::new("value_error", loc.key(&self.key), message, self.first)
    }
}

impl Parsed {
    fn plain(value: Value) -> Self {
        Self {
            value,
            duplicate: None,
        }
    }
}

impl<'de> Deserialize<'de> for Parsed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ParsedVisitor)
    }
}

/// Builds a [`Parsed`] as `serde_json` builds a [`Value`].
struct ParsedVisitor;

impl<'de> Visitor<'de> for ParsedVisitor {
    type Value = Parsed;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::from(value)))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::from(value)))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::from(value)))
    }

    fn visit_str<E>(self, value: &str) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::from(value)))
    }

    fn visit_string<E>(self, value: String) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::String(value)))
    }

    fn visit_unit<E>(self) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::Null))
    }

    fn visit_none<E>(self) -> Result<Parsed, E> {
        Ok(Parsed::plain(Value::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Parsed, A::Error> {
        let mut items = Vec::new();
        let mut duplicate = None;
        while let Some(item) = seq.next_element::<Parsed>()? {
            if duplicate.is_none() {
                let index = LocSegment::Index(items.len());
                duplicate = item.duplicate.map(|inner| inner.within(index));
            }
            items.push(item.value);
        }
        Ok(Parsed {
            value: Value::Array(items),
            duplicate,
        })
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Parsed, A::Error> {
        let mut object = Map::new();
        let mut duplicate = None;
        while let Some(key) = map.next_key::<String>()? {
            if duplicate.is_none() {
                duplicate = object.get(&key).map(|first: &Value| Duplicate {
                    path: Vec::new(),
                    key: key.clone(),
                    first: first.clone(),
                });
            }
            let item = map.next_value::<Parsed>()?;
            if duplicate.is_none() {
                let segment = LocSegment::Key(key.clone());
                duplicate = item.duplicate.map(|inner| inner.within(segment));
            }
            object.insert(key, item.value);
        }
        Ok(Parsed {
            value: Value::Object(object),
            duplicate,
        })
    }
}

/// `json_invalid` at `["body", <byte offset>]`.
fn json_invalid(bytes: &[u8], error: &serde_json::Error) -> ErrorDetail {
    let offset = if error.classify() == serde_json::error::Category::Eof {
        bytes.len()
    } else {
        byte_offset(bytes, error.line(), error.column())
    };
    let mut ctx = Map::new();
    ctx.insert("error".to_owned(), Value::from(error.to_string()));
    ErrorDetail::new(
        "json_invalid",
        Loc::new().key("body").index(offset),
        "JSON decode error",
        Value::Object(Map::new()),
    )
    .with_ctx(ctx)
}

/// The byte offset of `serde_json`'s 1-based `line` and `column`, where the
/// column counts bytes from the start of the line. Column 0 is the newline
/// that ends the line before, as for a raw newline inside a string.
fn byte_offset(bytes: &[u8], line: usize, column: usize) -> usize {
    let line_start = match line.checked_sub(2) {
        None => 0,
        Some(newlines_before) => bytes
            .iter()
            .enumerate()
            .filter(|(_, byte)| **byte == b'\n')
            .nth(newlines_before)
            .map_or(bytes.len(), |(index, _)| index + 1),
    };
    let offset = match column.checked_sub(1) {
        Some(column) => line_start + column,
        None => line_start.saturating_sub(1),
    };
    offset.min(bytes.len())
}

/// The steps of a `serde_path_to_error` path, up to the first one it could
/// not name.
fn path_segments(path: &serde_path_to_error::Path) -> Vec<LocSegment> {
    let mut segments = Vec::new();
    for segment in path {
        segments.push(match segment {
            serde_path_to_error::Segment::Seq { index } => LocSegment::Index(*index),
            serde_path_to_error::Segment::Map { key } => LocSegment::Key(key.clone()),
            serde_path_to_error::Segment::Enum { variant } => LocSegment::Key(variant.clone()),
            serde_path_to_error::Segment::Unknown => break,
        });
    }
    segments
}

/// `missing` or `value_error` for JSON of the wrong shape, located at the
/// longest prefix of `segments` that is a real path into `value`.
///
/// `missing` only when the whole path is real and leads to an object that
/// lacks the field. serde reports some errors with a short or empty path,
/// as for `#[serde(flatten)]` and internally tagged enums; those, and any
/// custom error that reads like a missing field, are a `value_error` at the
/// deepest place known to be right, with serde's message.
fn shape_error(segments: Vec<LocSegment>, error: &serde_json::Error, value: &Value) -> ErrorDetail {
    let wanted = segments.len();
    let (path, input) = segments.into_iter().collect::<Loc>().real_prefix(value);
    let whole = path.segments().len() == wanted;
    let input = input.clone();
    let message = without_position(error);
    let mut loc = Loc::new().key("body");
    loc.extend(path.segments().iter().cloned());
    let lacks = |field: &str| {
        input
            .as_object()
            .is_some_and(|object| !object.contains_key(field))
    };
    match missing_field(&message) {
        Some(field) if whole && lacks(field) => {
            ErrorDetail::new("missing", loc.key(field), "Field required", input)
        }
        _ => ErrorDetail::new("value_error", loc, message, input),
    }
}

/// `serde_json`'s message without its ` at line L column C` suffix.
fn without_position(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let suffix = format!(" at line {} column {}", error.line(), error.column());
    match text.strip_suffix(&suffix) {
        Some(message) if error.line() != 0 => message.to_owned(),
        _ => text,
    }
}

/// The field name of serde's "missing field `<name>`" message. The name is
/// everything between the first and the last backtick, so a name that holds
/// a backtick is read whole.
fn missing_field(message: &str) -> Option<&str> {
    message.strip_prefix("missing field `")?.strip_suffix('`')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{LocSegment, byte_offset, missing_field, shape_error};

    #[test]
    fn a_path_that_does_not_resolve_is_cut_to_its_longest_real_prefix() {
        let Err(error) = serde_json::from_str::<u8>("\"x\"") else {
            return;
        };
        let value = json!({"a": {"b": 1}});
        let segments = vec![
            LocSegment::Key("a".to_owned()),
            LocSegment::Key("zz".to_owned()),
            LocSegment::Key("b".to_owned()),
        ];

        let detail = shape_error(segments, &error, &value);

        assert_eq!(detail.loc().to_value(), json!(["body", "a"]));
        assert_eq!(detail.input(), &json!({"b": 1}));
    }

    #[test]
    fn a_missing_field_under_a_cut_path_is_a_value_error() {
        let error: serde_json::Error = serde::de::Error::custom("missing field `b`");
        let value = json!({"a": {}});
        let segments = vec![LocSegment::Key("zz".to_owned())];

        let detail = shape_error(segments, &error, &value);

        assert_eq!(detail.kind(), "value_error");
        assert_eq!(detail.loc().to_value(), json!(["body"]));
    }

    #[test]
    fn a_byte_offset_never_passes_the_end() {
        assert_eq!(byte_offset(b"ab", 1, 99), 2);
        assert_eq!(byte_offset(b"ab", 9, 1), 2);
        assert_eq!(byte_offset(b"a\nb", 2, 1), 2);
        assert_eq!(byte_offset(b"", 0, 0), 0);
    }

    #[test]
    fn missing_field_reads_only_serdes_message() {
        assert_eq!(missing_field("missing field `a`b`"), Some("a`b"));
        assert_eq!(missing_field("missing field ``"), Some(""));
        assert_eq!(missing_field("unknown field `a`"), None);
        assert_eq!(missing_field("missing field `a"), None);
    }
}
