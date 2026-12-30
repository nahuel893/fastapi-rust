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

use std::io;
use std::sync::Arc;

use serde_json::{Number, Value};

use crate::constraints::{At, Constraints};
use crate::definitions::Definitions;
use crate::param::{self, ParamError};
use crate::schema::{JsonSchema, ObjectSchema};
use crate::validation::{ErrorDetail, Loc};

/// The most errors one body is answered with. An error takes far more
/// memory than the item it is about, and a body within the default size limit
/// can hold a million wrong items.
pub(crate) const MAX_ERRORS: usize = 1000;

/// The most bytes of JSON the errors of one body take together, the first
/// one aside. The `input` of a missing field is the whole object without it,
/// so a few nested ones could make the answer a hundred times the body.
const MAX_ERROR_BYTES: usize = 4 << 20;

/// The errors of `body`, located under `["body"]`, in the order of the
/// schema: the first ones, within [`MAX_ERRORS`] and [`MAX_ERROR_BYTES`], and
/// at least one if there is any. `definitions` holds the named schemas
/// `schema` refers to.
pub(crate) fn body_errors(
    schema: &JsonSchema,
    definitions: &Definitions,
    body: &Arc<Value>,
) -> Vec<ErrorDetail> {
    let mut walk = Walk {
        definitions,
        body,
        errors: Vec::new(),
    };
    let root = At::root();
    walk.value(schema, body, root.key("body"));
    let mut errors = walk.errors;
    errors.truncate(MAX_ERRORS);
    let mut budget = Budget(MAX_ERROR_BYTES);
    let fitting = errors
        .iter()
        .take_while(|error| serde_json::to_writer(&mut budget, error).is_ok())
        .count();
    errors.truncate(fitting.max(1));
    errors
}

/// Counts the bytes written to it down to 0, and then fails.
struct Budget(usize);

impl io::Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::OutOfMemory)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 2^63, one over the largest `i64`.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// The state of one walk.
struct Walk<'d> {
    definitions: &'d Definitions,
    body: &'d Arc<Value>,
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
                Some(error) => self.push(&error, at),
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
                    self.push(&missing, at.key(name));
                }
                None => {}
            }
        }
    }

    /// Reports the constraints that `value`, of the right type, violates. A
    /// number out of the range of its type gets the bounds a parameter would
    /// get: the type's, unless a constraint is as tight or tighter.
    fn limits(&mut self, schema: &Unwrapped<'_>, value: &Value, at: At<'_>) {
        let mut found: Vec<ErrorDetail> = Vec::new();
        if let Some(error) = range_error(schema.base, value) {
            let mut replaced = false;
            for constraints in &schema.layers {
                replaced |= constraints.check_out_of_range(&error, "", &Loc::new, &mut found);
            }
            if !replaced {
                self.push(&error, at);
            }
        } else {
            for constraints in &schema.layers {
                found.extend(constraints.check_json(schema.base, value));
            }
        }
        let before = self.errors.len();
        for error in found {
            let error = error.in_body(at.to_loc(), self.body, false);
            if !self.errors[before..].contains(&error) {
                self.errors.push(error);
            }
        }
    }

    /// Reports `error` about the value at `at`.
    fn push(&mut self, error: &ParamError, at: At<'_>) {
        let ctx = error.context().cloned().unwrap_or_default();
        self.errors.push(
            ErrorDetail::new(error.kind(), Loc::new(), error.message(), Value::Null)
                .with_ctx(ctx)
                .in_body(at.to_loc(), self.body, error.kind() == "missing"),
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
            if number.as_f64().is_some_and(|number| {
                number.fract() == 0.0 && number.abs() < TWO_POW_63 && ![0.0, 1.0].contains(&number)
            }) =>
        {
            return Some(param::bool_parsing());
        }
        (JsonSchema::Boolean, _) => ("bool_type", "Input should be a valid boolean"),
        (JsonSchema::StringEnum { values }, value) => {
            let known = value
                .as_str()
                .is_some_and(|text| values.iter().any(|known| known == text));
            return (!known).then(|| ParamError::one_of(values));
        }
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
                // An integer below `i64` that was rounded to its minimum: the
                // minimum itself is read as an integer.
                Some(float)
                    if fraction(number).is_some()
                        && float <= -TWO_POW_63
                        && float >= -TWO_POW_63 =>
                {
                    (i128::from(i64::MIN) - 1).to_string()
                }
                // Every digit, without an exponent.
                Some(float) if fraction(number).is_some() => format!("{float:.0}"),
                _ => number.to_string(),
            };
            param::integer_range_error(&text, *minimum, *maximum)
        }
        JsonSchema::Number {
            format,
            minimum,
            maximum,
        } => {
            let mut value = number.as_f64()?;
            if *format == Some("float") {
                // As serde reads it: the text of `f32::MAX` is a bit over it.
                #[allow(clippy::cast_possible_truncation)]
                let single = value as f32;
                value = f64::from(single);
            }
            param::float_range_error(value, *minimum, *maximum)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    //! Property tests that mirror the theorems of
    //! `proofs/FastapiRustProofs/BodyErrors.lean`, under their names. The
    //! oracle, `conforms`, reads the published JSON Schema, not the
    //! [`JsonSchema`] the walk reads.

    use std::sync::Arc;

    use proptest::prelude::*;
    use serde_json::{Map, Value, json};

    use super::{MAX_ERRORS, body_errors};
    use crate::constraints::Constraints;
    use crate::definitions::Definitions;
    use crate::schema::{JsonSchema, ObjectSchema, Schema};
    use crate::validation::{Loc, LocSegment};

    /// A type that holds itself, so that schemas can refer to one.
    struct Tree;

    impl Schema for Tree {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Tree")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("Tree", |definitions| {
                JsonSchema::Object(
                    ObjectSchema::new()
                        .required("a", i64::schema())
                        .optional("b", definitions.schema_of::<Option<Box<Tree>>>())
                        .optional("c", definitions.schema_of::<Vec<Tree>>()),
                )
            });
        }
    }

    fn definitions() -> Definitions {
        let mut definitions = Definitions::new();
        let _ = definitions.schema_of::<Tree>();
        definitions
    }

    fn schema() -> impl Strategy<Value = JsonSchema> {
        let small = || -3_i64..4;
        let leaf = prop_oneof![
            Just(bool::schema()),
            Just(i64::schema()),
            Just(u8::schema()),
            Just(f64::schema()),
            Just(String::schema()),
            Just(JsonSchema::string_enum(["a", "1", "it's"])),
            Just(JsonSchema::Any),
            Just(Tree::schema()),
            // Wider than the type: the range of the type still applies.
            Just(Constraints::new().le(1000).apply(u8::schema())),
            (small(), small())
                .prop_map(|(ge, lt)| Constraints::new().ge(ge).lt(lt).apply(u8::schema())),
            (small(), small())
                .prop_map(|(gt, le)| Constraints::new().gt(gt).le(le).apply(f64::schema())),
            (0_usize..3, 0_usize..3).prop_map(|(min, max)| {
                Constraints::new()
                    .min_length(min)
                    .max_length(max)
                    .apply(String::schema())
            }),
        ];
        leaf.prop_recursive(3, 16, 3, |inner| {
            let property = ("[abc]", inner.clone(), any::<bool>());
            prop_oneof![
                inner.clone().prop_map(JsonSchema::nullable),
                inner.prop_map(|items| JsonSchema::Array {
                    items: Box::new(items),
                }),
                prop::collection::vec(property, 0..4).prop_map(|properties| {
                    JsonSchema::Object(properties.into_iter().fold(
                        ObjectSchema::new(),
                        |object, (name, schema, required)| {
                            if required {
                                object.required(&name, schema)
                            } else {
                                object.optional(&name, schema)
                            }
                        },
                    ))
                }),
            ]
        })
    }

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            (-4_i64..5).prop_map(Value::from),
            prop_oneof![Just(300_i64), Just(i64::MIN)].prop_map(Value::from),
            Just(Value::from(u64::MAX)),
            prop_oneof![Just(0.5), Just(1.0), Just(-0.0), Just(1e30)].prop_map(Value::from),
            "[1a]{0,3}".prop_map(Value::from),
            Just(Value::from("it's")),
        ];
        leaf.prop_recursive(4, 24, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                prop::collection::vec(("[abcd]", inner), 0..5)
                    .prop_map(|fields| Value::Object(fields.into_iter().collect())),
            ]
        })
    }

    /// JSON Schema's meaning of the keywords this crate publishes. A whole
    /// number written as a float is not an `integer` here: serde refuses it.
    fn conforms(schema: &Value, names: &Map<String, Value>, value: &Value) -> bool {
        if let Some(name) = schema["$ref"].as_str() {
            let name = name.trim_start_matches("#/components/schemas/");
            return conforms(&names[name], names, value);
        }
        if let Some(schemas) = schema["anyOf"].as_array() {
            return schemas.iter().any(|schema| conforms(schema, names, value));
        }
        let typed = match schema["type"].as_str() {
            None => true,
            Some("null") => value.is_null(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("number") => value.is_number(),
            Some("string") => value.is_string(),
            Some("array") => value.is_array(),
            Some("object") => value.is_object(),
            Some(_) => false,
        };
        // Exact for the small bounds and the limits the strategies produce.
        let number = |keyword: &str, holds: fn(f64, f64) -> bool| match (
            schema[keyword].as_f64(),
            value.as_f64(),
        ) {
            (Some(bound), Some(number)) => holds(number, bound),
            _ => true,
        };
        let length = value.as_str().map(|text| text.chars().count() as u64);
        let within =
            |keyword: &str, holds: fn(u64, u64) -> bool| match (schema[keyword].as_u64(), length) {
                (Some(bound), Some(length)) => holds(length, bound),
                _ => true,
            };
        typed
            && schema["enum"]
                .as_array()
                .is_none_or(|values| values.contains(value))
            && number("minimum", |a, b| a >= b)
            && number("maximum", |a, b| {
                // `u64::MAX` and `i64::MAX` round up as `f64`.
                a < b || (a <= b && a < 9e18)
            })
            && number("exclusiveMinimum", |a, b| a > b)
            && number("exclusiveMaximum", |a, b| a < b)
            && within("minLength", |a, b| a >= b)
            && within("maxLength", |a, b| a <= b)
            && value.as_array().is_none_or(|values| {
                schema
                    .get("items")
                    .is_none_or(|items| values.iter().all(|value| conforms(items, names, value)))
            })
            && value.as_object().is_none_or(|fields| {
                schema["required"].as_array().is_none_or(|required| {
                    required
                        .iter()
                        .all(|name| fields.contains_key(name.as_str().unwrap_or_default()))
                }) && schema["properties"].as_object().is_none_or(|properties| {
                    properties.iter().all(|(name, schema)| {
                        fields
                            .get(name)
                            .is_none_or(|value| conforms(schema, names, value))
                    })
                })
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        #[test]
        fn walk_nil_iff_conforms(schema in schema(), value in value()) {
            let definitions = definitions();
            let names: Map<String, Value> = definitions
                .schemas()
                .into_iter()
                .map(|(name, schema)| (name, schema.to_value()))
                .collect();
            let errors = body_errors(&schema, &definitions, &Arc::new(value.clone()));
            prop_assert_eq!(
                errors.is_empty(),
                conforms(&schema.to_value(), &names, &value),
                "{:?}", errors
            );
        }

        #[test]
        fn walk_loc_real(schema in schema(), value in value()) {
            let request = json!({ "body": value });
            for error in body_errors(&schema, &definitions(), &Arc::new(value.clone())) {
                if error.kind() == "missing" {
                    let (last, parent) = error.loc().segments().split_last().unwrap_or_else(
                        || unreachable!("a missing field has a name"),
                    );
                    let parent: Loc = parent.iter().cloned().collect();
                    prop_assert_eq!(parent.resolve(&request), Some(error.input()));
                    prop_assert!(matches!(last, LocSegment::Key(_)));
                    prop_assert!(error.loc().resolve(&request).is_none());
                } else {
                    prop_assert_eq!(error.loc().resolve(&request), Some(error.input()));
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// Around the limit: some errors whenever there are any, never more
        /// than the limit, and the first ones.
        #[test]
        fn capped_nil_iff(right in 0_usize..3, wrong in 0_usize..1100) {
            let schema = <Vec<String>>::schema();
            let mut items = vec![json!("a"); right];
            items.resize(right + wrong, json!(1));

            let errors = body_errors(&schema, &Definitions::new(), &Arc::new(Value::Array(items)));

            prop_assert_eq!(errors.len(), wrong.min(MAX_ERRORS));
            for (position, error) in errors.iter().enumerate() {
                let expected = Loc::new().key("body").index(right + position);
                prop_assert_eq!(error.loc(), &expected);
            }
        }
    }
}
