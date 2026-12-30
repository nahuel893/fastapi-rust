//! How a Rust type describes itself as JSON Schema.
//!
//! [`Schema`] is implemented for `bool`; the integer types `i8`, `i16`,
//! `i32`, `i64`, `isize`, `u8`, `u16`, `u32`, `u64` and `usize`; the
//! floating point types `f32` and `f64`; `String`; and `Option<T>` and
//! `Vec<T>` for any `T` that implements it. It is not implemented for `i128`,
//! `u128`, `char` or `()`. `str`, `&T` and `Box<T>` have the schema of the
//! text or value they point to, and `serde_json::Value` the empty schema,
//! which accepts any JSON. Its result, a [`JsonSchema`], is a plain value:
//! building and rendering it does no I/O, so the OpenAPI document can be
//! assembled once at startup.

use serde_json::{Map, Number, Value, json};

use crate::constraints::{At, Constraints};
use crate::definitions::Definitions;
use crate::param::f32_range_error;
use crate::validation::ErrorDetail;

/// A JSON Schema fragment in the OpenAPI 3.1 dialect.
///
/// It is built by [`Schema::schema`] and rendered as JSON by
/// [`to_value`](JsonSchema::to_value). New kinds of schema may be added in
/// later steps, so a `match` on it outside this crate needs a wildcard arm.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::{JsonSchema, Schema};
    ///
    /// assert_eq!(String::schema(), JsonSchema::String);
    /// ```
    String,
    /// Text that is one of `values`; the schema of an enum without data that
    /// derives `Schema`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::JsonSchema;
    ///
    /// assert_eq!(
    ///     JsonSchema::string_enum(["red", "green"]).to_value().to_string(),
    ///     r#"{"type":"string","enum":["red","green"]}"#,
    /// );
    /// ```
    StringEnum {
        /// The accepted values, in the order they are published.
        values: Vec<String>,
    },
    /// A list whose elements all match `items`; the schema of `Vec<T>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::{JsonSchema, Schema};
    ///
    /// assert_eq!(
    ///     <Option<String>>::schema(),
    ///     JsonSchema::Nullable(Box::new(JsonSchema::String)),
    /// );
    /// ```
    Nullable(Box<JsonSchema>),
    /// An object with named properties, some of them required; the schema of
    /// a struct.
    ///
    /// It renders as `{"type":"object","properties":{..},"required":[..]}`,
    /// properties in declaration order; `required` is left out when no
    /// property is required.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, ObjectSchema, Schema};
    ///
    /// let schema = JsonSchema::Object(ObjectSchema::new().required("name", String::schema()));
    ///
    /// assert_eq!(
    ///     schema.to_value().to_string(),
    ///     r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}"#,
    /// );
    /// ```
    Object(ObjectSchema),
    /// A reference to a named schema of the OpenAPI document's
    /// `components.schemas`, by name.
    ///
    /// It renders as `{"$ref":"#/components/schemas/<name>"}`. Build it with
    /// [`JsonSchema::reference`]; the name is defined with
    /// [`Definitions::define`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::JsonSchema;
    ///
    /// assert_eq!(JsonSchema::reference("Item"), JsonSchema::Ref("Item".to_owned()));
    /// ```
    Ref(String),
    /// Any JSON value: the empty schema `{}`; the schema of
    /// [`serde_json::Value`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, Schema};
    ///
    /// assert_eq!(serde_json::Value::schema(), JsonSchema::Any);
    /// assert_eq!(JsonSchema::Any.to_value().to_string(), "{}");
    /// ```
    Any,
    /// The values of `schema` that also meet `constraints`. Build it with
    /// [`Constraints::apply`].
    ///
    /// It renders as `schema` with the constraints' keywords added
    /// (`minimum`, `exclusiveMinimum`, `maximum`, `exclusiveMaximum`,
    /// `minLength`, `maxLength`); where `schema` already has one of them,
    /// the tighter bound is kept.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, JsonSchema, Schema};
    ///
    /// let schema = Constraints::new().max_length(8).apply(String::schema());
    ///
    /// assert_eq!(schema, JsonSchema::Constrained {
    ///     schema: Box::new(JsonSchema::String),
    ///     constraints: Constraints::new().max_length(8),
    /// });
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"string","maxLength":8}"#);
    /// ```
    Constrained {
        /// The schema of the value, before the constraints.
        schema: Box<JsonSchema>,
        /// What the value must also meet.
        constraints: Constraints,
    },
}

impl JsonSchema {
    /// Text that is one of `values`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::JsonSchema;
    ///
    /// let schema = JsonSchema::string_enum(["red", "green"]);
    /// assert!(matches!(schema, JsonSchema::StringEnum { values } if values.len() == 2));
    /// ```
    #[must_use]
    pub fn string_enum<T: Into<String>>(values: impl IntoIterator<Item = T>) -> JsonSchema {
        JsonSchema::StringEnum {
            values: values.into_iter().map(Into::into).collect(),
        }
    }

    /// Wraps `inner` so that `null` is also accepted.
    ///
    /// The result is always a single `Nullable` layer: any `Nullable` layers
    /// already around `inner` are removed first. So `Option<Option<T>>`
    /// describes the same values as `Option<T>`: JSON has only one `null`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::JsonSchema;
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
    /// use fastapi_rust::Schema;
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
            JsonSchema::StringEnum { values } => json!({ "type": "string", "enum": values }),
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
            JsonSchema::Object(object) => object.to_value(),
            JsonSchema::Ref(name) => json!({ "$ref": format!("{COMPONENTS_PREFIX}{name}") }),
            JsonSchema::Any => Value::Object(Map::new()),
            JsonSchema::Constrained {
                schema,
                constraints,
            } => constraints.render(schema),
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
/// fastapi-rust uses it to document the values a route reads and returns. The
/// function takes no `self`: the schema belongs to the type, not to one value
/// of it, so it can be asked for before any value exists, when the app is
/// built.
///
/// # Examples
///
/// Implementing it for your own type:
///
/// ```
/// use fastapi_rust::{JsonSchema, Schema};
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
    /// use fastapi_rust::Schema;
    ///
    /// assert_eq!(u16::schema().to_value().to_string(), r#"{"type":"integer","minimum":0,"maximum":65535}"#);
    /// ```
    #[must_use]
    fn schema() -> JsonSchema;

    /// Registers the named schemas this type refers to. Default: none.
    ///
    /// A type documented by name defines its name here, with
    /// [`Definitions::define`], and returns [`JsonSchema::reference`] from
    /// [`schema`](Schema::schema). `Option<T>`, `Vec<T>`, `&T` and `Box<T>`
    /// forward to `T`.
    /// Ask for a type's schema with [`Definitions::schema_of`], which calls
    /// both.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Definitions, JsonSchema, ObjectSchema, Schema};
    ///
    /// /// `struct Point { x: i32, y: i32 }`
    /// struct Point;
    ///
    /// impl Schema for Point {
    ///     fn schema() -> JsonSchema {
    ///         JsonSchema::reference("Point")
    ///     }
    ///
    ///     fn definitions(definitions: &mut Definitions) {
    ///         definitions.define::<Self>("Point", |definitions| {
    ///             JsonSchema::Object(ObjectSchema::new()
    ///                 .required("x", definitions.schema_of::<i32>())
    ///                 .required("y", definitions.schema_of::<i32>()))
    ///         });
    ///     }
    /// }
    ///
    /// let mut definitions = Definitions::new();
    /// <Option<Point>>::definitions(&mut definitions);
    ///
    /// assert_eq!(definitions.finish().unwrap()[0].0, "Point");
    /// ```
    fn definitions(_definitions: &mut Definitions) {}

    /// True when serde reads a missing field of this type as a value, so a
    /// struct field of this type may be left out of a JSON object. Default:
    /// `false`.
    ///
    /// serde reads a missing field through a deserializer that answers only
    /// `deserialize_option`, with `None`, and fails with "missing field" for
    /// everything else. So `Option<T>` sets it, and `Box<T>` and `&T`, which
    /// read as `T`, forward `T`'s. Every other type of this crate leaves it
    /// `false`, `serde_json::Value` included: it reads through
    /// `deserialize_any`. A hand-written impl sets it only when the type's
    /// `Deserialize` reads `None` from `deserialize_option`.
    ///
    /// `#[derive(Schema)]` publishes a field as optional when its type sets
    /// it, or when the field has a serde default.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Schema;
    ///
    /// assert!(<Option<String>>::OPTIONAL);
    /// assert!(<Box<Option<u8>>>::OPTIONAL);
    /// assert!(!<Vec<Option<u8>>>::OPTIONAL);
    /// assert!(!String::OPTIONAL);
    /// ```
    const OPTIONAL: bool = false;

    /// Checks the constraints the type declares on `self`, located at `at`,
    /// pushing one error per violation to `errors`. Default: none.
    ///
    /// [`Json`](crate::Json) calls it on the body once it is read, with `at`
    /// the location `["body"]`. A struct that declares constraints checks
    /// each constrained field with [`Constraints::check`] and calls
    /// `validate` on the fields that hold other such types, passing
    /// `at.key(..)`; `Option<T>` and `Vec<T>` forward to `T`, a list item
    /// located at its index. The constraints checked are the ones
    /// [`definitions`](Schema::definitions) publishes, from one value of
    /// [`Constraints`] per field, so the two cannot drift apart. A derive
    /// macro can generate both from field attributes.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{At, Constraints, Definitions, ErrorDetail, JsonSchema, ObjectSchema, Schema};
    /// use serde_json::json;
    ///
    /// struct Item {
    ///     name: String,
    /// }
    ///
    /// impl Item {
    ///     /// `name` is 1 to 8 characters long: stated once, used twice.
    ///     fn name_rules() -> Constraints {
    ///         Constraints::new().min_length(1).max_length(8)
    ///     }
    /// }
    ///
    /// impl Schema for Item {
    ///     fn schema() -> JsonSchema {
    ///         JsonSchema::reference("Item")
    ///     }
    ///
    ///     fn definitions(definitions: &mut Definitions) {
    ///         definitions.define::<Self>("Item", |definitions| {
    ///             let name = Self::name_rules().apply(definitions.schema_of::<String>());
    ///             JsonSchema::Object(ObjectSchema::new().required("name", name))
    ///         });
    ///     }
    ///
    ///     fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
    ///         Self::name_rules().check(&self.name, at.key("name"), errors);
    ///     }
    /// }
    ///
    /// let items = vec![Item { name: "ok".to_owned() }, Item { name: String::new() }];
    /// let mut errors = Vec::new();
    /// let root = At::root();
    /// items.validate(root.key("body"), &mut errors);
    ///
    /// assert_eq!(errors.len(), 1);
    /// assert_eq!(errors[0].loc().to_value(), json!(["body", 1, "name"]));
    /// ```
    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        let _ = (at, errors);
    }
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

    // `serde` reads a number beyond the range, such as `1e39`, as an infinity.
    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        if let Some(error) = f32_range_error(*self) {
            errors.push(ErrorDetail::of_value(at.to_loc(), &error));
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
    const OPTIONAL: bool = true;

    fn schema() -> JsonSchema {
        JsonSchema::nullable(T::schema())
    }

    fn definitions(definitions: &mut Definitions) {
        T::definitions(definitions);
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        if let Some(value) = self {
            value.validate(at, errors);
        }
    }
}

// Each item is checked at its index. For an item type that declares no
// constraints the loop does nothing, and the compiler removes it.
impl<T: Schema> Schema for Vec<T> {
    fn schema() -> JsonSchema {
        JsonSchema::Array {
            items: Box::new(T::schema()),
        }
    }

    fn definitions(definitions: &mut Definitions) {
        T::definitions(definitions);
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        for (index, item) in self.iter().enumerate() {
            item.validate(at.index(index), errors);
        }
    }
}

/// Where a [`JsonSchema::Ref`] points: the named schemas of the OpenAPI
/// document.
pub(crate) const COMPONENTS_PREFIX: &str = "#/components/schemas/";

impl JsonSchema {
    /// A reference to the named schema `name` of `components.schemas`.
    ///
    /// The name must be defined, with [`Definitions::define`], by the type
    /// whose schema this is; a reference that nothing defines is reported as
    /// [`SchemaError::DanglingReference`](crate::SchemaError::DanglingReference).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::JsonSchema;
    ///
    /// assert_eq!(
    ///     JsonSchema::reference("Item").to_value().to_string(),
    ///     r##"{"$ref":"#/components/schemas/Item"}"##,
    /// );
    /// ```
    #[must_use]
    pub fn reference(name: &str) -> JsonSchema {
        JsonSchema::Ref(name.to_owned())
    }
}

/// The schema of a JSON object: named properties, in declaration order, each
/// required or optional. It is the payload of [`JsonSchema::Object`].
///
/// Declaring a property whose name is already declared replaces the earlier
/// declaration, in its original position: an object cannot have a key twice.
///
/// # Examples
///
/// The schema of `struct Item { name: String, price: f64, tags: Vec<String> }`
/// in which `tags` may be left out:
///
/// ```
/// use fastapi_rust::{JsonSchema, ObjectSchema, Schema};
///
/// let item = ObjectSchema::new()
///     .required("name", String::schema())
///     .required("price", f64::schema())
///     .optional("tags", <Vec<String>>::schema());
///
/// let value = JsonSchema::Object(item).to_value();
/// assert_eq!(value["required"], serde_json::json!(["name", "price"]));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectSchema {
    /// In declaration order; names are unique.
    properties: Vec<Property>,
}

/// One property of an [`ObjectSchema`].
#[derive(Debug, Clone, PartialEq)]
struct Property {
    name: String,
    schema: JsonSchema,
    required: bool,
}

impl ObjectSchema {
    /// An object schema with no properties.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, ObjectSchema};
    ///
    /// assert_eq!(
    ///     JsonSchema::Object(ObjectSchema::new()).to_value().to_string(),
    ///     r#"{"type":"object","properties":{}}"#,
    /// );
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the property `name`, which every value must have.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, ObjectSchema, Schema};
    ///
    /// let schema = JsonSchema::Object(ObjectSchema::new().required("id", u8::schema()));
    ///
    /// assert_eq!(schema.to_value()["required"][0], "id");
    /// ```
    #[must_use]
    pub fn required(self, name: &str, schema: JsonSchema) -> Self {
        self.property(name, schema, true)
    }

    /// Adds the property `name`, which a value may leave out.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{JsonSchema, ObjectSchema, Schema};
    ///
    /// let schema = JsonSchema::Object(ObjectSchema::new().optional("note", String::schema()));
    ///
    /// assert!(schema.to_value().get("required").is_none());
    /// ```
    #[must_use]
    pub fn optional(self, name: &str, schema: JsonSchema) -> Self {
        self.property(name, schema, false)
    }

    /// The schema of every property, in declaration order.
    pub(crate) fn schemas(&self) -> impl Iterator<Item = &JsonSchema> {
        self.properties.iter().map(|property| &property.schema)
    }

    /// Every property, in order: its name, its schema and whether it is
    /// required.
    pub(crate) fn properties(&self) -> impl Iterator<Item = (&str, &JsonSchema, bool)> {
        self.properties
            .iter()
            .map(|property| (property.name.as_str(), &property.schema, property.required))
    }

    /// Adds a property, or replaces the one already named `name` in place.
    fn property(mut self, name: &str, schema: JsonSchema, required: bool) -> Self {
        let property = Property {
            name: name.to_owned(),
            schema,
            required,
        };
        match self.properties.iter_mut().find(|p| p.name == name) {
            Some(existing) => *existing = property,
            None => self.properties.push(property),
        }
        self
    }

    fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("type".to_owned(), Value::from("object"));
        let properties: Map<String, Value> = self
            .properties
            .iter()
            .map(|property| (property.name.clone(), property.schema.to_value()))
            .collect();
        object.insert("properties".to_owned(), Value::Object(properties));
        let required: Vec<Value> = self
            .properties
            .iter()
            .filter(|property| property.required)
            .map(|property| Value::from(property.name.as_str()))
            .collect();
        if !required.is_empty() {
            object.insert("required".to_owned(), Value::Array(required));
        }
        Value::Object(object)
    }
}

// A `Value` can hold any JSON, so its schema accepts anything.
impl Schema for Value {
    fn schema() -> JsonSchema {
        JsonSchema::Any
    }
}

impl Schema for str {
    fn schema() -> JsonSchema {
        JsonSchema::String
    }
}

// A reference serializes as the value it points to.
impl<T: Schema + ?Sized> Schema for &T {
    const OPTIONAL: bool = T::OPTIONAL;

    fn schema() -> JsonSchema {
        T::schema()
    }

    fn definitions(definitions: &mut Definitions) {
        T::definitions(definitions);
    }
    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        T::validate(self, at, errors);
    }
}

// A box serializes as the value it owns. It is what lets a type hold a value
// of itself: `next: Option<Box<Node>>`.
impl<T: Schema + ?Sized> Schema for Box<T> {
    const OPTIONAL: bool = T::OPTIONAL;

    fn schema() -> JsonSchema {
        T::schema()
    }

    fn definitions(definitions: &mut Definitions) {
        T::definitions(definitions);
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        T::validate(self, at, errors);
    }
}
