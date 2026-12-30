//! How a parameter value is read from its text, as found in a URL.
//!
//! Path parameters (and, from step 5, query parameters) arrive as text. A
//! type that implements [`FromParam`] turns that text into a value or says
//! why it cannot, with the error `type` and message FastAPI (Pydantic) uses
//! for the same mistake. The parsers here are pure functions: text in, value
//! or [`ParamError`] out.

use std::fmt::{self, Write};

use serde_json::{Map, Number, Value};

use crate::schema::{JsonSchema, Schema};

/// Why a parameter's text could not be read as a value of its type.
///
/// It holds what the 422 response reports for the parameter: a machine
/// readable `kind` (the `type` of a FastAPI error, such as `int_parsing`),
/// a human readable `message`, and an optional `context` with the values the
/// message refers to (such as `{"le": 255}`).
///
/// # Examples
///
/// ```
/// use fastapi_rust::FromParam;
///
/// let error = u8::from_param("256").unwrap_err();
///
/// assert_eq!(error.kind(), "less_than_equal");
/// assert_eq!(error.message(), "Input should be less than or equal to 255");
/// assert_eq!(error.context().unwrap()["le"], 255);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParamError {
    kind: &'static str,
    message: String,
    context: Option<Map<String, Value>>,
}

impl ParamError {
    /// Creates an error with no context.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ParamError;
    ///
    /// let error = ParamError::new("uuid_parsing", "Input should be a valid UUID");
    ///
    /// assert_eq!(error.kind(), "uuid_parsing");
    /// assert!(error.context().is_none());
    /// ```
    #[must_use]
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            context: None,
        }
    }

    /// The error for a value that is none of `values`, the ones an enum has:
    /// FastAPI's `enum` error, which lists them as Python writes text.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ParamError;
    ///
    /// let error = ParamError::one_of(["red", "green", "blue"]);
    ///
    /// assert_eq!(error.kind(), "enum");
    /// assert_eq!(error.message(), "Input should be 'red', 'green' or 'blue'");
    /// assert_eq!(error.context().unwrap()["expected"], "'red', 'green' or 'blue'");
    /// ```
    #[must_use]
    pub fn one_of<T: AsRef<str>>(values: impl IntoIterator<Item = T>) -> Self {
        let mut values: Vec<String> = values
            .into_iter()
            .map(|value| python_text(value.as_ref()))
            .collect();
        let last = values.pop().unwrap_or_default();
        let expected = if values.is_empty() {
            last
        } else {
            format!("{} or {last}", values.join(", "))
        };
        Self::new("enum", format!("Input should be {expected}")).with_context("expected", expected)
    }

    /// Adds `key: value` to the context, keeping the keys in the order they
    /// were added.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ParamError;
    ///
    /// let error = ParamError::new("too_long", "String should have at most 8 characters")
    ///     .with_context("max_length", 8);
    ///
    /// assert_eq!(error.context().unwrap()["max_length"], 8);
    /// ```
    #[must_use]
    pub fn with_context(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.context
            .get_or_insert_with(Map::new)
            .insert(key.to_owned(), value.into());
        self
    }

    /// The error `type`, such as `int_parsing`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FromParam;
    ///
    /// assert_eq!(bool::from_param("maybe").unwrap_err().kind(), "bool_parsing");
    /// ```
    #[must_use]
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    /// The human readable message.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FromParam;
    ///
    /// assert_eq!(
    ///     f64::from_param("inf").unwrap_err().message(),
    ///     "Input should be a finite number",
    /// );
    /// ```
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The values the message refers to, if any.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FromParam;
    ///
    /// assert!(u8::from_param("x").unwrap_err().context().is_none());
    /// assert_eq!(u8::from_param("-1").unwrap_err().context().unwrap()["ge"], 0);
    /// ```
    #[must_use]
    pub fn context(&self) -> Option<&Map<String, Value>> {
        self.context.as_ref()
    }
}

/// `text` as Python's `repr` writes it: in single quotes, unless it has one
/// and no double quote.
fn python_text(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut written = String::from(quote);
    for character in text.chars() {
        let code = u32::from(character);
        match character {
            '\n' => written.push_str("\\n"),
            '\r' => written.push_str("\\r"),
            '\t' => written.push_str("\\t"),
            '\\' => written.push_str("\\\\"),
            _ if character == quote => {
                written.push('\\');
                written.push(quote);
            }
            ' ' => written.push(' '),
            _ if character.is_control() || character.is_whitespace() => {
                // Writing to a `String` does not fail.
                let _ = if code < 0x100 {
                    write!(written, "\\x{code:02x}")
                } else {
                    write!(written, "\\u{code:04x}")
                };
            }
            _ => written.push(character),
        }
    }
    written.push(quote);
    written
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParamError {}

/// A type that can be read from the text of a parameter.
///
/// Implemented for the integer types that implement [`Schema`] (`i8` to
/// `i64`, `isize`, `u8` to `u64`, `usize`), `f32`, `f64`, `bool` and
/// `String`. The rules follow Pydantic, a little stricter for integers:
///
/// - integers: an optional `+` or `-` and then ASCII digits, nothing else (no
///   spaces, no `_`, no `1.0`); a value outside the type's range is a
///   `greater_than_equal` or `less_than_equal` error whose bound is the
///   `minimum` or `maximum` the type's [`Schema`] publishes;
/// - floats: what Rust's `str::parse` accepts, except `nan`, `inf` and
///   `infinity` (`finite_number`); a number outside the finite range the
///   type's [`Schema`] publishes is a `greater_than_equal` or
///   `less_than_equal` error, compared as `f64`; an `f32` is parsed directly,
///   rounded once;
/// - `bool`: `true`, `false`, `1`, `0`, `on`, `off`, `yes`, `no`, `t`, `f`,
///   `y`, `n`, in any case;
/// - `String`: any text.
///
/// The [`Schema`] bound is what documents the parameter in OpenAPI.
///
/// # Examples
///
/// Implementing it for your own type:
///
/// ```
/// use fastapi_rust::{FromParam, JsonSchema, ParamError, Schema};
///
/// /// A lowercase slug such as `red-shoes`.
/// #[derive(Debug, PartialEq)]
/// struct Slug(String);
///
/// impl Schema for Slug {
///     fn schema() -> JsonSchema {
///         JsonSchema::String
///     }
/// }
///
/// impl FromParam for Slug {
///     fn from_param(text: &str) -> Result<Self, ParamError> {
///         if !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
///             Ok(Slug(text.to_owned()))
///         } else {
///             Err(ParamError::new("slug_parsing", "Input should be a lowercase slug"))
///         }
///     }
/// }
///
/// assert_eq!(Slug::from_param("red-shoes"), Ok(Slug("red-shoes".to_owned())));
/// assert_eq!(Slug::from_param("Red").unwrap_err().kind(), "slug_parsing");
/// ```
pub trait FromParam: Schema + Sized {
    /// Reads a value from `text`, which is already percent-decoded.
    ///
    /// # Errors
    ///
    /// Returns a [`ParamError`] when `text` is not a valid value of the type.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FromParam;
    ///
    /// assert_eq!(u32::from_param("42"), Ok(42));
    /// assert!(u32::from_param("4.2").is_err());
    /// ```
    fn from_param(text: &str) -> Result<Self, ParamError>;
}

/// Where an integer that is well formed lies with respect to a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Magnitude {
    /// Exactly representable as `i128`.
    Exact(i128),
    /// Below `i128::MIN`.
    TooSmall,
    /// Above `i128::MAX`.
    TooLarge,
}

/// Reads integer text: an optional sign and one or more ASCII digits.
///
/// Returns `None` when the text is not of that form. Values beyond `i128`
/// are not lost: they are reported as `TooSmall` or `TooLarge`, so the range
/// check can still reject them with the right bound.
fn integer_text(text: &str) -> Option<Magnitude> {
    let bytes = text.as_bytes();
    let (negative, digits) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, bytes),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut magnitude: u128 = 0;
    for digit in digits {
        let next = magnitude
            .checked_mul(10)
            .and_then(|value| value.checked_add(u128::from(digit - b'0')));
        match next {
            Some(value) => magnitude = value,
            None => return Some(beyond(negative)),
        }
    }
    if negative {
        // `0 - magnitude` fits unless the magnitude passes `i128::MIN`'s.
        match i128::try_from(magnitude) {
            Ok(value) => Some(Magnitude::Exact(-value)),
            Err(_) if magnitude == i128::MIN.unsigned_abs() => Some(Magnitude::Exact(i128::MIN)),
            Err(_) => Some(Magnitude::TooSmall),
        }
    } else {
        Some(i128::try_from(magnitude).map_or(Magnitude::TooLarge, Magnitude::Exact))
    }
}

/// The magnitude of a number with more digits than `u128` holds.
fn beyond(negative: bool) -> Magnitude {
    if negative {
        Magnitude::TooSmall
    } else {
        Magnitude::TooLarge
    }
}

/// True for text [`FromParam`] reads as an integer, of any size.
pub(crate) fn is_integer(text: &str) -> bool {
    integer_text(text).is_some()
}

/// The error for text that is not an integer.
pub(crate) fn int_parsing() -> ParamError {
    ParamError::new(
        "int_parsing",
        "Input should be a valid integer, unable to parse string as an integer",
    )
}

/// The error for text that is not a number.
pub(crate) fn float_parsing() -> ParamError {
    ParamError::new(
        "float_parsing",
        "Input should be a valid number, unable to parse string as a number",
    )
}

/// The error for text that is not a boolean.
pub(crate) fn bool_parsing() -> ParamError {
    ParamError::new(
        "bool_parsing",
        "Input should be a valid boolean, unable to interpret input",
    )
}

/// Parses integer text and checks it against the inclusive bounds `minimum`
/// and `maximum` (`None` is no bound).
fn parse_integer(
    text: &str,
    minimum: Option<i128>,
    maximum: Option<i128>,
) -> Result<i128, ParamError> {
    let magnitude = integer_text(text).ok_or_else(int_parsing)?;
    if let Some(error) = magnitude_error(magnitude, minimum, maximum) {
        return Err(error);
    }
    match magnitude {
        Magnitude::Exact(value) => Ok(value),
        // Only reachable with a missing bound on that side; no type of this
        // crate has one.
        Magnitude::TooSmall | Magnitude::TooLarge => Err(int_parsing()),
    }
}

/// The error for the integer `text` when it is beyond one of the inclusive
/// bounds; `None` when it is within both, or is not an integer.
pub(crate) fn integer_range_error(
    text: &str,
    minimum: Option<i128>,
    maximum: Option<i128>,
) -> Option<ParamError> {
    magnitude_error(integer_text(text)?, minimum, maximum)
}

/// The error for the bound `magnitude` is beyond, if any.
fn magnitude_error(
    magnitude: Magnitude,
    minimum: Option<i128>,
    maximum: Option<i128>,
) -> Option<ParamError> {
    let below = |min: i128| match magnitude {
        Magnitude::Exact(value) => value < min,
        Magnitude::TooSmall => true,
        Magnitude::TooLarge => false,
    };
    let above = |max: i128| match magnitude {
        Magnitude::Exact(value) => value > max,
        Magnitude::TooSmall => false,
        Magnitude::TooLarge => true,
    };
    if let Some(min) = minimum.filter(|&min| below(min)) {
        return Some(
            ParamError::new(
                "greater_than_equal",
                format!("Input should be greater than or equal to {min}"),
            )
            .with_context("ge", bound(min)),
        );
    }
    if let Some(max) = maximum.filter(|&max| above(max)) {
        return Some(
            ParamError::new(
                "less_than_equal",
                format!("Input should be less than or equal to {max}"),
            )
            .with_context("le", bound(max)),
        );
    }
    None
}

/// A bound as a JSON number, exact when `serde_json` can write it.
fn bound(value: i128) -> Value {
    Number::from_i128(value).map_or_else(|| Value::String(value.to_string()), Value::Number)
}

/// The range an integer type publishes in its schema.
fn published_range<T: Schema>() -> (Option<i128>, Option<i128>) {
    match T::schema() {
        JsonSchema::Integer {
            minimum, maximum, ..
        } => (minimum, maximum),
        _ => (None, None),
    }
}

macro_rules! from_param_integer {
    ($($ty:ty),*) => {
        $(
            impl FromParam for $ty {
                fn from_param(text: &str) -> Result<Self, ParamError> {
                    // The bounds come from the schema, so the check and the
                    // published `minimum` and `maximum` cannot disagree.
                    let (minimum, maximum) = published_range::<$ty>();
                    let value = parse_integer(text, minimum, maximum)?;
                    <$ty>::try_from(value).map_err(|_| int_parsing())
                }
            }
        )*
    };
}

from_param_integer!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

/// The finite range a float type publishes in its schema.
fn published_float_range<T: Schema>() -> (Option<f64>, Option<f64>) {
    match T::schema() {
        JsonSchema::Number {
            minimum, maximum, ..
        } => (minimum, maximum),
        _ => (None, None),
    }
}

/// True for the spellings of `NaN` and the infinities that Rust's float
/// parser accepts: `nan`, `inf` and `infinity`, any case, optionally signed.
fn is_non_finite_literal(text: &str) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    ["nan", "inf", "infinity"]
        .iter()
        .any(|word| word.eq_ignore_ascii_case(unsigned))
}

/// A float bound as JSON, the same text the schema publishes.
fn float_bound(value: f64) -> Value {
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// Checks float text against Rust's grammar and the inclusive bounds the
/// type publishes. The comparison is done on the text read as `f64`, so a
/// number too large even for `f64` (`1e400`) is still out of range, not
/// infinite.
fn check_float(text: &str, minimum: Option<f64>, maximum: Option<f64>) -> Result<(), ParamError> {
    let wide: f64 = text.parse().map_err(|_| float_parsing())?;
    if is_non_finite_literal(text) {
        return Err(ParamError::new(
            "finite_number",
            "Input should be a finite number",
        ));
    }
    float_range_error(wide, minimum, maximum).map_or(Ok(()), Err)
}

/// The error for `value` when it is beyond one of the inclusive bounds.
pub(crate) fn float_range_error(
    value: f64,
    minimum: Option<f64>,
    maximum: Option<f64>,
) -> Option<ParamError> {
    if let Some(min) = minimum.filter(|&min| value < min) {
        let min = float_bound(min);
        return Some(
            ParamError::new(
                "greater_than_equal",
                format!("Input should be greater than or equal to {min}"),
            )
            .with_context("ge", min),
        );
    }
    if let Some(max) = maximum.filter(|&max| value > max) {
        let max = float_bound(max);
        return Some(
            ParamError::new(
                "less_than_equal",
                format!("Input should be less than or equal to {max}"),
            )
            .with_context("le", max),
        );
    }
    None
}

/// The error for an infinite `value`: a number of a JSON body beyond the range
/// of `f32`, which `serde` reads as an infinity. JSON itself has none, and a
/// number beyond `f64` is refused before it gets here.
pub(crate) fn f32_range_error(value: f32) -> Option<ParamError> {
    if !value.is_infinite() {
        return None;
    }
    float_range_error(
        f64::from(value),
        Some(f64::from(f32::MIN)),
        Some(f64::from(f32::MAX)),
    )
}

/// Parses float text as `T` once it passed `check_float`.
///
/// `T` is parsed directly from the text, so an `f32` is rounded once, not
/// through `f64`. Text within the published bounds always gives a finite
/// value; the `finite_number` error is only a guard.
fn parse_float<T: std::str::FromStr + Schema>(
    text: &str,
    is_finite: fn(&T) -> bool,
) -> Result<T, ParamError> {
    let (minimum, maximum) = published_float_range::<T>();
    check_float(text, minimum, maximum)?;
    match text.parse::<T>() {
        Ok(value) if is_finite(&value) => Ok(value),
        Ok(_) => Err(ParamError::new(
            "finite_number",
            "Input should be a finite number",
        )),
        Err(_) => Err(float_parsing()),
    }
}

impl FromParam for f64 {
    fn from_param(text: &str) -> Result<Self, ParamError> {
        parse_float(text, |value: &f64| value.is_finite())
    }
}

// Parsed as `f32` directly, so the value is rounded once. Text above the
// published maximum (`1e39`, or `3.4028235e38`, which would round to
// `f32::MAX`) is a range error.
impl FromParam for f32 {
    fn from_param(text: &str) -> Result<Self, ParamError> {
        parse_float(text, |value: &f32| value.is_finite())
    }
}

/// Pydantic's words for a boolean, compared without regard to ASCII case.
pub(crate) fn parse_bool(text: &str) -> Result<bool, ParamError> {
    const TRUE: [&str; 6] = ["true", "1", "on", "yes", "t", "y"];
    const FALSE: [&str; 6] = ["false", "0", "off", "no", "f", "n"];
    if TRUE.iter().any(|word| word.eq_ignore_ascii_case(text)) {
        Ok(true)
    } else if FALSE.iter().any(|word| word.eq_ignore_ascii_case(text)) {
        Ok(false)
    } else {
        Err(bool_parsing())
    }
}

impl FromParam for bool {
    fn from_param(text: &str) -> Result<Self, ParamError> {
        parse_bool(text)
    }
}

impl FromParam for String {
    fn from_param(text: &str) -> Result<Self, ParamError> {
        Ok(text.to_owned())
    }
}
