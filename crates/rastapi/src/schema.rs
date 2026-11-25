//! How a Rust type describes itself as JSON Schema.
//!
//! [`Schema`] is implemented for the primitive types, `String`, `Option<T>`
//! and `Vec<T>`. Its result, a [`JsonSchema`], is a plain value: building and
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
    /// A number that may have a fractional part.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{JsonSchema, Schema};
    ///
    /// assert_eq!(f64::schema(), JsonSchema::Number { format: Some("double") });
    /// ```
    Number {
        /// The OpenAPI format, such as `"float"` or `"double"`.
        format: Option<&'static str>,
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
    /// A schema that already accepts `null` is returned unchanged, so
    /// `Option<Option<T>>` describes the same values as `Option<T>`: JSON has
    /// only one `null`.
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
        match inner {
            JsonSchema::Nullable(_) => inner,
            other => JsonSchema::Nullable(Box::new(other)),
        }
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
    /// let value = <Option<i32>>::schema().to_value();
    ///
    /// assert_eq!(
    ///     value.to_string(),
    ///     r#"{"anyOf":[{"type":"integer","format":"int32"},{"type":"null"}]}"#,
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
                if let Some(minimum) = minimum {
                    object.insert("minimum".to_owned(), integer_value(*minimum));
                }
                if let Some(maximum) = maximum {
                    object.insert("maximum".to_owned(), integer_value(*maximum));
                }
                Value::Object(object)
            }
            JsonSchema::Number { format } => {
                let mut object = Map::new();
                object.insert("type".to_owned(), Value::from("number"));
                if let Some(format) = format {
                    object.insert("format".to_owned(), Value::from(*format));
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

/// Renders an integer bound as a JSON number.
///
/// Every bound that fits in `i64` or `u64` (all the bounds this crate
/// produces) is written exactly. `serde_json` cannot write a larger integer,
/// so such a bound is written as the nearest floating point number rather than
/// dropped: a schema with a slightly rounded bound is closer to the truth than
/// one with no bound.
fn integer_value(bound: i128) -> Value {
    #[allow(
        clippy::cast_precision_loss,
        reason = "only reached for bounds no 64-bit integer can hold, where rounding is the documented behavior"
    )]
    Number::from_i128(bound).map_or_else(|| Value::from(bound as f64), Value::Number)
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
    /// Returns the JSON Schema that every value of this type matches.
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

/// Builds the schema of an integer type from its OpenAPI format and bounds.
///
/// `i32` and `i64` have a standard OpenAPI format, which already implies their
/// range. The other integer types have no format, so their range is written as
/// bounds instead, where JSON Schema can express it.
const fn integer(
    format: Option<&'static str>,
    minimum: Option<i128>,
    maximum: Option<i128>,
) -> JsonSchema {
    JsonSchema::Integer {
        format,
        minimum,
        maximum,
    }
}

impl Schema for i8 {
    fn schema() -> JsonSchema {
        integer(None, Some(-128), Some(127))
    }
}

impl Schema for i16 {
    fn schema() -> JsonSchema {
        integer(None, Some(-32_768), Some(32_767))
    }
}

impl Schema for i32 {
    fn schema() -> JsonSchema {
        integer(Some("int32"), None, None)
    }
}

impl Schema for i64 {
    fn schema() -> JsonSchema {
        integer(Some("int64"), None, None)
    }
}

// The width of `isize` depends on the target, so neither a format nor bounds
// would be true everywhere.
impl Schema for isize {
    fn schema() -> JsonSchema {
        integer(None, None, None)
    }
}

impl Schema for u8 {
    fn schema() -> JsonSchema {
        integer(None, Some(0), Some(255))
    }
}

impl Schema for u16 {
    fn schema() -> JsonSchema {
        integer(None, Some(0), Some(65_535))
    }
}

impl Schema for u32 {
    fn schema() -> JsonSchema {
        integer(None, Some(0), Some(4_294_967_295))
    }
}

// OpenAPI has no unsigned 64-bit format, and the upper bound is above what
// many JSON tools can represent exactly, so only the lower bound is written.
impl Schema for u64 {
    fn schema() -> JsonSchema {
        integer(None, Some(0), None)
    }
}

// Same as `u64`; the width of `usize` also depends on the target.
impl Schema for usize {
    fn schema() -> JsonSchema {
        integer(None, Some(0), None)
    }
}

impl Schema for f32 {
    fn schema() -> JsonSchema {
        JsonSchema::Number {
            format: Some("float"),
        }
    }
}

impl Schema for f64 {
    fn schema() -> JsonSchema {
        JsonSchema::Number {
            format: Some("double"),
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
