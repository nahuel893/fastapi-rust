//! The `422 Unprocessable Entity` answer, in FastAPI's format.
//!
//! When a request's input cannot be converted or validated, fastapi-rust answers
//! with every problem it found, each one located in the request:
//!
//! ```json
//! {"detail": [{"type": "int_parsing", "loc": ["path", "id"], "msg": "...", "input": "abc"}]}
//! ```
//!
//! The location (`loc`) is critical algorithm C6 of the design: it must be a
//! real path into the input, pointing at the offending value. Its Lean model
//! is `proofs/FastapiRustProofs/ErrorLoc.lean`; [`Loc::resolve`] follows its
//! `resolve` function.

use std::fmt;
use std::sync::Arc;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{Map, Value};

use crate::param::ParamError;

/// One step of a [`Loc`]: an object key or an array index.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Loc, LocSegment};
///
/// let loc = Loc::new().key("items").index(0);
///
/// assert_eq!(loc.segments(), [LocSegment::Key("items".to_owned()), LocSegment::Index(0)]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LocSegment {
    /// A key of an object, rendered as a JSON string.
    Key(String),
    /// A position in an array, rendered as a JSON number.
    Index(usize),
}

/// Where an error is in the request: a path of keys and indexes.
///
/// The first key names the part of the request (`"path"`, `"query"`,
/// `"body"`, ...), as in FastAPI. It renders as a JSON array:
/// `["path", "id"]`, `["body", "items", 2]`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::Loc;
/// use serde_json::json;
///
/// let loc = Loc::new().key("body").key("items").index(1);
/// let input = json!({"body": {"items": [10, 20]}});
///
/// assert_eq!(loc.to_value(), json!(["body", "items", 1]));
/// assert_eq!(loc.resolve(&input), Some(&json!(20)));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Loc {
    segments: Vec<LocSegment>,
}

impl Loc {
    /// The empty location: the whole input.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Loc;
    ///
    /// assert!(Loc::new().segments().is_empty());
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an object key.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Loc;
    /// use serde_json::json;
    ///
    /// assert_eq!(Loc::new().key("path").key("id").to_value(), json!(["path", "id"]));
    /// ```
    #[must_use]
    pub fn key(mut self, key: &str) -> Self {
        self.segments.push(LocSegment::Key(key.to_owned()));
        self
    }

    /// Appends an array index.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Loc;
    /// use serde_json::json;
    ///
    /// assert_eq!(Loc::new().key("body").index(3).to_value(), json!(["body", 3]));
    /// ```
    #[must_use]
    pub fn index(mut self, index: usize) -> Self {
        self.segments.push(LocSegment::Index(index));
        self
    }

    /// The steps, from the outermost to the innermost.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Loc, LocSegment};
    ///
    /// assert_eq!(Loc::new().index(0).segments(), [LocSegment::Index(0)]);
    /// ```
    #[must_use]
    pub fn segments(&self) -> &[LocSegment] {
        &self.segments
    }

    /// The longest prefix of the location that resolves inside `value`, and
    /// what it points at. The whole location when it resolves. Lean:
    /// `realPrefix`.
    pub(crate) fn real_prefix<'v>(&self, value: &'v Value) -> (Loc, &'v Value) {
        let mut current = value;
        let mut length = 0;
        for segment in &self.segments {
            let next = match (segment, current) {
                (LocSegment::Key(key), Value::Object(object)) => object.get(key),
                (LocSegment::Index(index), Value::Array(items)) => items.get(*index),
                _ => None,
            };
            match next {
                Some(next) => {
                    current = next;
                    length += 1;
                }
                None => break,
            }
        }
        (self.segments[..length].iter().cloned().collect(), current)
    }

    /// Where an error about the value at this location is reported inside
    /// `value`, and the input reported with it. Lean: `locate`.
    ///
    /// - When the location resolves, the location itself and the value
    ///   there.
    /// - When only its last step does not, and that step is a key of an
    ///   object (a field the body did not send under that name: a serde
    ///   default, or an alias), the location itself, with that object as
    ///   input, as Pydantic reports a field it did not find.
    /// - Otherwise its longest prefix that resolves, and the value there.
    pub(crate) fn locate<'v>(&self, value: &'v Value) -> (Loc, &'v Value) {
        let (prefix, found) = self.real_prefix(value);
        let parent_of_last = prefix.segments.len() + 1 == self.segments.len();
        let missing_key = matches!(
            (self.segments.last(), found),
            (Some(LocSegment::Key(_)), Value::Object(_))
        );
        if parent_of_last && missing_key {
            (self.clone(), found)
        } else {
            (prefix, found)
        }
    }

    /// Follows the location inside `value` and returns what it points at, or
    /// `None` when a step does not exist: a missing key or index, a key
    /// applied to something that is not an object, or an index applied to
    /// something that is not an array.
    ///
    /// Resolving the concatenation of two locations is resolving the first
    /// and then the second inside the result (Lean theorem `resolve_append`).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Loc;
    /// use serde_json::json;
    ///
    /// let input = json!({"path": {"id": "abc"}});
    ///
    /// assert_eq!(Loc::new().key("path").key("id").resolve(&input), Some(&json!("abc")));
    /// assert_eq!(Loc::new().key("path").index(0).resolve(&input), None);
    /// ```
    #[must_use]
    pub fn resolve<'v>(&self, value: &'v Value) -> Option<&'v Value> {
        resolve(&self.segments, value)
    }

    /// Renders the location as a JSON array: keys as strings, indexes as
    /// numbers.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Loc;
    ///
    /// assert_eq!(Loc::new().key("query").index(0).to_value().to_string(), r#"["query",0]"#);
    /// ```
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Array(
            self.segments
                .iter()
                .map(|segment| match segment {
                    LocSegment::Key(key) => Value::from(key.as_str()),
                    LocSegment::Index(index) => Value::from(*index),
                })
                .collect(),
        )
    }
}

/// [`Loc::resolve`] for the steps `segments`.
fn resolve<'v>(segments: &[LocSegment], value: &'v Value) -> Option<&'v Value> {
    let mut current = value;
    for segment in segments {
        current = match (segment, current) {
            (LocSegment::Key(key), Value::Object(object)) => object.get(key)?,
            (LocSegment::Index(index), Value::Array(items)) => items.get(*index)?,
            _ => return None,
        };
    }
    Some(current)
}

/// Serialized as [`to_value`](Loc::to_value) writes it.
impl Serialize for Loc {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut list = serializer.serialize_seq(Some(self.segments.len()))?;
        for segment in &self.segments {
            match segment {
                LocSegment::Key(key) => list.serialize_element(key)?,
                LocSegment::Index(index) => list.serialize_element(index)?,
            }
        }
        list.end()
    }
}

impl FromIterator<LocSegment> for Loc {
    fn from_iter<I: IntoIterator<Item = LocSegment>>(segments: I) -> Self {
        Self {
            segments: segments.into_iter().collect(),
        }
    }
}

impl Extend<LocSegment> for Loc {
    fn extend<I: IntoIterator<Item = LocSegment>>(&mut self, segments: I) {
        self.segments.extend(segments);
    }
}

/// One problem found in a request: an entry of the `detail` list.
///
/// It renders as `{"type", "loc", "msg", "input", "ctx"}`, in that order;
/// `ctx` only when the error has one.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{ErrorDetail, Loc};
///
/// let detail = ErrorDetail::new("missing", Loc::new().key("query").key("q"), "Field required", ());
///
/// assert_eq!(
///     detail.to_value().to_string(),
///     r#"{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}"#,
/// );
/// ```
#[derive(Clone)]
pub struct ErrorDetail {
    kind: String,
    loc: Loc,
    msg: String,
    input: Input,
    ctx: Option<Map<String, Value>>,
}

/// Where the `input` of an [`ErrorDetail`] is.
#[derive(Clone)]
enum Input {
    /// Here.
    Owned(Value),
    /// In the body, which every error of it shares: a copy per error could
    /// take many times the memory of the body.
    InBody {
        body: Arc<Value>,
        /// How many steps of the location, after `"body"`, lead to it.
        steps: usize,
    },
}

impl PartialEq for ErrorDetail {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.loc == other.loc
            && self.msg == other.msg
            && self.ctx == other.ctx
            && self.input() == other.input()
    }
}

impl fmt::Debug for ErrorDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ErrorDetail")
            .field("kind", &self.kind)
            .field("loc", &self.loc)
            .field("msg", &self.msg)
            .field("input", self.input())
            .field("ctx", &self.ctx)
            .finish()
    }
}

impl ErrorDetail {
    /// Creates a detail with no `ctx`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// let detail = ErrorDetail::new(
    ///     "string_unicode",
    ///     Loc::new().key("path").key("name"),
    ///     "Input should be a valid string, unable to parse raw data as a unicode string",
    ///     "",
    /// );
    ///
    /// assert_eq!(detail.kind(), "string_unicode");
    /// ```
    #[must_use]
    pub fn new(
        kind: impl Into<String>,
        loc: Loc,
        msg: impl Into<String>,
        input: impl Into<Value>,
    ) -> Self {
        Self {
            kind: kind.into(),
            loc,
            msg: msg.into(),
            input: Input::Owned(input.into()),
            ctx: None,
        }
    }

    /// Creates the detail for a parameter whose text `input`, found at
    /// `loc`, failed with `error`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, FromParam, Loc};
    ///
    /// let error = u8::from_param("300").unwrap_err();
    /// let detail = ErrorDetail::from_param(Loc::new().key("path").key("n"), "300", &error);
    ///
    /// assert_eq!(
    ///     detail.to_value().to_string(),
    ///     r#"{"type":"less_than_equal","loc":["path","n"],"msg":"Input should be less than or equal to 255","input":"300","ctx":{"le":255}}"#,
    /// );
    /// ```
    #[must_use]
    pub fn from_param(loc: Loc, input: &str, error: &ParamError) -> Self {
        Self {
            kind: error.kind().to_owned(),
            loc,
            msg: error.message().to_owned(),
            input: Input::Owned(Value::from(input)),
            ctx: error.context().cloned(),
        }
    }

    /// The error for a value already read, at `loc`. Its `input` is `null`
    /// until it is located in what the request sent.
    pub(crate) fn of_value(loc: Loc, error: &ParamError) -> Self {
        let ctx = error.context().cloned().unwrap_or_default();
        Self::new(error.kind(), loc, error.message(), Value::Null).with_ctx(ctx)
    }

    /// The same error about the value at `loc` of a whole `body`, shared and
    /// not copied. `loc` starts with `"body"`; when its last step is a key
    /// the body lacks (`missing`), the `input` is the object without it.
    pub(crate) fn in_body(mut self, loc: Loc, body: &Arc<Value>, missing: bool) -> Self {
        self.input = Input::InBody {
            body: Arc::clone(body),
            steps: loc.segments.len().saturating_sub(1 + usize::from(missing)),
        };
        self.loc = loc;
        self
    }

    /// Moves the detail to `loc`, with `input` as the value found there.
    pub(crate) fn relocate(&mut self, loc: Loc, input: Value) {
        self.loc = loc;
        self.input = Input::Owned(input);
    }

    /// Sets the values the message refers to. An empty map leaves `ctx`
    /// out, as if it had never been set.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    /// use serde_json::{Map, json};
    ///
    /// let mut ctx = Map::new();
    /// ctx.insert("ge".to_owned(), json!(1));
    /// let detail = ErrorDetail::new("greater_than_equal", Loc::new(), "Input should be greater than or equal to 1", 0)
    ///     .with_ctx(ctx);
    ///
    /// assert_eq!(detail.ctx().unwrap()["ge"], 1);
    /// ```
    #[must_use]
    pub fn with_ctx(mut self, ctx: Map<String, Value>) -> Self {
        self.ctx = (!ctx.is_empty()).then_some(ctx);
        self
    }

    /// The error `type`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// assert_eq!(ErrorDetail::new("missing", Loc::new(), "Field required", ()).kind(), "missing");
    /// ```
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Where the error is.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// let loc = Loc::new().key("path").key("id");
    /// assert_eq!(ErrorDetail::new("missing", loc.clone(), "Field required", ()).loc(), &loc);
    /// ```
    #[must_use]
    pub fn loc(&self) -> &Loc {
        &self.loc
    }

    /// The human readable message.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// assert_eq!(ErrorDetail::new("missing", Loc::new(), "Field required", ()).msg(), "Field required");
    /// ```
    #[must_use]
    pub fn msg(&self) -> &str {
        &self.msg
    }

    /// The value that was rejected, as received.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    /// use serde_json::json;
    ///
    /// assert_eq!(ErrorDetail::new("int_parsing", Loc::new(), "...", "abc").input(), &json!("abc"));
    /// ```
    #[must_use]
    pub fn input(&self) -> &Value {
        const NULL: &Value = &Value::Null;
        match &self.input {
            Input::Owned(value) => value,
            Input::InBody { body, steps } => self
                .loc
                .segments
                .get(1..=*steps)
                .and_then(|steps| resolve(steps, body))
                .unwrap_or(NULL),
        }
    }

    /// The values the message refers to, if any.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// assert!(ErrorDetail::new("missing", Loc::new(), "Field required", ()).ctx().is_none());
    /// ```
    #[must_use]
    pub fn ctx(&self) -> Option<&Map<String, Value>> {
        self.ctx.as_ref()
    }

    /// Renders the detail as a JSON object with the keys `type`, `loc`,
    /// `msg`, `input` and, when present, `ctx`, in that order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc};
    ///
    /// let detail = ErrorDetail::new("int_parsing", Loc::new().key("path").key("id"), "bad", "x");
    ///
    /// assert_eq!(
    ///     detail.to_value().to_string(),
    ///     r#"{"type":"int_parsing","loc":["path","id"],"msg":"bad","input":"x"}"#,
    /// );
    /// ```
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("type".to_owned(), Value::from(self.kind.as_str()));
        object.insert("loc".to_owned(), self.loc.to_value());
        object.insert("msg".to_owned(), Value::from(self.msg.as_str()));
        object.insert("input".to_owned(), self.input().clone());
        if let Some(ctx) = &self.ctx {
            object.insert("ctx".to_owned(), Value::Object(ctx.clone()));
        }
        Value::Object(object)
    }
}

/// Every problem found in a request's input; answered as `422`.
///
/// It holds at least one [`ErrorDetail`]. As a response it is
/// `422 Unprocessable Entity` with `content-type: application/json` and the
/// body `{"detail": [...]}`, the details in the order they were found.
///
/// # Examples
///
/// ```
/// use axum::response::IntoResponse;
/// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
///
/// let error = ValidationError::new(ErrorDetail::new(
///     "int_parsing",
///     Loc::new().key("path").key("id"),
///     "Input should be a valid integer, unable to parse string as an integer",
///     "abc",
/// ));
///
/// assert_eq!(error.into_response().status(), 422);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError {
    /// Never empty.
    details: Vec<ErrorDetail>,
}

impl ValidationError {
    /// Creates an error holding one detail.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// let error = ValidationError::new(ErrorDetail::new("missing", Loc::new(), "Field required", ()));
    ///
    /// assert_eq!(error.details().len(), 1);
    /// ```
    #[must_use]
    pub fn new(first: ErrorDetail) -> Self {
        Self {
            details: vec![first],
        }
    }

    /// Creates an error from a list of details, or returns `None` when the
    /// list is empty: there is no error to report.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// assert!(ValidationError::from_details(Vec::new()).is_none());
    ///
    /// let detail = ErrorDetail::new("missing", Loc::new(), "Field required", ());
    /// assert!(ValidationError::from_details(vec![detail]).is_some());
    /// ```
    #[must_use]
    pub fn from_details(details: Vec<ErrorDetail>) -> Option<Self> {
        if details.is_empty() {
            None
        } else {
            Some(Self { details })
        }
    }

    /// Adds a detail after the ones already held.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// let detail = ErrorDetail::new("missing", Loc::new(), "Field required", ());
    /// let mut error = ValidationError::new(detail.clone());
    /// error.push(detail);
    ///
    /// assert_eq!(error.details().len(), 2);
    /// ```
    pub fn push(&mut self, detail: ErrorDetail) {
        self.details.push(detail);
    }

    /// Adds the details of `other` after the ones already held.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// let query = ErrorDetail::new("missing", Loc::new().key("query").key("q"), "Field required", ());
    /// let body = ErrorDetail::new("missing", Loc::new().key("body"), "Field required", ());
    /// let mut error = ValidationError::new(query.clone());
    /// error.extend(ValidationError::new(body.clone()));
    ///
    /// assert_eq!(error.details(), [query, body]);
    /// ```
    pub fn extend(&mut self, other: Self) {
        self.details.extend(other.details);
    }

    /// The details, in the order they were found. Never empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// let error = ValidationError::new(ErrorDetail::new("missing", Loc::new(), "Field required", ()));
    ///
    /// assert_eq!(error.details()[0].kind(), "missing");
    /// ```
    #[must_use]
    pub fn details(&self) -> &[ErrorDetail] {
        &self.details
    }

    /// Renders the response body: `{"detail": [...]}`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
    ///
    /// let error = ValidationError::new(ErrorDetail::new("missing", Loc::new().key("query").key("q"), "Field required", ()));
    ///
    /// assert_eq!(
    ///     error.to_value().to_string(),
    ///     r#"{"detail":[{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}]}"#,
    /// );
    /// ```
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert(
            "detail".to_owned(),
            Value::Array(self.details.iter().map(ErrorDetail::to_value).collect()),
        );
        Value::Object(object)
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.details.len();
        let noun = if count == 1 { "error" } else { "errors" };
        write!(f, "{count} validation {noun}:")?;
        for detail in &self.details {
            write!(f, "\n- {}: {}", detail.loc.to_value(), detail.msg)?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationError {}

/// Serialized as [`to_value`](ErrorDetail::to_value) writes it.
impl Serialize for ErrorDetail {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = serializer.serialize_map(None)?;
        object.serialize_entry("type", &self.kind)?;
        object.serialize_entry("loc", &self.loc)?;
        object.serialize_entry("msg", &self.msg)?;
        object.serialize_entry("input", self.input())?;
        if let Some(ctx) = &self.ctx {
            object.serialize_entry("ctx", ctx)?;
        }
        object.end()
    }
}

/// Serialized as [`to_value`](ValidationError::to_value) writes it: the
/// body of the `422` answer.
impl Serialize for ValidationError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = serializer.serialize_map(Some(1))?;
        object.serialize_entry("detail", &self.details)?;
        object.end()
    }
}

/// Answers `422` with [`to_value`](ValidationError::to_value) as the body.
///
/// The response also carries the error itself in its
/// [extensions](Response::extensions). That is how fastapi-rust tells the
/// rejection of an argument that failed validation from any other rejection,
/// whatever type wraps it, and joins those of several arguments into one
/// `422`; a middleware can read it the same way.
///
/// # Examples
///
/// ```
/// use axum::response::IntoResponse;
/// use fastapi_rust::{ErrorDetail, Loc, ValidationError};
///
/// let error = ValidationError::new(ErrorDetail::new("missing", Loc::new(), "Field required", ()));
/// let response = error.clone().into_response();
///
/// assert_eq!(response.status(), 422);
/// assert_eq!(response.extensions().get::<ValidationError>(), Some(&error));
/// ```
impl IntoResponse for ValidationError {
    fn into_response(self) -> Response {
        let mut response = (
            StatusCode::UNPROCESSABLE_ENTITY,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            // Written straight from the errors: `to_value` copies every input.
            serde_json::to_string(&self).unwrap_or_else(|_| self.to_value().to_string()),
        )
            .into_response();
        response.extensions_mut().insert(self);
        response
    }
}

#[cfg(test)]
mod tests {
    //! Property tests that mirror the theorems on `realPrefix` in
    //! `proofs/FastapiRustProofs/ErrorLoc.lean`, under their names.

    use proptest::prelude::*;
    use serde_json::Value;

    use super::{Loc, LocSegment};

    fn loc() -> impl Strategy<Value = Loc> {
        prop::collection::vec(
            prop_oneof![
                "[abc]".prop_map(LocSegment::Key),
                (0_usize..3).prop_map(LocSegment::Index),
            ],
            0..4,
        )
        .prop_map(|segments| segments.into_iter().collect())
    }

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<i64>().prop_map(Value::from),
            "[a-z]{0,3}".prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 32, 3, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Array),
                prop::collection::vec(("[abc]", inner), 0..3)
                    .prop_map(|fields| Value::Object(fields.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Lean: `realPrefix_resolves`: the prefix is a prefix of the
        /// location, and it resolves, to the value returned with it.
        #[test]
        fn real_prefix_resolves(v in value(), loc in loc()) {
            let (prefix, found) = loc.real_prefix(&v);
            prop_assert!(loc.segments().starts_with(prefix.segments()));
            prop_assert_eq!(prefix.resolve(&v), Some(found));
        }

        /// Lean: `realPrefix_of_resolves`: a location that resolves is kept
        /// whole.
        #[test]
        fn real_prefix_of_resolves(v in value(), loc in loc()) {
            if let Some(found) = loc.resolve(&v) {
                prop_assert_eq!(loc.real_prefix(&v), (loc.clone(), found));
            }
        }

        /// Lean: `realPrefix_stuck`: where the prefix stops, the next step
        /// of the location does not exist.
        #[test]
        fn real_prefix_stuck(v in value(), loc in loc()) {
            let (prefix, found) = loc.real_prefix(&v);
            if let Some(next) = loc.segments().get(prefix.segments().len()) {
                let step: Loc = std::iter::once(next.clone()).collect();
                prop_assert_eq!(step.resolve(found), None);
            }
        }

        /// Lean: `locate_of_resolves`: a location that resolves is kept
        /// whole, with the value there.
        #[test]
        fn locate_of_resolves(v in value(), loc in loc()) {
            if let Some(found) = loc.resolve(&v) {
                prop_assert_eq!(loc.locate(&v), (loc.clone(), found));
            }
        }

        /// Lean: `locate_spec`: the location reported is a prefix that
        /// resolves to the input, or the location itself with only its
        /// last step, a key, missing from the object that is the input.
        #[test]
        fn locate_spec(v in value(), loc in loc()) {
            let (at, input) = loc.locate(&v);
            let resolves = loc.segments().starts_with(at.segments()) && at.resolve(&v) == Some(input);
            let missing = match loc.segments().split_last() {
                Some((LocSegment::Key(key), parent)) => {
                    let parent: Loc = parent.iter().cloned().collect();
                    at == loc
                        && parent.resolve(&v) == Some(input)
                        && input.as_object().is_some_and(|object| !object.contains_key(key))
                }
                _ => false,
            };
            prop_assert!(resolves || missing, "{:?} gave {:?} {}", loc, at, input);
        }
    }
}
