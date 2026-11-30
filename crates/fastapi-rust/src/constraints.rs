//! Value constraints: FastAPI's `gt`, `ge`, `lt`, `le`, `min_length` and
//! `max_length`.
//!
//! A [`Constraints`] value is the one place a bound is stated. Both of its
//! jobs are derived from it:
//!
//! - [`Constraints::apply`] publishes it, as the JSON Schema keywords
//!   `exclusiveMinimum`, `minimum`, `exclusiveMaximum`, `maximum`,
//!   `minLength` and `maxLength`, next to the keywords of the value's type;
//! - [`Constraints::check`] (and the parameter extractors, through
//!   [`Field`](crate::Field)) enforces it, with Pydantic's error types,
//!   messages and `ctx`.
//!
//! Checking is critical algorithm C4 of the design (every violated
//! constraint is reported, exactly once, and an accepted value satisfies
//! them all) and the agreement of the check with the published keywords is
//! C5. Their Lean model is `proofs/FastapiRustProofs/Constraints.lean`:
//! [`Constraints::violations`] follows `violations` there,
//! [`Constraints::keywords`] follows `keywords`, `publish` follows `merge`,
//! and the check made when the app is built ([`Constraints::problem`])
//! follows `satisfiable`.
//!
//! # Examples
//!
//! ```
//! use fastapi_rust::{At, Constraints, Schema};
//!
//! let price = Constraints::new().gt(0).le(1000);
//!
//! // Published:
//! assert_eq!(
//!     price.apply(u32::schema()).to_value().to_string(),
//!     r#"{"type":"integer","minimum":0,"maximum":1000,"exclusiveMinimum":0}"#,
//! );
//!
//! // Enforced:
//! let mut errors = Vec::new();
//! price.check(&0_u32, At::root().key("price"), &mut errors);
//! assert_eq!(errors[0].kind(), "greater_than");
//! ```

use std::cmp::Ordering;
use std::fmt;

use serde_json::{Map, Number, Value};

use crate::schema::JsonSchema;
use crate::validation::{ErrorDetail, Loc};

/// A numeric bound: an integer or a floating point number, as written.
///
/// Built with `From` from any integer type of up to 64 bits, `f32` or `f64`,
/// so `ge(1)` and `gt(0.5)` both work. An integer bound is published as an
/// integer (`"minimum": 1`) and a float bound as a float.
///
/// # Examples
///
/// ```
/// use fastapi_rust::Bound;
///
/// assert_eq!(Bound::from(1_u8), Bound::from(1_i64));
/// assert_ne!(Bound::from(1), Bound::from(1.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bound(Num);

/// A number compared exactly: an integer is never rounded to compare it
/// with a float.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    Int(i128),
    Float(f64),
}

macro_rules! bound_from_integer {
    ($($ty:ty),*) => {
        $(
            impl From<$ty> for Bound {
                fn from(value: $ty) -> Self {
                    Bound(Num::Int(i128::from(value)))
                }
            }
        )*
    };
}

bound_from_integer!(i8, i16, i32, i64, u8, u16, u32, u64);

impl From<isize> for Bound {
    fn from(value: isize) -> Self {
        // `isize` fits in `i128` on every platform Rust supports.
        Bound(Num::Int(i128::try_from(value).unwrap_or(i128::MAX)))
    }
}

impl From<usize> for Bound {
    fn from(value: usize) -> Self {
        // `usize` fits in `i128` on every platform Rust supports.
        Bound(Num::Int(i128::try_from(value).unwrap_or(i128::MAX)))
    }
}

impl From<f32> for Bound {
    fn from(value: f32) -> Self {
        Bound(Num::Float(f64::from(value)))
    }
}

impl From<f64> for Bound {
    fn from(value: f64) -> Self {
        Bound(Num::Float(value))
    }
}

/// `2^127` as an `f64`, exactly: the first float above every `i128`.
const TWO_POW_127: f64 = 170_141_183_460_469_231_731_687_303_715_884_105_728.0;

/// Compares two numbers exactly. `None` only when one is NaN.
fn compare(a: Num, b: Num) -> Option<Ordering> {
    match (a, b) {
        (Num::Int(a), Num::Int(b)) => Some(a.cmp(&b)),
        (Num::Float(a), Num::Float(b)) => a.partial_cmp(&b),
        (Num::Int(a), Num::Float(b)) => compare_int_float(a, b),
        (Num::Float(a), Num::Int(b)) => compare_int_float(b, a).map(Ordering::reverse),
    }
}

/// Compares an integer with a float without rounding either.
fn compare_int_float(int: i128, float: f64) -> Option<Ordering> {
    if float.is_nan() {
        return None;
    }
    if float >= TWO_POW_127 {
        return Some(Ordering::Less);
    }
    if float < -TWO_POW_127 {
        return Some(Ordering::Greater);
    }
    let whole = float.trunc();
    // `whole` is a whole number within `i128`'s range: the cast is exact.
    #[allow(clippy::cast_possible_truncation)]
    let whole_int = whole as i128;
    // `float` lies strictly between `whole - 1` and `whole + 1`, so an
    // integer other than `whole` compares with it as with `whole`.
    Some(match int.cmp(&whole_int) {
        Ordering::Equal => whole.partial_cmp(&float).unwrap_or(Ordering::Equal),
        other => other,
    })
}

impl Num {
    /// The number as JSON. A non-finite float has no JSON form: `null`.
    fn to_json(self) -> Value {
        match self {
            Num::Int(value) => Number::from_i128(value)
                .map_or_else(|| Value::from(value.to_string()), Value::Number),
            Num::Float(value) => Number::from_f64(value).map_or(Value::Null, Value::Number),
        }
    }

    /// The number as a float, as Pydantic reports the bound of a float
    /// value. Rounds integers beyond 2^53.
    #[allow(clippy::cast_precision_loss)]
    fn to_float(self) -> f64 {
        match self {
            Num::Int(value) => value as f64,
            Num::Float(value) => value,
        }
    }

    /// The number read from JSON, exactly.
    fn from_json(number: &Number) -> Option<Num> {
        if let Some(value) = number.as_i64() {
            return Some(Num::Int(i128::from(value)));
        }
        if let Some(value) = number.as_u64() {
            return Some(Num::Int(i128::from(value)));
        }
        number.as_f64().map(Num::Float)
    }
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Num::Int(value) => write!(f, "{value}"),
            Num::Float(value) => write!(f, "{value}"),
        }
    }
}

/// What the constraints read of a value: its number, its text, or nothing.
///
/// Returned by [`Constrainable::measure`]. A numeric constraint only reads a
/// number and a length constraint only text, as JSON Schema's keywords do;
/// [`Absent`](Measure::Absent), the measure of `None`, satisfies every
/// constraint.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Constrainable, Measure};
///
/// assert_eq!(7_u8.measure(), Measure::Integer(7));
/// assert_eq!("añb".measure(), Measure::Text("añb"));
/// assert_eq!(None::<u8>.measure(), Measure::Absent);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measure<'a> {
    /// A whole number.
    Integer(i128),
    /// A floating point number. A NaN violates every numeric constraint.
    Float(f64),
    /// Text, whose length is its number of Unicode code points.
    Text(&'a str),
    /// No value: an absent optional value.
    Absent,
}

impl Measure<'_> {
    /// The measured value as JSON, the `input` of an error when no better
    /// one is known.
    fn to_input(self) -> Value {
        match self {
            Measure::Integer(value) => Num::Int(value).to_json(),
            Measure::Float(value) => Num::Float(value).to_json(),
            Measure::Text(text) => Value::from(text),
            Measure::Absent => Value::Null,
        }
    }

    /// The number, if the value is one.
    fn number(self) -> Option<Num> {
        match self {
            Measure::Integer(value) => Some(Num::Int(value)),
            Measure::Float(value) => Some(Num::Float(value)),
            Measure::Text(_) | Measure::Absent => None,
        }
    }

    /// What the constraints read of a JSON value.
    fn of_json(value: &Value) -> Measure<'_> {
        match value {
            Value::Number(number) => match Num::from_json(number) {
                Some(Num::Int(value)) => Measure::Integer(value),
                Some(Num::Float(value)) => Measure::Float(value),
                None => Measure::Absent,
            },
            Value::String(text) => Measure::Text(text),
            Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => Measure::Absent,
        }
    }
}

/// A value that constraints can be checked against.
///
/// Implemented for the integer types of up to 64 bits, `f32`, `f64`,
/// `String`, `str`, references to them and `Option` of them (`None` is
/// [`Measure::Absent`], which no constraint rejects). A parameter type that
/// should take constraints with [`Field`](crate::Field)'s builders
/// implements it, measuring itself as the JSON its schema describes.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Constrainable, Measure};
///
/// /// A user name, sent and documented as a string.
/// struct Username(String);
///
/// impl Constrainable for Username {
///     fn measure(&self) -> Measure<'_> {
///         Measure::Text(&self.0)
///     }
/// }
///
/// assert_eq!(Username("ada".to_owned()).measure(), Measure::Text("ada"));
/// ```
pub trait Constrainable {
    /// What the constraints read of this value.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constrainable, Measure};
    ///
    /// assert_eq!(2.5_f64.measure(), Measure::Float(2.5));
    /// ```
    fn measure(&self) -> Measure<'_>;
}

macro_rules! constrainable_integer {
    ($($ty:ty),*) => {
        $(
            impl Constrainable for $ty {
                fn measure(&self) -> Measure<'_> {
                    Measure::Integer(i128::from(*self))
                }
            }
        )*
    };
}

constrainable_integer!(i8, i16, i32, i64, u8, u16, u32, u64);

impl Constrainable for isize {
    fn measure(&self) -> Measure<'_> {
        // `isize` fits in `i128` on every platform Rust supports.
        Measure::Integer(i128::try_from(*self).unwrap_or(i128::MAX))
    }
}

impl Constrainable for usize {
    fn measure(&self) -> Measure<'_> {
        // `usize` fits in `i128` on every platform Rust supports.
        Measure::Integer(i128::try_from(*self).unwrap_or(i128::MAX))
    }
}

impl Constrainable for f32 {
    fn measure(&self) -> Measure<'_> {
        Measure::Float(f64::from(*self))
    }
}

impl Constrainable for f64 {
    fn measure(&self) -> Measure<'_> {
        Measure::Float(*self)
    }
}

impl Constrainable for str {
    fn measure(&self) -> Measure<'_> {
        Measure::Text(self)
    }
}

impl Constrainable for String {
    fn measure(&self) -> Measure<'_> {
        Measure::Text(self)
    }
}

impl<T: Constrainable + ?Sized> Constrainable for &T {
    fn measure(&self) -> Measure<'_> {
        T::measure(self)
    }
}

impl<T: Constrainable> Constrainable for Option<T> {
    fn measure(&self) -> Measure<'_> {
        self.as_ref().map_or(Measure::Absent, T::measure)
    }
}

/// One constraint, in the order violations are reported: Pydantic's order
/// (`le`, `lt`, `ge`, `gt`), then the lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Le,
    Lt,
    Ge,
    Gt,
    MinLength,
    MaxLength,
}

impl Kind {
    /// Every kind, in report order.
    const ORDER: [Kind; 6] = [
        Kind::Le,
        Kind::Lt,
        Kind::Ge,
        Kind::Gt,
        Kind::MinLength,
        Kind::MaxLength,
    ];

    /// The name of the builder method, and of the `ctx` key.
    fn name(self) -> &'static str {
        match self {
            Kind::Le => "le",
            Kind::Lt => "lt",
            Kind::Ge => "ge",
            Kind::Gt => "gt",
            Kind::MinLength => "min_length",
            Kind::MaxLength => "max_length",
        }
    }

    /// The error `type` Pydantic reports when it is violated.
    fn error_type(self) -> &'static str {
        match self {
            Kind::Le => "less_than_equal",
            Kind::Lt => "less_than",
            Kind::Ge => "greater_than_equal",
            Kind::Gt => "greater_than",
            Kind::MinLength => "string_too_short",
            Kind::MaxLength => "string_too_long",
        }
    }

    /// The words of Pydantic's message before the bound or the length.
    fn relation(self) -> &'static str {
        match self {
            Kind::Le => "less than or equal to",
            Kind::Lt => "less than",
            Kind::Ge => "greater than or equal to",
            Kind::Gt => "greater than",
            Kind::MinLength => "at least",
            Kind::MaxLength => "at most",
        }
    }

    fn is_numeric(self) -> bool {
        matches!(self, Kind::Le | Kind::Lt | Kind::Ge | Kind::Gt)
    }
}

/// A set of value constraints: FastAPI's `gt`, `ge`, `lt`, `le`,
/// `min_length` and `max_length`.
///
/// It is the single source of truth for a field: [`apply`](Self::apply)
/// publishes it in the field's schema and [`check`](Self::check) enforces
/// it, so the documentation and the behavior cannot disagree (critical
/// algorithm C5). Setting the same constraint twice keeps the last bound.
///
/// - Numeric constraints apply to integers and floats. An integer value
///   takes only integer bounds, as in Pydantic. A float bound must be
///   finite.
/// - Length constraints apply to text, counted in Unicode code points as
///   JSON Schema and Python count them, not in bytes.
///
/// A set that does not fit the value's type, or that no value of the type
/// satisfies (`gt(5).lt(3)`, `ge(300)` on a `u8`), is refused when the app
/// is built: [`ConstraintError`].
///
/// Query, header and cookie parameters take constraints with the builders
/// of [`Field`](crate::Field); a JSON body type states them in its
/// [`Schema`](crate::Schema) implementation, publishing them with `apply`
/// in [`Schema::definitions`](crate::Schema::definitions) and checking them
/// with `check` in [`Schema::validate`](crate::Schema::validate).
///
/// # Examples
///
/// ```
/// use fastapi_rust::{At, Constraints, Schema};
///
/// let name = Constraints::new().min_length(1).max_length(8);
///
/// assert_eq!(
///     name.apply(String::schema()).to_value().to_string(),
///     r#"{"type":"string","minLength":1,"maxLength":8}"#,
/// );
///
/// let mut errors = Vec::new();
/// name.check("", At::root().key("name"), &mut errors);
/// assert_eq!(
///     errors[0].to_value().to_string(),
///     r#"{"type":"string_too_short","loc":["name"],"msg":"String should have at least 1 character","input":"","ctx":{"min_length":1}}"#,
/// );
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Constraints {
    gt: Option<Bound>,
    ge: Option<Bound>,
    lt: Option<Bound>,
    le: Option<Bound>,
    min_length: Option<usize>,
    max_length: Option<usize>,
}

impl Constraints {
    /// No constraint.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Constraints;
    ///
    /// assert!(Constraints::new().is_empty());
    /// ```
    #[must_use]
    pub const fn new() -> Self {
        Self {
            gt: None,
            ge: None,
            lt: None,
            le: None,
            min_length: None,
            max_length: None,
        }
    }

    /// True when no constraint is set.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::Constraints;
    ///
    /// assert!(!Constraints::new().gt(0).is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::new()
    }

    /// The value must be greater than `bound`; published as
    /// `exclusiveMinimum`, reported as `greater_than`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, JsonSchema};
    ///
    /// let schema = Constraints::new().gt(0).apply(JsonSchema::Integer { format: None, minimum: None, maximum: None });
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"integer","exclusiveMinimum":0}"#);
    /// ```
    #[must_use]
    pub fn gt(mut self, bound: impl Into<Bound>) -> Self {
        self.gt = Some(bound.into());
        self
    }

    /// The value must be greater than or equal to `bound`; published as
    /// `minimum`, reported as `greater_than_equal`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, JsonSchema};
    ///
    /// let schema = Constraints::new().ge(1).apply(JsonSchema::Integer { format: None, minimum: None, maximum: None });
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"integer","minimum":1}"#);
    /// ```
    #[must_use]
    pub fn ge(mut self, bound: impl Into<Bound>) -> Self {
        self.ge = Some(bound.into());
        self
    }

    /// The value must be less than `bound`; published as
    /// `exclusiveMaximum`, reported as `less_than`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Schema};
    ///
    /// let schema = Constraints::new().lt(2.5).apply(f32::schema());
    /// assert_eq!(schema.to_value()["exclusiveMaximum"], 2.5);
    /// ```
    #[must_use]
    pub fn lt(mut self, bound: impl Into<Bound>) -> Self {
        self.lt = Some(bound.into());
        self
    }

    /// The value must be less than or equal to `bound`; published as
    /// `maximum`, reported as `less_than_equal`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Schema};
    ///
    /// let schema = Constraints::new().le(100).apply(u32::schema());
    /// assert_eq!(schema.to_value()["maximum"], 100);
    /// ```
    #[must_use]
    pub fn le(mut self, bound: impl Into<Bound>) -> Self {
        self.le = Some(bound.into());
        self
    }

    /// The text must have at least `length` code points; published as
    /// `minLength`, reported as `string_too_short`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Schema};
    ///
    /// let schema = Constraints::new().min_length(3).apply(String::schema());
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"string","minLength":3}"#);
    /// ```
    #[must_use]
    pub const fn min_length(mut self, length: usize) -> Self {
        self.min_length = Some(length);
        self
    }

    /// The text must have at most `length` code points; published as
    /// `maxLength`, reported as `string_too_long`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Schema};
    ///
    /// let schema = Constraints::new().max_length(5).apply(String::schema());
    /// assert_eq!(schema.to_value().to_string(), r#"{"type":"string","maxLength":5}"#);
    /// ```
    #[must_use]
    pub const fn max_length(mut self, length: usize) -> Self {
        self.max_length = Some(length);
        self
    }

    /// The schema of a value of `schema` that also meets these constraints.
    ///
    /// The constraints go inside a nullable schema (the `Option` of a
    /// constrained type is constrained when present). Without constraints,
    /// `schema` is returned as it is. Rendered, each constraint becomes its
    /// JSON Schema keyword next to the type's own; where the type already
    /// has the keyword (the `minimum` and `maximum` of an integer type), the
    /// tighter bound is published, since a value must meet both.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Constraints, Schema};
    ///
    /// let limit = Constraints::new().ge(1).le(1000);
    ///
    /// assert_eq!(
    ///     limit.apply(u8::schema()).to_value().to_string(),
    ///     r#"{"type":"integer","minimum":1,"maximum":255}"#,
    /// );
    /// assert_eq!(
    ///     limit.apply(<Option<u8>>::schema()).to_value().to_string(),
    ///     r#"{"anyOf":[{"type":"integer","minimum":1,"maximum":255},{"type":"null"}]}"#,
    /// );
    /// ```
    #[must_use]
    pub fn apply(self, schema: JsonSchema) -> JsonSchema {
        if self.is_empty() {
            return schema;
        }
        match schema {
            JsonSchema::Nullable(inner) => JsonSchema::nullable(self.apply(*inner)),
            schema => JsonSchema::Constrained {
                schema: Box::new(schema),
                constraints: self,
            },
        }
    }

    /// Checks `value`, located at `at`, and pushes one error per violated
    /// constraint to `errors`, in the order `le`, `lt`, `ge`, `gt`,
    /// `min_length`, `max_length`. Nothing is pushed, and nothing is
    /// allocated, when every constraint holds.
    ///
    /// The `input` of an error is `value` as JSON; [`Json`](crate::Json)
    /// replaces it with the value exactly as the request sent it.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{At, Constraints};
    ///
    /// let mut errors = Vec::new();
    /// let root = At::root();
    /// let items = root.key("items");
    /// Constraints::new().le(10).check(&11_u8, items.index(2), &mut errors);
    ///
    /// assert_eq!(
    ///     errors[0].to_value().to_string(),
    ///     r#"{"type":"less_than_equal","loc":["items",2],"msg":"Input should be less than or equal to 10","input":11,"ctx":{"le":10}}"#,
    /// );
    /// ```
    pub fn check<V: Constrainable + ?Sized>(
        &self,
        value: &V,
        at: At<'_>,
        errors: &mut Vec<ErrorDetail>,
    ) {
        let measure = value.measure();
        for kind in self.violations(measure) {
            errors.push(self.detail(kind, measure, at.to_loc(), measure.to_input()));
        }
    }

    /// Checks the value of a parameter read from `text`, pushing one error
    /// per violated constraint, located at `loc()` and with `text` as
    /// `input`. True when nothing was pushed.
    pub(crate) fn check_text(
        &self,
        measure: Measure<'_>,
        text: &str,
        loc: &impl Fn() -> Loc,
        errors: &mut Vec<ErrorDetail>,
    ) -> bool {
        let mut accepted = true;
        for kind in self.violations(measure) {
            errors.push(self.detail(kind, measure, loc(), Value::from(text)));
            accepted = false;
        }
        accepted
    }

    /// The constraints `measure` violates, each once, in report order.
    ///
    /// A numeric constraint is violated only by a number and a length
    /// constraint only by text: JSON Schema's numeric keywords ignore
    /// strings and its length keywords ignore numbers. Lean: `violations`.
    fn violations(&self, measure: Measure<'_>) -> impl Iterator<Item = Kind> + use<'_> {
        let length = match measure {
            Measure::Text(text) if self.min_length.is_some() || self.max_length.is_some() => {
                Some(text.chars().count())
            }
            _ => None,
        };
        let number = measure.number();
        Kind::ORDER
            .into_iter()
            .filter(move |&kind| self.violates(kind, number, length))
    }

    /// True when the constraint `kind` is set and the value, with `number`
    /// or `length`, does not meet it.
    fn violates(&self, kind: Kind, number: Option<Num>, length: Option<usize>) -> bool {
        // `holds` is what the comparison of the value with the bound must
        // be. An unordered comparison (a NaN value) meets no bound.
        let breaks = |bound: Option<Bound>, holds: fn(Ordering) -> bool| match (bound, number) {
            (Some(Bound(bound)), Some(value)) => !compare(value, bound).is_some_and(holds),
            _ => false,
        };
        match kind {
            Kind::Le => breaks(self.le, Ordering::is_le),
            Kind::Lt => breaks(self.lt, Ordering::is_lt),
            Kind::Ge => breaks(self.ge, Ordering::is_ge),
            Kind::Gt => breaks(self.gt, Ordering::is_gt),
            Kind::MinLength => self
                .min_length
                .zip(length)
                .is_some_and(|(min, length)| length < min),
            Kind::MaxLength => self
                .max_length
                .zip(length)
                .is_some_and(|(max, length)| length > max),
        }
    }

    /// The bound of a numeric `kind`, if set.
    fn bound(&self, kind: Kind) -> Option<Num> {
        let bound = match kind {
            Kind::Le => self.le,
            Kind::Lt => self.lt,
            Kind::Ge => self.ge,
            Kind::Gt => self.gt,
            Kind::MinLength | Kind::MaxLength => None,
        };
        bound.map(|Bound(bound)| bound)
    }

    /// The length of a length `kind`, if set.
    fn length(&self, kind: Kind) -> Option<usize> {
        match kind {
            Kind::MinLength => self.min_length,
            Kind::MaxLength => self.max_length,
            Kind::Le | Kind::Lt | Kind::Ge | Kind::Gt => None,
        }
    }

    /// The error for the violated constraint `kind`, in Pydantic's words.
    ///
    /// The bound of a float value is reported as a float (`{"gt": 5.0}`),
    /// as Pydantic converts it; the message writes it as Rust writes the
    /// float (`5`), as Pydantic's Rust core does.
    fn detail(&self, kind: Kind, measure: Measure<'_>, loc: Loc, input: Value) -> ErrorDetail {
        let relation = kind.relation();
        let (msg, ctx_value) = if let Some(bound) = self.bound(kind) {
            let bound = match measure {
                Measure::Float(_) => Num::Float(bound.to_float()),
                _ => bound,
            };
            (
                format!("Input should be {relation} {bound}"),
                bound.to_json(),
            )
        } else {
            let length = self.length(kind).unwrap_or_default();
            let plural = if length == 1 { "" } else { "s" };
            (
                format!("String should have {relation} {length} character{plural}"),
                Value::from(length),
            )
        };
        let mut ctx = Map::new();
        ctx.insert(kind.name().to_owned(), ctx_value);
        ErrorDetail::new(kind.error_type(), loc, msg, input).with_ctx(ctx)
    }

    /// The JSON Schema keywords of these constraints, in publishing order:
    /// `minimum`, `exclusiveMinimum`, `maximum`, `exclusiveMaximum`,
    /// `minLength`, `maxLength`. Lean: `keywords`.
    fn keywords(&self) -> impl Iterator<Item = Keyword> + use<> {
        let number = |bound: Option<Bound>| bound.map(|Bound(bound)| bound);
        [
            number(self.ge).map(Keyword::Minimum),
            number(self.gt).map(Keyword::ExclusiveMinimum),
            number(self.le).map(Keyword::Maximum),
            number(self.lt).map(Keyword::ExclusiveMaximum),
            self.min_length.map(Keyword::MinLength),
            self.max_length.map(Keyword::MaxLength),
        ]
        .into_iter()
        .flatten()
    }

    /// Renders `inner`, the schema of the value before the constraints,
    /// with the constraints' keywords added.
    pub(crate) fn render(&self, inner: &JsonSchema) -> Value {
        let mut value = inner.to_value();
        if let Value::Object(object) = &mut value {
            for keyword in self.keywords() {
                publish(object, keyword);
            }
        }
        value
    }

    /// The constraints that are set, as `gt(5), lt(3)`.
    fn describe(&self) -> String {
        let numeric = [Kind::Gt, Kind::Ge, Kind::Lt, Kind::Le]
            .into_iter()
            .filter_map(|kind| {
                self.bound(kind)
                    .map(|bound| format!("{}({bound})", kind.name()))
            });
        let lengths = [Kind::MinLength, Kind::MaxLength]
            .into_iter()
            .filter_map(|kind| {
                self.length(kind)
                    .map(|length| format!("{}({length})", kind.name()))
            });
        numeric.chain(lengths).collect::<Vec<_>>().join(", ")
    }

    /// Why these constraints cannot be published on `schema`, the schema of
    /// the value before them, if they cannot. Run when the app is built.
    pub(crate) fn problem(&self, schema: &JsonSchema) -> Option<ConstraintError> {
        let base = base_of(schema);
        for kind in Kind::ORDER {
            if let Some(Num::Float(bound)) = self.bound(kind) {
                if !bound.is_finite() {
                    return Some(ConstraintError::NotFinite {
                        constraint: kind.name(),
                    });
                }
            }
        }
        let numeric = matches!(base, JsonSchema::Integer { .. } | JsonSchema::Number { .. });
        let text = matches!(base, JsonSchema::String);
        for kind in Kind::ORDER {
            let set = self.bound(kind).is_some() || self.length(kind).is_some();
            let fits = if kind.is_numeric() { numeric } else { text };
            if set && !fits {
                return Some(ConstraintError::NotApplicable {
                    constraint: kind.name(),
                    schema: schema_kind(base),
                });
            }
        }
        let satisfiable = match base {
            JsonSchema::Integer {
                minimum, maximum, ..
            } => {
                if let Some(kind) = Kind::ORDER
                    .into_iter()
                    .find(|&kind| matches!(self.bound(kind), Some(Num::Float(_))))
                {
                    return Some(ConstraintError::NotInteger {
                        constraint: kind.name(),
                    });
                }
                self.integer_satisfiable(*minimum, *maximum)
            }
            JsonSchema::Number {
                minimum, maximum, ..
            } => self.number_satisfiable(*minimum, *maximum),
            _ => self.length_satisfiable(),
        };
        (!satisfiable).then(|| ConstraintError::Unsatisfiable {
            constraints: self.describe(),
        })
    }

    /// True when some integer in `minimum..=maximum` meets every bound.
    /// The bounds are integers. Lean: `satisfiable`.
    fn integer_satisfiable(&self, minimum: Option<i128>, maximum: Option<i128>) -> bool {
        let int = |bound: Option<Bound>| match bound {
            Some(Bound(Num::Int(value))) => Some(value),
            _ => None,
        };
        let lowest = [
            minimum,
            int(self.ge),
            int(self.gt).map(|gt| gt.saturating_add(1)),
        ]
        .into_iter()
        .flatten()
        .max();
        let highest = [
            maximum,
            int(self.le),
            int(self.lt).map(|lt| lt.saturating_sub(1)),
        ]
        .into_iter()
        .flatten()
        .min();
        lowest.zip(highest).is_none_or(|(low, high)| low <= high)
    }

    /// True when the interval the bounds leave between `minimum` and
    /// `maximum` is not empty. Two adjacent floats with exclusive bounds
    /// leave a non-empty interval with no float in it: that is not
    /// detected.
    fn number_satisfiable(&self, minimum: Option<f64>, maximum: Option<f64>) -> bool {
        // (bound, exclusive)
        let lower = [
            minimum.map(|value| (Num::Float(value), false)),
            self.ge.map(|Bound(bound)| (bound, false)),
            self.gt.map(|Bound(bound)| (bound, true)),
        ];
        let upper = [
            maximum.map(|value| (Num::Float(value), false)),
            self.le.map(|Bound(bound)| (bound, false)),
            self.lt.map(|Bound(bound)| (bound, true)),
        ];
        lower.into_iter().flatten().all(|(low, low_exclusive)| {
            upper
                .into_iter()
                .flatten()
                .all(|(high, high_exclusive)| match compare(low, high) {
                    Some(Ordering::Less) => true,
                    Some(Ordering::Equal) => !low_exclusive && !high_exclusive,
                    Some(Ordering::Greater) | None => false,
                })
        })
    }

    /// True when some length meets both length constraints.
    fn length_satisfiable(&self) -> bool {
        self.min_length
            .zip(self.max_length)
            .is_none_or(|(min, max)| min <= max)
    }

    /// The constraint a default violates, if any.
    fn default_problem(&self, default: &Value) -> Option<ConstraintError> {
        self.violations(Measure::of_json(default))
            .next()
            .map(|kind| ConstraintError::DefaultViolates {
                constraint: kind.name(),
            })
    }
}

/// A JSON Schema keyword a constraint publishes. Lean: `Keyword`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Keyword {
    Minimum(Num),
    ExclusiveMinimum(Num),
    Maximum(Num),
    ExclusiveMaximum(Num),
    MinLength(usize),
    MaxLength(usize),
}

impl Keyword {
    fn name(self) -> &'static str {
        match self {
            Keyword::Minimum(_) => "minimum",
            Keyword::ExclusiveMinimum(_) => "exclusiveMinimum",
            Keyword::Maximum(_) => "maximum",
            Keyword::ExclusiveMaximum(_) => "exclusiveMaximum",
            Keyword::MinLength(_) => "minLength",
            Keyword::MaxLength(_) => "maxLength",
        }
    }

    fn to_json(self) -> Value {
        match self {
            Keyword::Minimum(bound)
            | Keyword::ExclusiveMinimum(bound)
            | Keyword::Maximum(bound)
            | Keyword::ExclusiveMaximum(bound) => bound.to_json(),
            Keyword::MinLength(length) | Keyword::MaxLength(length) => Value::from(length),
        }
    }

    /// True when this keyword is at least as strict as `existing`, a value
    /// of the same keyword: the larger lower bound, the smaller upper one.
    fn tighter_than(self, existing: &Value) -> bool {
        let Value::Number(existing) = existing else {
            return true;
        };
        let (ours, larger_is_tighter) = match self {
            Keyword::Minimum(bound) | Keyword::ExclusiveMinimum(bound) => (bound, true),
            Keyword::Maximum(bound) | Keyword::ExclusiveMaximum(bound) => (bound, false),
            Keyword::MinLength(length) => (Num::Int(length_int(length)), true),
            Keyword::MaxLength(length) => (Num::Int(length_int(length)), false),
        };
        let Some(theirs) = Num::from_json(existing) else {
            return true;
        };
        match compare(ours, theirs) {
            Some(Ordering::Greater) => larger_is_tighter,
            Some(Ordering::Less) => !larger_is_tighter,
            Some(Ordering::Equal) | None => false,
        }
    }
}

/// A length as an `i128`; every `usize` fits.
fn length_int(length: usize) -> i128 {
    i128::try_from(length).unwrap_or(i128::MAX)
}

/// Adds `keyword` to a rendered schema object. When the object already has
/// it, the tighter of the two bounds stays: a value must meet both. Lean:
/// `merge`.
fn publish(object: &mut Map<String, Value>, keyword: Keyword) {
    match object.get_mut(keyword.name()) {
        Some(existing) => {
            if keyword.tighter_than(existing) {
                *existing = keyword.to_json();
            }
        }
        None => {
            object.insert(keyword.name().to_owned(), keyword.to_json());
        }
    }
}

/// The schema a constraint reads: without `null` and without other
/// constraint layers.
fn base_of(schema: &JsonSchema) -> &JsonSchema {
    match schema {
        JsonSchema::Nullable(inner) | JsonSchema::Constrained { schema: inner, .. } => {
            base_of(inner)
        }
        other => other,
    }
}

/// The JSON Schema `type` of `schema`, or what it is, for messages.
fn schema_kind(schema: &JsonSchema) -> &'static str {
    match schema {
        JsonSchema::Boolean => "boolean",
        JsonSchema::Integer { .. } => "integer",
        JsonSchema::Number { .. } => "number",
        JsonSchema::String => "string",
        JsonSchema::Array { .. } => "array",
        JsonSchema::Object(_) => "object",
        JsonSchema::Ref(_) => "a named schema",
        _ => "any",
    }
}

/// The first problem of the constraints anywhere in `schema`, if any.
pub(crate) fn schema_problem(schema: &JsonSchema) -> Option<ConstraintError> {
    match schema {
        JsonSchema::Constrained {
            schema: inner,
            constraints,
        } => constraints.problem(inner).or_else(|| schema_problem(inner)),
        JsonSchema::Nullable(inner) => schema_problem(inner),
        JsonSchema::Array { items } => schema_problem(items),
        JsonSchema::Object(object) => object.schemas().find_map(schema_problem),
        _ => None,
    }
}

/// The first problem of the constraints of a parameter: in its schema, or a
/// `default` they reject.
pub(crate) fn parameter_problem(
    schema: &JsonSchema,
    default: Option<&Value>,
) -> Option<ConstraintError> {
    schema_problem(schema).or_else(|| {
        let default = default?;
        let mut layer = schema;
        loop {
            match layer {
                JsonSchema::Nullable(inner) => layer = inner,
                JsonSchema::Constrained {
                    schema: inner,
                    constraints,
                } => {
                    if let Some(problem) = constraints.default_problem(default) {
                        return Some(problem);
                    }
                    layer = inner;
                }
                _ => return None,
            }
        }
    })
}

/// Why a set of constraints was refused when the app was built.
///
/// # Examples
///
/// ```
/// use fastapi_rust::ConstraintError;
///
/// let error = ConstraintError::NotFinite { constraint: "lt" };
/// assert_eq!(error.to_string(), "the bound of `lt` is not a finite number");
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintError {
    /// A float bound is NaN or infinite: JSON cannot publish it.
    NotFinite {
        /// The constraint: `gt`, `ge`, `lt` or `le`.
        constraint: &'static str,
    },
    /// A float bound on an integer value, such as `gt(0.5)` on a `u32`.
    /// Pydantic refuses it too ("must be coercible to an integer").
    NotInteger {
        /// The constraint: `gt`, `ge`, `lt` or `le`.
        constraint: &'static str,
    },
    /// The constraint does not apply to the value's type: a bound on text,
    /// a length on a number, any constraint on a list, an object, a named
    /// schema or a boolean.
    NotApplicable {
        /// The constraint.
        constraint: &'static str,
        /// The JSON Schema type of the value.
        schema: &'static str,
    },
    /// No value of the type satisfies every constraint, such as
    /// `gt(5).lt(3)`, `gt(1).lt(2)` on an integer, or `ge(300)` on a `u8`.
    Unsatisfiable {
        /// The constraints, as `gt(5), lt(3)`.
        constraints: String,
    },
    /// The declared default does not satisfy the constraints, so the
    /// document would publish a default its own schema rejects.
    DefaultViolates {
        /// The first constraint it violates.
        constraint: &'static str,
    },
}

impl fmt::Display for ConstraintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite { constraint } => {
                write!(f, "the bound of `{constraint}` is not a finite number")
            }
            Self::NotInteger { constraint } => write!(
                f,
                "the bound of `{constraint}` is not an integer, but the value is one"
            ),
            Self::NotApplicable { constraint, schema } => write!(
                f,
                "`{constraint}` does not apply to a value of type {schema}"
            ),
            Self::Unsatisfiable { constraints } => {
                write!(f, "no value of its type satisfies {constraints}")
            }
            Self::DefaultViolates { constraint } => {
                write!(f, "the default does not satisfy `{constraint}`")
            }
        }
    }
}

impl std::error::Error for ConstraintError {}

/// Where a value is in the input, as a chain of borrowed steps: a
/// [`Loc`] that is only built, and only allocates, when an error is
/// reported.
///
/// [`Schema::validate`](crate::Schema::validate) receives the place of the
/// value it checks and passes `at.key(..)` or `at.index(..)` to the values
/// inside it.
///
/// # Examples
///
/// ```
/// use fastapi_rust::At;
/// use serde_json::json;
///
/// let root = At::root();
/// let body = root.key("body");
/// let items = body.key("items");
///
/// assert_eq!(items.index(2).key("price").to_loc().to_value(), json!(["body", "items", 2, "price"]));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    parent: Option<&'a At<'a>>,
    step: Option<Step<'a>>,
}

/// One step of an [`At`].
#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    Key(&'a str),
    Index(usize),
}

impl At<'static> {
    /// The whole input.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::At;
    ///
    /// assert!(At::root().to_loc().segments().is_empty());
    /// ```
    #[must_use]
    pub const fn root() -> Self {
        Self {
            parent: None,
            step: None,
        }
    }
}

impl<'a> At<'a> {
    /// The value under the object key `key`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::At;
    /// use serde_json::json;
    ///
    /// assert_eq!(At::root().key("name").to_loc().to_value(), json!(["name"]));
    /// ```
    #[must_use]
    pub fn key(&'a self, key: &'a str) -> At<'a> {
        At {
            parent: Some(self),
            step: Some(Step::Key(key)),
        }
    }

    /// The item at `index` of an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::At;
    /// use serde_json::json;
    ///
    /// assert_eq!(At::root().index(3).to_loc().to_value(), json!([3]));
    /// ```
    #[must_use]
    pub fn index(&'a self, index: usize) -> At<'a> {
        At {
            parent: Some(self),
            step: Some(Step::Index(index)),
        }
    }

    /// The location, from the outermost step to the innermost.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{At, Loc};
    ///
    /// let root = At::root();
    /// assert_eq!(root.key("q").to_loc(), Loc::new().key("q"));
    /// ```
    #[must_use]
    pub fn to_loc(&self) -> Loc {
        let mut steps = Vec::new();
        let mut current = Some(self);
        while let Some(at) = current {
            if let Some(step) = at.step {
                steps.push(step);
            }
            current = at.parent;
        }
        steps
            .into_iter()
            .rev()
            .fold(Loc::new(), |loc, step| match step {
                Step::Key(key) => loc.key(key),
                Step::Index(index) => loc.index(index),
            })
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests, and the property tests that mirror the theorems of
    //! `proofs/FastapiRustProofs/Constraints.lean`, one test per theorem,
    //! under the theorem's name. The oracles (`meets`, `conforms`) are
    //! written here from the definitions, not from the code under test.

    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// Small integer bounds, in the range of the values generated, so that
    /// a value often equals a bound and a float compares exactly with it.
    fn int_bound() -> impl Strategy<Value = Option<Bound>> + Clone {
        prop::option::of((-8_i64..8).prop_map(Bound::from))
    }

    /// Integer or half float bounds.
    fn any_bound() -> impl Strategy<Value = Option<Bound>> + Clone {
        prop::option::of(prop_oneof![
            (-8_i64..8).prop_map(Bound::from),
            (-16_i32..16).prop_map(|h| Bound::from(f64::from(h) / 2.0)),
        ])
    }

    fn constraints(
        bound: impl Strategy<Value = Option<Bound>> + Clone,
    ) -> impl Strategy<Value = Constraints> {
        (
            bound.clone(),
            bound.clone(),
            bound.clone(),
            bound,
            prop::option::of(0_usize..6),
            prop::option::of(0_usize..6),
        )
            .prop_map(|(gt, ge, lt, le, min_length, max_length)| Constraints {
                gt,
                ge,
                lt,
                le,
                min_length,
                max_length,
            })
    }

    /// Text of up to 7 code points, ASCII and not, so that bytes and code
    /// points differ.
    fn text() -> impl Strategy<Value = String> {
        prop::collection::vec(prop::sample::select(vec!['a', 'é', '😀', 'ß', 'z']), 0..8)
            .prop_map(|chars| chars.into_iter().collect())
    }

    /// A value to measure: an integer, a half float, text, or nothing.
    #[derive(Debug, Clone)]
    enum Sample {
        Integer(i128),
        Float(f64),
        Text(String),
        Absent,
    }

    impl Sample {
        fn measure(&self) -> Measure<'_> {
            match self {
                Sample::Integer(value) => Measure::Integer(*value),
                Sample::Float(value) => Measure::Float(*value),
                Sample::Text(text) => Measure::Text(text),
                Sample::Absent => Measure::Absent,
            }
        }
    }

    fn sample() -> impl Strategy<Value = Sample> {
        prop_oneof![
            (-10_i128..10).prop_map(Sample::Integer),
            (-20_i32..20).prop_map(|h| Sample::Float(f64::from(h) / 2.0)),
            text().prop_map(Sample::Text),
            Just(Sample::Absent),
        ]
    }

    /// The bound of `kind`, as an `f64`: exact for the values generated.
    #[allow(clippy::cast_precision_loss)]
    fn as_f64(bound: Bound) -> f64 {
        match bound.0 {
            Num::Int(value) => value as f64,
            Num::Float(value) => value,
        }
    }

    /// The value as an `f64`, if it is a number: exact for the values
    /// generated.
    #[allow(clippy::cast_precision_loss)]
    fn number(sample: &Sample) -> Option<f64> {
        match sample {
            Sample::Integer(value) => Some(*value as f64),
            Sample::Float(value) => Some(*value),
            Sample::Text(_) | Sample::Absent => None,
        }
    }

    /// Whether `sample` meets the constraint `kind` of `c`, from the
    /// definition: an unset constraint is met; a numeric one only judges
    /// numbers, a length one only text, in code points. Lean: `meets`.
    fn meets(c: &Constraints, kind: Kind, sample: &Sample) -> bool {
        let numeric =
            |bound: Option<Bound>, holds: fn(f64, f64) -> bool| match (bound, number(sample)) {
                (Some(bound), Some(value)) => holds(value, as_f64(bound)),
                _ => true,
            };
        let length = match sample {
            Sample::Text(text) => Some(text.chars().count()),
            _ => None,
        };
        match kind {
            Kind::Gt => numeric(c.gt, |v, b| v > b),
            Kind::Ge => numeric(c.ge, |v, b| v >= b),
            Kind::Lt => numeric(c.lt, |v, b| v < b),
            Kind::Le => numeric(c.le, |v, b| v <= b),
            Kind::MinLength => c.min_length.zip(length).is_none_or(|(min, l)| l >= min),
            Kind::MaxLength => c.max_length.zip(length).is_none_or(|(max, l)| l <= max),
        }
    }

    /// Whether the JSON `instance` is valid against the JSON `schema`,
    /// for the keywords fastapi-rust publishes, as JSON Schema 2020-12
    /// defines them: `type`, the four bounds (numbers only), the two
    /// lengths (strings only, in code points) and `anyOf`. Lean:
    /// `conforms`, over every keyword of the schema.
    fn conforms(schema: &Value, instance: &Value) -> bool {
        let Value::Object(schema) = schema else {
            return true;
        };
        if let Some(Value::Array(branches)) = schema.get("anyOf") {
            if !branches.iter().any(|branch| conforms(branch, instance)) {
                return false;
            }
        }
        let type_ok = match schema.get("type").and_then(Value::as_str) {
            Some("integer") => instance.as_f64().is_some_and(|value| value.fract() == 0.0),
            Some("number") => instance.is_number(),
            Some("string") => instance.is_string(),
            Some("null") => instance.is_null(),
            _ => true,
        };
        let bound = |key: &str| schema.get(key).and_then(Value::as_f64);
        let numeric_ok = instance.as_f64().is_none_or(|value| {
            bound("minimum").is_none_or(|b| value >= b)
                && bound("exclusiveMinimum").is_none_or(|b| value > b)
                && bound("maximum").is_none_or(|b| value <= b)
                && bound("exclusiveMaximum").is_none_or(|b| value < b)
        });
        let length = |key: &str| schema.get(key).and_then(Value::as_u64);
        let text_ok = instance.as_str().is_none_or(|text| {
            let count = u64::try_from(text.chars().count()).unwrap_or(u64::MAX);
            length("minLength").is_none_or(|min| count >= min)
                && length("maxLength").is_none_or(|max| count <= max)
        });
        type_ok && numeric_ok && text_ok
    }

    /// The schema of a value like `sample`, before constraints.
    fn base_schema(sample: &Sample) -> JsonSchema {
        match sample {
            Sample::Integer(_) => JsonSchema::Integer {
                format: None,
                minimum: None,
                maximum: None,
            },
            Sample::Float(_) => JsonSchema::Number {
                format: None,
                minimum: None,
                maximum: None,
            },
            Sample::Text(_) => JsonSchema::String,
            Sample::Absent => JsonSchema::nullable(JsonSchema::String),
        }
    }

    #[test]
    fn integers_and_floats_compare_exactly() {
        assert_eq!(
            compare_int_float(9_007_199_254_740_993, 9_007_199_254_740_992.0),
            Some(Ordering::Greater)
        );
        assert_eq!(compare_int_float(3, 2.5), Some(Ordering::Greater));
        assert_eq!(compare_int_float(-3, -2.5), Some(Ordering::Less));
        assert_eq!(compare_int_float(-2, -2.5), Some(Ordering::Greater));
        assert_eq!(compare_int_float(2, 2.0), Some(Ordering::Equal));
        assert_eq!(
            compare_int_float(i128::MAX, TWO_POW_127),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_int_float(i128::MIN, -TWO_POW_127),
            Some(Ordering::Equal)
        );
        assert_eq!(compare_int_float(0, f64::NAN), None);
        assert_eq!(compare_int_float(0, f64::INFINITY), Some(Ordering::Less));
        assert_eq!(
            compare_int_float(0, f64::NEG_INFINITY),
            Some(Ordering::Greater)
        );
        assert_eq!(TWO_POW_127, 2_f64.powi(127));
    }

    #[test]
    fn a_nan_value_meets_no_bound() {
        let kinds: Vec<Kind> = Constraints::new()
            .gt(0)
            .le(1.5)
            .violations(Measure::Float(f64::NAN))
            .collect();
        assert_eq!(kinds, [Kind::Le, Kind::Gt]);
    }

    #[test]
    fn the_input_of_a_body_check_is_the_value_as_json() {
        let mut errors = Vec::new();
        Constraints::new()
            .gt(1.5)
            .check(&1.5_f32, At::root(), &mut errors);
        Constraints::new()
            .max_length(1)
            .check("éé", At::root(), &mut errors);

        assert_eq!(errors[0].input(), &json!(1.5));
        assert_eq!(
            errors[0].ctx(),
            Some(&json!({"gt": 1.5}).as_object().cloned().unwrap_or_default())
        );
        assert_eq!(errors[1].input(), &json!("éé"));
    }

    #[test]
    fn a_default_is_measured_from_its_json() {
        let c = Constraints::new().ge(10);
        assert_eq!(
            c.default_problem(&json!(1)),
            Some(ConstraintError::DefaultViolates { constraint: "ge" })
        );
        assert_eq!(c.default_problem(&json!(10)), None);
        assert_eq!(
            c.default_problem(&json!(9.5)),
            Some(ConstraintError::DefaultViolates { constraint: "ge" })
        );
        assert_eq!(
            Constraints::new()
                .min_length(2)
                .default_problem(&json!("é")),
            Some(ConstraintError::DefaultViolates {
                constraint: "min_length"
            })
        );
    }

    #[test]
    fn a_float_interval_is_empty_only_when_its_bounds_cross_or_touch_exclusively() {
        let number = JsonSchema::Number {
            format: None,
            minimum: None,
            maximum: None,
        };
        assert!(Constraints::new().gt(1).lt(1.5).problem(&number).is_none());
        assert!(Constraints::new().ge(1).le(1).problem(&number).is_none());
        assert!(Constraints::new().gt(1).le(1).problem(&number).is_some());
        assert!(
            Constraints::new()
                .gt(f64::MAX)
                .problem(&<f64 as crate::schema::Schema>::schema())
                .is_some()
        );
    }

    proptest! {
        /// Lean: `violations_sound`.
        #[test]
        fn violations_sound(c in constraints(any_bound()), sample in sample()) {
            for kind in c.violations(sample.measure()) {
                prop_assert!(!meets(&c, kind, &sample));
            }
        }

        /// Lean: `violations_complete`.
        #[test]
        fn violations_complete(c in constraints(any_bound()), sample in sample()) {
            let found: Vec<Kind> = c.violations(sample.measure()).collect();
            for kind in Kind::ORDER {
                if !meets(&c, kind, &sample) {
                    prop_assert!(found.contains(&kind));
                }
            }
        }

        /// Lean: `violations_nodup`: each constraint at most once, in report
        /// order.
        #[test]
        fn violations_nodup(c in constraints(any_bound()), sample in sample()) {
            let found: Vec<Kind> = c.violations(sample.measure()).collect();
            let expected: Vec<Kind> = Kind::ORDER.into_iter().filter(|kind| found.contains(kind)).collect();
            prop_assert_eq!(found, expected);
        }

        /// Lean: `violations_nil_iff`: accepted exactly when every
        /// constraint is met.
        #[test]
        fn violations_nil_iff(c in constraints(any_bound()), sample in sample()) {
            let accepted = c.violations(sample.measure()).next().is_none();
            prop_assert_eq!(accepted, Kind::ORDER.into_iter().all(|kind| meets(&c, kind, &sample)));
        }

        /// Lean: `check_iff_conforms` (C5): the check accepts exactly the
        /// values that conform to the published schema.
        #[test]
        fn check_iff_conforms(c in constraints(any_bound()), sample in sample()) {
            let schema = c.apply(base_schema(&sample)).to_value();
            let instance = sample.measure().to_input();
            let accepted = c.violations(sample.measure()).next().is_none();
            prop_assert_eq!(accepted, conforms(&schema, &instance), "schema {}", schema);
        }

        /// Lean: `merge_conforms`: publishing a keyword into a schema that
        /// may already have it keeps exactly the values both accept.
        #[test]
        fn merge_conforms(
            lo in prop::option::of(-30_i128..30),
            hi in prop::option::of(-30_i128..30),
            c in constraints(int_bound()),
            value in -40_i64..40,
        ) {
            let base = JsonSchema::Integer { format: None, minimum: lo, maximum: hi }.to_value();
            let instance = json!(value);
            let mut merged = base.clone();
            if let Value::Object(object) = &mut merged {
                for keyword in c.keywords() {
                    publish(object, keyword);
                }
            }
            let each = c.keywords().all(|keyword| {
                let mut alone = Map::new();
                alone.insert(keyword.name().to_owned(), keyword.to_json());
                conforms(&Value::Object(alone), &instance)
            });
            prop_assert_eq!(conforms(&merged, &instance), conforms(&base, &instance) && each);
        }

        /// Lean: `published_conforms`: the schema of a bounded integer type
        /// with constraints published into it accepts exactly what the
        /// type's schema accepts and the check accepts.
        #[test]
        fn published_conforms(
            lo in prop::option::of(-10_i128..10),
            hi in prop::option::of(-10_i128..10),
            c in constraints(any_bound()),
            value in -12_i64..12,
        ) {
            let base = JsonSchema::Integer { format: None, minimum: lo, maximum: hi };
            let instance = json!(value);
            let published = c.apply(base.clone()).to_value();
            let accepted = c.violations(Measure::Integer(i128::from(value))).next().is_none();
            prop_assert_eq!(
                conforms(&published, &instance),
                conforms(&base.to_value(), &instance) && accepted,
                "schema {}", published
            );
        }

        /// Lean: `published_iff_accepts` (C5 for a parameter): a `u8`
        /// query parameter accepts its text exactly when the number
        /// conforms to the schema it publishes, the type's range and the
        /// constraints merged.
        #[test]
        fn published_iff_accepts(
            gt in prop::option::of(-300_i64..300),
            ge in prop::option::of(-300_i64..300),
            lt in prop::option::of(-300_i64..300),
            le in prop::option::of(-300_i64..300),
            value in -350_i64..350,
        ) {
            use crate::operation::ParameterLocation;
            use crate::params::{Field, ParamValue, RawParam};
            use crate::schema::Schema;

            let mut field = Field::<u8>::new("n");
            if let Some(bound) = gt { field = field.gt(bound); }
            if let Some(bound) = ge { field = field.ge(bound); }
            if let Some(bound) = lt { field = field.lt(bound); }
            if let Some(bound) = le { field = field.le(bound); }
            let published = field.constraints().apply(u8::schema()).to_value();
            let text = value.to_string();
            let mut errors = Vec::new();
            let raw = [RawParam::Text(text.as_str().into())];
            let accepted = u8::read(field, ParameterLocation::Query, raw.into_iter(), &mut errors).is_some();
            prop_assert_eq!(accepted, errors.is_empty());
            prop_assert_eq!(accepted, conforms(&published, &json!(value)), "schema {}", published);
        }

        /// Lean: `satisfiable_iff`: the check made when the app is built
        /// refuses an integer constraint set exactly when no integer of
        /// the type's range meets it.
        #[test]
        fn satisfiable_iff(
            lo in prop::option::of(-20_i128..20),
            hi in prop::option::of(-20_i128..20),
            c in constraints(int_bound()),
        ) {
            let c = Constraints { min_length: None, max_length: None, ..c };
            let exists = (-30_i128..30).any(|n| {
                lo.is_none_or(|lo| lo <= n)
                    && hi.is_none_or(|hi| n <= hi)
                    && c.violations(Measure::Integer(n)).next().is_none()
            });
            prop_assert_eq!(c.integer_satisfiable(lo, hi), exists);
        }

        /// Lean: `length_satisfiable_iff`.
        #[test]
        fn length_satisfiable_iff(c in constraints(int_bound())) {
            let exists = (0..8).any(|length| {
                let text = "é".repeat(length);
                c.violations(Measure::Text(&text)).next().is_none()
            });
            prop_assert_eq!(c.length_satisfiable(), exists);
        }
    }
}
