//! How a Rust type describes itself as JSON Schema.
//!
//! [`Schema`] is implemented for `bool`; the integer types `i8`, `i16`,
//! `i32`, `i64`, `isize`, `u8`, `u16`, `u32`, `u64` and `usize`; the
//! floating point types `f32` and `f64`; `String`; and `Option<T>` and
//! `Vec<T>` for any `T` that implements it. It is not implemented for `i128`,
//! `u128`, `char`, `str` or `()`. Its result, a [`JsonSchema`], is a plain value: building and
//! rendering it does no I/O, so the OpenAPI document can be assembled once at
//! startup.

use serde_json::{Map, Number, Value, json};

/// A JSON Schema fragment in the OpenAPI 3.1 dialect.
///
/// It is built by [`Schema::schema`] and rendered as JSON by
/// [`to_value`](JsonSchema::to_value). New kinds of schema (objects and
/// references) are added in later steps, so a `match` on it outside this crate
/// needs a wildcard arm.
///
/// # Examples
///
/// ```
/// use rastapi::{JsonSchema, Schema};
///
/// assert_eq!(<Vec<String>>::schema(), JsonSchema::Array {
///     items: Box::new(JsonSchema::String),
/// });
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum JsonSchema {
    /// `true` or `false`; the schema of `bool`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(bool::schema(), JsonSchema::Boolean);
    /// ```
    Boolean,
    /// A whole number, optionally with an OpenAPI format and inclusive bounds.
    ///
    /// The bounds are `i128` so that both `i64::MIN` and `u64::MAX` fit.
    /// `format` is only an annotation for JSON Schema validators, so the
    /// integer types of this crate always publish their range as bounds too.
    ///
    /// A bound below `i64::MIN` or above `u64::MAX` cannot be written exactly
    /// by `serde_json`, so [`to_value`](JsonSchema::to_value) omits it. A
    /// rounded bound could reject a valid value; an omitted one only makes the
    /// schema accept more. The fields are not checked against each other: a
    /// `minimum` above `maximum` or an unknown `format` is rendered as given.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(u8::schema(), JsonSchema::Integer {
    ///     format: None,
    ///     minimum: Some(0),
    ///     maximum: Some(255),
    /// });
    /// ```
    Integer {
        /// The OpenAPI format, such as `"int32"` or `"int64"`.
        format: Option<&'static str>,
        /// The smallest accepted value, inclusive.
        minimum: Option<i128>,
        /// The largest accepted value, inclusive.
        maximum: Option<i128>,
    },
    /// A number that may have a fractional part, optionally with an OpenAPI
    /// format and inclusive bounds.
    ///
    /// Only finite numbers have a JSON representation: `serde_json` writes
    /// `NaN` and the infinities of `f32` and `f64` as `null`, which this
    /// schema does not accept. As for integers, `format` is only an
    /// annotation, so `f32` and `f64` publish their finite range as bounds:
    /// `1e39` is a JSON number, but not an `f32`.
    ///
    /// [`to_value`](JsonSchema::to_value) omits a bound that is not finite,
    /// since JSON cannot write it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(f64::schema(), JsonSchema::Number {
    ///     format: Some("double"),
    ///     minimum: Some(f64::MIN),
    ///     maximum: Some(f64::MAX),
    /// });
    /// ```
    Number {
        /// The OpenAPI format, such as `"float"` or `"double"`.
        format: Option<&'static str>,
        /// The smallest accepted value, inclusive.
        minimum: Option<f64>,
        /// The largest accepted value, inclusive.
        maximum: Option<f64>,
    },
    /// Text; the schema of `String`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(String::schema(), JsonSchema::String);
    /// ```
    String,
    /// A list whose elements all match `items`; the schema of `Vec<T>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(<Vec<bool>>::schema(), JsonSchema::Array {
    ///     items: Box::new(JsonSchema::Boolean),
    /// });
    /// ```
    Array {
        /// The schema every element must match.
        items: Box<JsonSchema>,
    },
    /// The inner schema or `null`; the schema of `Option<T>`.
    ///
    /// Build it with [`JsonSchema::nullable`], which never nests one
    /// `Nullable` directly inside another.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(
    ///     <Option<String>>::schema(),
    ///     JsonSchema::Nullable(Box::new(JsonSchema::String)),
    /// );
    /// ```
    Nullable(Box<JsonSchema>),
}

impl JsonSchema {
    /// Wraps `inner` so that `null` is also accepted.
    ///
    /// The result is always a single `Nullable` layer: any `Nullable` layers
    /// already around `inner` are removed first. So `Option<Option<T>>`
    /// describes the same values as `Option<T>`: JSON has only one `null`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::JsonSchema;
    ///
    /// let once = JsonSchema::nullable(JsonSchema::String);
    /// let twice = JsonSchema::nullable(once.clone());
    ///
    /// assert_eq!(once, JsonSchema::Nullable(Box::new(JsonSchema::String)));
    /// assert_eq!(twice, once);
    /// ```
    #[must_use]
    pub fn nullable(inner: JsonSchema) -> JsonSchema {
        let mut inner = inner;
        while let JsonSchema::Nullable(next) = inner {
            inner = *next;
        }
        JsonSchema::Nullable(Box::new(inner))
    }

    /// Renders the schema as a JSON value, ready to be placed in an OpenAPI
    /// document.
    ///
    /// Keys come out in a fixed order (`type`, then `format`, then the other
    /// keywords), so the same schema always serializes to the same text.
    /// `Nullable` renders as `{"anyOf":[<inner>,{"type":"null"}]}`, the shape
    /// Pydantic produces for `Optional[...]`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::Schema;
    ///
    /// let value = <Option<String>>::schema().to_value();
    ///
    /// assert_eq!(
    ///     value.to_string(),
    ///     r#"{"anyOf":[{"type":"string"},{"type":"null"}]}"#,
    /// );
    /// ```
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            JsonSchema::Boolean => json!({ "type": "boolean" }),
            JsonSchema::Integer {
                format,
                minimum,
                maximum,
            } => {
                let mut object = Map::new();
                object.insert("type".to_owned(), Value::from("integer"));
                if let Some(format) = format {
                    object.insert("format".to_owned(), Value::from(*format));
                }
                if let Some(minimum) = minimum.and_then(exact_integer) {
                    object.insert("minimum".to_owned(), minimum);
                }
                if let Some(maximum) = maximum.and_then(exact_integer) {
                    object.insert("maximum".to_owned(), maximum);
                }
                Value::Object(object)
            }
            JsonSchema::Number {
                format,
                minimum,
                maximum,
            } => {
                let mut object = Map::new();
                object.insert("type".to_owned(), Value::from("number"));
                if let Some(format) = format {
                    object.insert("format".to_owned(), Value::from(*format));
                }
                if let Some(minimum) = minimum.and_then(finite_number) {
                    object.insert("minimum".to_owned(), minimum);
                }
                if let Some(maximum) = maximum.and_then(finite_number) {
                    object.insert("maximum".to_owned(), maximum);
                }
                Value::Object(object)
            }
            JsonSchema::String => json!({ "type": "string" }),
            JsonSchema::Array { items } => json!({ "type": "array", "items": items.to_value() }),
            JsonSchema::Nullable(inner) => {
                // `Nullable` can be nested by building the variant directly,
                // bypassing `nullable`. Skip the extra layers so `null` is
                // listed once, as `nullable` would have produced.
                let mut inner = inner.as_ref();
                while let JsonSchema::Nullable(next) = inner {
                    inner = next;
                }
                json!({ "anyOf": [inner.to_value(), { "type": "null" }] })
            }
        }
    }
}

/// Writes an integer bound as an exact JSON number, or returns `None` when
/// `serde_json` cannot write it exactly (below `i64::MIN` or above
/// `u64::MAX`).
fn exact_integer(bound: i128) -> Option<Value> {
    Number::from_i128(bound).map(Value::Number)
}

/// Writes a float bound as a JSON number, or returns `None` when it is not
/// finite (JSON has no `NaN` or infinity).
fn finite_number(bound: f64) -> Option<Value> {
    Number::from_f64(bound).map(Value::Number)
}

/// A type that can describe itself as JSON Schema.
///
/// RastApi uses it to document the values a route reads and returns. The
/// function takes no `self`: the schema belongs to the type, not to one value
/// of it, so it can be asked for before any value exists, when the app is
/// built.
///
/// # Examples
///
/// Implementing it for your own type:
///
/// ```
/// use rastapi::{JsonSchema, Schema};
///
/// /// A user name, sent and received as a plain string.
/// struct Username(String);
///
/// impl Schema for Username {
///     fn schema() -> JsonSchema {
///         JsonSchema::String
///     }
/// }
///
/// assert_eq!(
///     <Vec<Username>>::schema().to_value().to_string(),
///     r#"{"type":"array","items":{"type":"string"}}"#,
/// );
/// ```
pub trait Schema {
    /// Returns the JSON Schema of this type.
    ///
    /// The schema matches the JSON form of every value of the type that has
    /// one. Some values have none: `serde_json` writes `NaN` and the
    /// infinities of `f32` and `f64` as `null`, which their schema does not
    /// accept.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::Schema;
    ///
    /// assert_eq!(u16::schema().to_value().to_string(), r#"{"type":"integer","minimum":0,"maximum":65535}"#);
    /// ```
    #[must_use]
    fn schema() -> JsonSchema;
}

impl Schema for bool {
    fn schema() -> JsonSchema {
        JsonSchema::Boolean
    }
}

/// Builds the schema of an integer type from its OpenAPI format and range.
///
/// JSON Schema validators treat `format` as an annotation, not a constraint,
/// so the range is always published as `minimum` and `maximum`; `format` is
/// added where OpenAPI defines one (`int32`, `int64`) for the tools that read
/// it.
const fn integer(format: Option<&'static str>, minimum: i128, maximum: i128) -> JsonSchema {
    JsonSchema::Integer {
        format,
        minimum: Some(minimum),
        maximum: Some(maximum),
    }
}

/// Builds the schema of a pointer-sized integer type, whose range depends on
/// the platform the program is compiled for.
///
/// `TryFrom` instead of `as` makes the conversion checked; a bound that does
/// not fit in `i128` (no platform today) would be omitted, which keeps the
/// schema truthful.
fn platform_integer<T: TryInto<i128>>(minimum: T, maximum: T) -> JsonSchema {
    JsonSchema::Integer {
        format: None,
        minimum: minimum.try_into().ok(),
        maximum: maximum.try_into().ok(),
    }
}

impl Schema for i8 {
    fn schema() -> JsonSchema {
        integer(None, i8::MIN.into(), i8::MAX.into())
    }
}

impl Schema for i16 {
    fn schema() -> JsonSchema {
        integer(None, i16::MIN.into(), i16::MAX.into())
    }
}

impl Schema for i32 {
    fn schema() -> JsonSchema {
        integer(Some("int32"), i32::MIN.into(), i32::MAX.into())
    }
}

impl Schema for i64 {
    fn schema() -> JsonSchema {
        integer(Some("int64"), i64::MIN.into(), i64::MAX.into())
    }
}

// The width of `isize` depends on the target, so its schema does too: it
// publishes the range of the platform the program is compiled for.
impl Schema for isize {
    fn schema() -> JsonSchema {
        platform_integer(isize::MIN, isize::MAX)
    }
}

impl Schema for u8 {
    fn schema() -> JsonSchema {
        integer(None, u8::MIN.into(), u8::MAX.into())
    }
}

impl Schema for u16 {
    fn schema() -> JsonSchema {
        integer(None, u16::MIN.into(), u16::MAX.into())
    }
}

impl Schema for u32 {
    fn schema() -> JsonSchema {
        integer(None, u32::MIN.into(), u32::MAX.into())
    }
}

// OpenAPI has no unsigned 64-bit format, so the range is only given as bounds.
// JSON tools that read numbers as `f64` (JavaScript among them) cannot hold
// the upper bound exactly; the schema still states it exactly.
impl Schema for u64 {
    fn schema() -> JsonSchema {
        integer(None, u64::MIN.into(), u64::MAX.into())
    }
}

// Like `isize`, the schema of `usize` depends on the platform.
impl Schema for usize {
    fn schema() -> JsonSchema {
        platform_integer(usize::MIN, usize::MAX)
    }
}

// Non-finite values (`NaN`, the infinities) are written as `null` by
// `serde_json`, which this schema does not accept; see `JsonSchema::Number`.
// The bounds are the finite range, widened to `f64` exactly.
impl Schema for f32 {
    fn schema() -> JsonSchema {
        JsonSchema::Number {
            format: Some("float"),
            minimum: Some(f64::from(f32::MIN)),
            maximum: Some(f64::from(f32::MAX)),
        }
    }
}

// Same note on non-finite values as for `f32`.
impl Schema for f64 {
    fn schema() -> JsonSchema {
        JsonSchema::Number {
            format: Some("double"),
            minimum: Some(f64::MIN),
            maximum: Some(f64::MAX),
        }
    }
}

impl Schema for String {
    fn schema() -> JsonSchema {
        JsonSchema::String
    }
}

impl<T: Schema> Schema for Option<T> {
    fn schema() -> JsonSchema {
        JsonSchema::nullable(T::schema())
    }
}

impl<T: Schema> Schema for Vec<T> {
    fn schema() -> JsonSchema {
        JsonSchema::Array {
            items: Box::new(T::schema()),
        }
    }
}
