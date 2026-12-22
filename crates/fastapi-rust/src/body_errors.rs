//! Every way a JSON body fails its schema, in Pydantic's words.
//!
//! `serde` stops at the first value it refuses. When it does, and only
//! then, [`Json`](crate::Json) walks the body against the schema of its type
//! to report every error at once, as FastAPI does.
//!
//! The walk is critical algorithm C9 of the design. Its Lean model is
//! `proofs/FastapiRustProofs/BodyErrors.lean`, which proves that it reports an
//! error exactly when the body does not conform to the schema, and that every
//! location it reports is real.

use serde_json::{Number, Value};

use crate::constraints::{At, Constraints};
use crate::definitions::Definitions;
use crate::param::{self, ParamError};
use crate::schema::{JsonSchema, ObjectSchema};
use crate::validation::ErrorDetail;

/// The most errors one body is answered with. An error takes far more
/// memory than the item it is about, and a body within the default size limit
/// can hold a million wrong items.
pub(crate) const MAX_ERRORS: usize = 1000;

/// The errors of `body`, located under `["body"]`, in the order of the
/// schema: at most [`MAX_ERRORS`], the first ones. `definitions` holds the
/// named schemas `schema` refers to.
pub(crate) fn body_errors(
    schema: &JsonSchema,
    definitions: &Definitions,
    body: &Value,
) -> Vec<ErrorDetail> {
    let mut walk = Walk {
        definitions,
        errors: Vec::new(),
    };
    let root = At::root();
    walk.value(schema, body, root.key("body"));
    walk.errors.truncate(MAX_ERRORS);
    walk.errors
}

/// The state of one walk.
struct Walk<'d> {
    definitions: &'d Definitions,
    errors: Vec<ErrorDetail>,
}

impl Walk<'_> {
    /// Reports the errors of `value`, located at `at`.
    fn value(&mut self, schema: &JsonSchema, value: &Value, at: At<'_>) {
        let Some(schema) = Unwrapped::new(schema, self.definitions) else {
            return;
        };
        if schema.nullable && value.is_null() {
            return;
        }
        match (schema.base, value) {
            (JsonSchema::Array { items }, Value::Array(values)) => {
                for (index, value) in values.iter().enumerate() {
                    if self.is_full() {
                        return;
                    }
                    self.value(items, value, at.index(index));
                }
            }
            (JsonSchema::Object(object), Value::Object(_)) => self.object(object, value, at),
            (base, value) => match type_error(base, value) {
                Some(error) => self.push(&error, value, at),
                None => self.limits(&schema, value, at),
            },
        }
    }

    /// Reports the errors of the properties of `value`, an object.
    fn object(&mut self, schema: &ObjectSchema, value: &Value, at: At<'_>) {
        for (name, property, required) in schema.properties() {
            if self.is_full() {
                return;
            }
            match value.get(name) {
                Some(inner) => self.value(property, inner, at.key(name)),
                None if required => {
                    let missing = ParamError::new("missing", "Field required");
                    self.push(&missing, value, at.key(name));
                }
                None => {}
            }
        }
    }

    /// Reports the constraints that `value`, of the right type, violates,
    /// or else the bound of its type it is beyond: a number out of both is
    /// one error, the narrower one.
    fn limits(&mut self, schema: &Unwrapped<'_>, value: &Value, at: At<'_>) {
        let before = self.errors.len();
        for constraints in &schema.layers {
            for error in constraints.check_json(schema.base, value, at) {
                if !self.errors[before..].contains(&error) {
                    self.errors.push(error);
                }
            }
        }
        if self.errors.len() == before
            && let Some(error) = range_error(schema.base, value)
        {
            self.push(&error, value, at);
        }
    }

    fn push(&mut self, error: &ParamError, input: &Value, at: At<'_>) {
        let ctx = error.context().cloned().unwrap_or_default();
        self.errors.push(
            ErrorDetail::new(error.kind(), at.to_loc(), error.message(), input.clone())
                .with_ctx(ctx),
        );
    }

    fn is_full(&self) -> bool {
        self.errors.len() >= MAX_ERRORS
    }
}

/// A schema without what surrounds it: references, `null` and constraints.
struct Unwrapped<'s> {
    base: &'s JsonSchema,
    nullable: bool,
    layers: Vec<&'s Constraints>,
}

impl<'s> Unwrapped<'s> {
    /// `None` when the schema says nothing about a value: a reference that
    /// nothing defines, or references that only lead to each other.
    fn new(schema: &'s JsonSchema, definitions: &'s Definitions) -> Option<Self> {
        let mut unwrapped = Self {
            base: schema,
            nullable: false,
            layers: Vec::new(),
        };
        // Following more references than there are names repeats one.
        let mut references = definitions.len();
        loop {
            unwrapped.base = match unwrapped.base {
                JsonSchema::Nullable(inner) => {
                    unwrapped.nullable = true;
                    inner
                }
                JsonSchema::Constrained {
                    schema,
                    constraints,
                } => {
                    unwrapped.layers.push(constraints);
                    schema
                }
                JsonSchema::Ref(name) => {
                    references = references.checked_sub(1)?;
                    definitions.get(name)?
                }
                _ => return Some(unwrapped),
            };
        }
    }
}

/// Why `value` is not of the type of `base`, if it is not.
///
/// Text gets the `_parsing` error only when it does not parse. Pydantic
/// converts text that does, and booleans and whole floats; `serde` does not,
/// so here they have the wrong type.
fn type_error(base: &JsonSchema, value: &Value) -> Option<ParamError> {
    let (kind, message) = match (base, value) {
        (JsonSchema::Boolean, Value::Bool(_))
        | (JsonSchema::Number { .. }, Value::Number(_))
        | (JsonSchema::String, Value::String(_)) => return None,
        (JsonSchema::Integer { .. }, Value::Number(number)) => match fraction(number) {
            None => return None,
            // Whole, but written or read as a float. Beyond the range of the
            // type that is what is wrong with it.
            Some(0.0) if range_error(base, value).is_some() => return None,
            Some(0.0) => ("int_type", "Input should be a valid integer"),
            Some(_) => (
                "int_from_float",
                "Input should be a valid integer, got a number with a fractional part",
            ),
        },
        (JsonSchema::Integer { .. }, Value::String(text)) if !param::is_integer(text) => {
            return Some(param::int_parsing());
        }
        (JsonSchema::Integer { .. }, _) => ("int_type", "Input should be a valid integer"),
        (JsonSchema::Number { .. }, Value::String(text)) if text.parse::<f64>().is_err() => {
            return Some(param::float_parsing());
        }
        (JsonSchema::Number { .. }, _) => ("float_type", "Input should be a valid number"),
        (JsonSchema::Boolean, Value::String(text)) if param::parse_bool(text).is_err() => {
            return Some(param::bool_parsing());
        }
        (JsonSchema::Boolean, Value::Number(number))
            if number
                .as_f64()
                .is_some_and(|number| number.fract() == 0.0 && ![0.0, 1.0].contains(&number)) =>
        {
            return Some(param::bool_parsing());
        }
        (JsonSchema::Boolean, _) => ("bool_type", "Input should be a valid boolean"),
        (JsonSchema::String, _) => ("string_type", "Input should be a valid string"),
        (JsonSchema::Array { .. }, _) => ("list_type", "Input should be a valid list"),
        (JsonSchema::Object(_), _) => (
            "model_attributes_type",
            "Input should be a valid dictionary or object to extract fields from",
        ),
        // `Any`; the other schemas are unwrapped before.
        _ => return None,
    };
    Some(ParamError::new(kind, message))
}

/// The fractional part of a number JSON gave as a float; `None` for an
/// integer.
fn fraction(number: &Number) -> Option<f64> {
    if number.is_i64() || number.is_u64() {
        return None;
    }
    number.as_f64().map(|number| number.fract().abs())
}

/// The bound of the type `base` that `value`, a number, is beyond: the same
/// error a parameter gets.
fn range_error(base: &JsonSchema, value: &Value) -> Option<ParamError> {
    let Value::Number(number) = value else {
        return None;
    };
    match base {
        JsonSchema::Integer {
            minimum, maximum, ..
        } => {
            let text = match number.as_f64() {
                // Every digit, without an exponent.
                Some(float) if fraction(number).is_some() => format!("{float:.0}"),
                _ => number.to_string(),
            };
            param::integer_range_error(&text, *minimum, *maximum)
        }
        JsonSchema::Number {
            minimum, maximum, ..
        } => param::float_range_error(number.as_f64()?, *minimum, *maximum),
        _ => None,
    }
}
