//! The `Params` core and `Parameter` defaults, through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use std::borrow::Cow;

use fastapi_rust::params::{self, ParamSource};
use fastapi_rust::{
    ErrorDetail, Field, Operation, OperationError, ParamValue, ParamValues, Parameter,
    ParameterLocation, Params, RawParam, Schema,
};
use serde_json::{Value, json};

#[test]
fn a_parameter_default_is_rendered_as_schema_default() {
    let mut operation = Operation::default();
    operation
        .add_parameter(
            Parameter::new(ParameterLocation::Query, "limit", false, u32::schema())
                .with_default(json!(10)),
        )
        .unwrap();

    assert_eq!(
        operation.to_value()["parameters"][0],
        json!({
            "name": "limit",
            "in": "query",
            "required": false,
            "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 10},
        })
    );
}

#[test]
fn a_parameter_without_default_renders_as_before() {
    let mut operation = Operation::default();
    operation
        .add_parameter(Parameter::new(
            ParameterLocation::Query,
            "q",
            true,
            String::schema(),
        ))
        .unwrap();

    assert_eq!(
        operation.to_value()["parameters"][0].to_string(),
        r#"{"name":"q","in":"query","required":true,"schema":{"type":"string"}}"#
    );
}

/// A source over fixed `(name, value)` pairs, at a chosen location; a value
/// `None` is sent as `RawParam::NotUnicode` with the text `a%FFb`.
struct Pairs {
    location: ParameterLocation,
    pairs: Vec<(&'static str, Option<&'static str>)>,
}

impl ParamSource for Pairs {
    fn location(&self) -> ParameterLocation {
        self.location
    }

    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
        self.pairs
            .iter()
            .filter(move |(key, _)| *key == name)
            .map(|(_, value)| match value {
                Some(text) => RawParam::Text(Cow::Borrowed(*text)),
                None => RawParam::NotUnicode(Cow::Borrowed("a%FFb")),
            })
    }
}

fn header(pairs: Vec<(&'static str, Option<&'static str>)>) -> Pairs {
    Pairs {
        location: ParameterLocation::Header,
        pairs,
    }
}

/// One of each kind of value.
#[derive(Debug, PartialEq)]
struct Kinds {
    one: String,
    maybe: Option<String>,
    many: Vec<String>,
}

impl Params for Kinds {
    type Values = (String, Option<String>, Vec<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("one"), Field::new("maybe"), Field::new("many"))
    }

    fn from_values((one, maybe, many): Self::Values) -> Self {
        Self { one, maybe, many }
    }
}

const STRING_UNICODE: &str =
    "Input should be a valid string, unable to parse raw data as a unicode string";

#[test]
fn a_value_that_is_not_text_is_a_string_unicode_error_with_path_s_message() {
    let source = header(vec![
        ("one", None),
        ("maybe", None),
        ("many", Some("ok")),
        ("many", None),
    ]);

    let error = params::extract::<Kinds>(&source).unwrap_err();

    assert_eq!(
        error.to_value(),
        json!({"detail": [
            {"type": "string_unicode", "loc": ["header", "one"], "msg": STRING_UNICODE, "input": "a%FFb"},
            {"type": "string_unicode", "loc": ["header", "maybe"], "msg": STRING_UNICODE, "input": "a%FFb"},
            {"type": "string_unicode", "loc": ["header", "many", 1], "msg": STRING_UNICODE, "input": "a%FFb"},
        ]})
    );
}

#[test]
fn the_location_of_every_error_comes_from_the_source() {
    let source = Pairs {
        location: ParameterLocation::Cookie,
        pairs: vec![],
    };

    let error = params::extract::<Kinds>(&source).unwrap_err();

    assert_eq!(
        error.details()[0].loc().to_value(),
        json!(["cookie", "one"])
    );
}

#[test]
fn a_not_unicode_value_that_is_not_the_last_one_is_ignored_by_a_scalar() {
    let source = header(vec![("one", None), ("one", Some("fine"))]);

    let kinds = params::extract::<Kinds>(&source).unwrap();

    assert_eq!(kinds.one, "fine");
}

#[test]
fn describe_adds_one_parameter_per_field_at_the_location_and_the_422() {
    let mut operation = Operation::default();

    params::describe::<Kinds>(ParameterLocation::Header, &mut operation).unwrap();

    let value = operation.to_value();
    let names: Vec<(&str, &str, bool)> = value["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].as_str().unwrap(),
                p["in"].as_str().unwrap(),
                p["required"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("one", "header", true),
            ("maybe", "header", false),
            ("many", "header", false)
        ]
    );
    assert_eq!(
        value["responses"]["422"],
        json!({"description": "Validation Error"})
    );
}

/// Two fields named `a`.
struct Twice;

impl Params for Twice {
    type Values = (u8, u8);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("a"), Field::new("a"))
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// A field with an empty name.
struct Nameless;

impl Params for Nameless {
    type Values = (u8,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new(""),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[test]
fn two_fields_with_one_name_are_a_registration_error() {
    let mut operation = Operation::default();

    assert_eq!(
        params::describe::<Twice>(ParameterLocation::Query, &mut operation),
        Err(OperationError::DuplicateParameter {
            location: ParameterLocation::Query,
            name: "a".to_owned(),
        })
    );
}

#[test]
fn an_empty_name_is_a_registration_error() {
    let mut operation = Operation::default();

    assert_eq!(
        params::describe::<Nameless>(ParameterLocation::Query, &mut operation),
        Err(OperationError::EmptyParameterName)
    );
}

#[test]
fn describe_documents_the_422_even_for_a_group_that_cannot_fail() {
    struct Optional;
    impl Params for Optional {
        type Values = (Option<u8>,);
        fn fields() -> <Self::Values as ParamValues>::Fields {
            (Field::new("o"),)
        }
        fn from_values(_: Self::Values) -> Self {
            Self
        }
    }
    let mut operation = Operation::default();

    params::describe::<Optional>(ParameterLocation::Query, &mut operation).unwrap();

    assert!(operation.to_value()["responses"]["422"].is_object());
}

/// A value whose `read` breaks the promise to push an error with `None`.
struct Broken;

impl ParamValue for Broken {
    fn read<'r>(
        _: Field<Self>,
        _: ParameterLocation,
        _: impl Iterator<Item = RawParam<'r>>,
        _: &mut Vec<ErrorDetail>,
    ) -> Option<Self> {
        None
    }

    fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter {
        Parameter::new(location, field.name(), true, String::schema())
    }
}

#[test]
fn a_value_that_fails_without_an_error_is_still_reported_at_its_field() {
    struct Group;
    impl Params for Group {
        type Values = (u8, Broken);
        fn fields() -> <Self::Values as ParamValues>::Fields {
            (Field::new("ok"), Field::new("broken"))
        }
        fn from_values(_: Self::Values) -> Self {
            Self
        }
    }
    let source = header(vec![("ok", Some("1"))]);

    let error = params::extract::<Group>(&source).err().unwrap();

    assert_eq!(
        error.to_value()["detail"],
        json!([{"type": "value_error", "loc": ["header", "broken"],
                "msg": "Value error, the value could not be read", "input": Value::Null}])
    );
}

#[test]
fn a_custom_value_that_clears_the_errors_cannot_hide_any_field_s_error() {
    // A `read` that wipes the errors it was handed and returns `None`.
    struct Wiper;
    impl ParamValue for Wiper {
        fn read<'r>(
            _: Field<Self>,
            _: ParameterLocation,
            _: impl Iterator<Item = RawParam<'r>>,
            errors: &mut Vec<ErrorDetail>,
        ) -> Option<Self> {
            errors.clear();
            None
        }

        fn parameter(field: &Field<Self>, location: ParameterLocation) -> Parameter {
            Parameter::new(location, field.name(), true, String::schema())
        }
    }
    struct Group;
    impl Params for Group {
        type Values = (u8, Wiper);
        fn fields() -> <Self::Values as ParamValues>::Fields {
            (Field::new("first"), Field::new("second"))
        }
        fn from_values(_: Self::Values) -> Self {
            Self
        }
    }

    let error = params::extract::<Group>(&header(vec![])).err().unwrap();

    assert_eq!(
        error.to_value()["detail"],
        json!([
            {"type": "missing", "loc": ["header", "first"], "msg": "Field required", "input": Value::Null},
            {"type": "value_error", "loc": ["header", "second"],
             "msg": "Value error, the value could not be read", "input": Value::Null},
        ])
    );
}

/// A source whose `location` answers `Query` the first time and `Header`
/// after, counting the calls.
struct Shifty(std::cell::Cell<usize>);

impl ParamSource for Shifty {
    fn location(&self) -> ParameterLocation {
        let calls = self.0.get();
        self.0.set(calls + 1);
        if calls == 0 {
            ParameterLocation::Query
        } else {
            ParameterLocation::Header
        }
    }

    fn values<'s>(&'s self, _: &str) -> impl Iterator<Item = RawParam<'s>> {
        std::iter::empty()
    }
}

/// Two required numbers, `a` and `b`.
struct Pair;

impl Params for Pair {
    type Values = (u8, u8);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("a"), Field::new("b"))
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[test]
fn extract_asks_the_source_for_its_location_once() {
    let source = Shifty(std::cell::Cell::new(0));

    let error = params::extract::<Pair>(&source).err().unwrap();

    let locs: Vec<Value> = error.details().iter().map(|d| d.loc().to_value()).collect();
    assert_eq!(locs, [json!(["query", "a"]), json!(["query", "b"])]);
    assert_eq!(source.0.get(), 1);
}

#[test]
fn param_values_read_asks_the_source_for_its_location_once() {
    let source = Shifty(std::cell::Cell::new(0));

    let error = <(u8, u8, u8)>::read((Field::new("a"), Field::new("b"), Field::new("c")), &source)
        .unwrap_err();

    assert!(
        error
            .details()
            .iter()
            .all(|d| d.loc().segments()[0] == fastapi_rust::LocSegment::Key("query".to_owned()))
    );
    assert_eq!(source.0.get(), 1);
}

#[test]
fn a_null_default_on_a_schema_that_does_not_accept_null_is_refused() {
    let mut operation = Operation::default();

    let refused = operation.add_parameter(
        Parameter::new(ParameterLocation::Query, "x", false, f64::schema())
            .with_default(Value::Null),
    );

    assert_eq!(
        refused,
        Err(OperationError::InvalidDefault {
            location: ParameterLocation::Query,
            name: "x".to_owned(),
        })
    );
    assert_eq!(operation, Operation::default());
    assert_eq!(
        refused.unwrap_err().to_string(),
        "the handler declares the query parameter `x` with a default that has no JSON form, such as a NaN or infinite float"
    );
}

#[test]
fn a_null_default_on_a_nullable_schema_is_accepted() {
    let mut operation = Operation::default();

    operation
        .add_parameter(
            Parameter::new(
                ParameterLocation::Query,
                "x",
                false,
                <Option<f64>>::schema(),
            )
            .with_default(Value::Null),
        )
        .unwrap();

    assert_eq!(
        operation.to_value()["parameters"][0]["schema"]["default"],
        Value::Null
    );
}
