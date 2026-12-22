//! Every error of a JSON body that serde refused, in Pydantic's words.
//!
//! The expected answers were taken from FastAPI, except where a comment says
//! that the two differ.

#![allow(clippy::unwrap_used)]

use fastapi_rust::{
    At, Constraints, Definitions, ErrorDetail, Json, JsonSchema, ObjectSchema, Schema,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// A string of at least two characters.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Code(String);

const CODE: Constraints = Constraints::new().min_length(2);

impl Schema for Code {
    fn schema() -> JsonSchema {
        CODE.apply(String::schema())
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        CODE.check(&self.0, at, errors);
    }
}

/// An integer from 0 to 10.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Small(i64);

fn small() -> Constraints {
    Constraints::new().ge(0).le(10)
}

impl Schema for Small {
    fn schema() -> JsonSchema {
        small().apply(i64::schema())
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        small().check(&self.0, at, errors);
    }
}

/// A number over 0.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Positive(f64);

fn positive() -> Constraints {
    Constraints::new().gt(0)
}

impl Schema for Positive {
    fn schema() -> JsonSchema {
        positive().apply(f64::schema())
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        positive().check(&self.0, at, errors);
    }
}

#[derive(Debug, Default, Deserialize, Schema)]
#[allow(dead_code)]
struct Inner {
    b: bool,
    n: i64,
}

#[derive(Debug, Default, Deserialize, Schema)]
#[serde(default)]
#[allow(dead_code)]
struct Outer {
    b: bool,
    i: i64,
    small: u8,
    f: f64,
    s: String,
    inner: Option<Inner>,
    many: Vec<Inner>,
    req: Inner,
    c: Option<Small>,
    cl: Vec<Code>,
    oc: Option<Positive>,
}

fn errors<T: DeserializeOwned + Schema>(body: &str) -> Value {
    match Json::<T>::from_body(body.as_bytes()) {
        Ok(_) => json!([]),
        Err(error) => error.to_value()["detail"].clone(),
    }
}

/// The only error of `{field: value}`, which must be at the field and hold
/// the value: its type and message.
fn error_of(field: &str, value: &Value) -> (String, String) {
    let found = errors::<Outer>(&json!({ field: value }).to_string());
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["loc"], json!(["body", field]));
    assert_eq!(&found[0]["input"], value);
    (
        found[0]["type"].as_str().unwrap().to_owned(),
        found[0]["msg"].as_str().unwrap().to_owned(),
    )
}

fn assert_kind(field: &str, values: &[Value], kind: &str, msg: &str) {
    for value in values {
        assert_eq!(
            error_of(field, value),
            (kind.to_owned(), msg.to_owned()),
            "{field}: {value}"
        );
    }
}

#[test]
fn every_missing_field_is_reported_with_the_object_as_input() {
    assert_eq!(
        errors::<Inner>(r#"{"x":1}"#),
        json!([
            {"type": "missing", "loc": ["body", "b"], "msg": "Field required", "input": {"x": 1}},
            {"type": "missing", "loc": ["body", "n"], "msg": "Field required", "input": {"x": 1}},
        ])
    );
}

#[test]
fn a_body_that_is_not_an_object() {
    for body in ["null", "1", "\"text\"", "[]", "[1]"] {
        assert_eq!(
            errors::<Inner>(body),
            json!([{
                "type": "model_attributes_type",
                "loc": ["body"],
                "msg": "Input should be a valid dictionary or object to extract fields from",
                "input": serde_json::from_str::<Value>(body).unwrap(),
            }])
        );
    }
}

#[test]
fn a_value_that_is_not_a_list() {
    assert_kind(
        "many",
        &[json!({}), json!("a"), json!(null)],
        "list_type",
        "Input should be a valid list",
    );
}

#[test]
fn a_value_that_is_not_a_string() {
    assert_kind(
        "s",
        &[json!(1), json!(true), json!(null), json!([]), json!({})],
        "string_type",
        "Input should be a valid string",
    );
}

#[test]
fn integers() {
    assert_kind(
        "i",
        &[json!("x"), json!(""), json!("1.5")],
        "int_parsing",
        "Input should be a valid integer, unable to parse string as an integer",
    );
    assert_kind(
        "i",
        &[json!(1.5), json!(-0.25)],
        "int_from_float",
        "Input should be a valid integer, got a number with a fractional part",
    );
    // FastAPI converts the last three; "unable to parse" would be false.
    assert_kind(
        "i",
        &[
            json!(null),
            json!([]),
            json!({}),
            json!("3"),
            json!(true),
            json!(1.0),
        ],
        "int_type",
        "Input should be a valid integer",
    );
}

#[test]
fn numbers() {
    assert_kind(
        "f",
        &[json!("abc"), json!("")],
        "float_parsing",
        "Input should be a valid number, unable to parse string as a number",
    );
    // FastAPI converts the last three.
    assert_kind(
        "f",
        &[
            json!(null),
            json!([]),
            json!("1.5"),
            json!("nan"),
            json!(true),
        ],
        "float_type",
        "Input should be a valid number",
    );
}

#[test]
fn booleans() {
    assert_kind(
        "b",
        &[json!(2), json!(2.0), json!("maybe")],
        "bool_parsing",
        "Input should be a valid boolean, unable to interpret input",
    );
    // FastAPI converts the last three.
    assert_kind(
        "b",
        &[
            json!(null),
            json!(1.5),
            json!([]),
            json!(1),
            json!(0.0),
            json!("yes"),
        ],
        "bool_type",
        "Input should be a valid boolean",
    );
}

#[test]
fn a_number_out_of_the_range_of_its_type() {
    assert_eq!(
        errors::<Outer>(r#"{"small":300,"s":1}"#),
        json!([
            {"type": "less_than_equal", "loc": ["body", "small"], "msg": "Input should be less than or equal to 255", "input": 300, "ctx": {"le": 255}},
            {"type": "string_type", "loc": ["body", "s"], "msg": "Input should be a valid string", "input": 1},
        ])
    );
    assert_eq!(
        errors::<Outer>(r#"{"small":-1}"#),
        json!([{"type": "greater_than_equal", "loc": ["body", "small"], "msg": "Input should be greater than or equal to 0", "input": -1, "ctx": {"ge": 0}}])
    );
    // Beyond every integer type, so read as a float.
    assert_eq!(
        errors::<Outer>(r#"{"i":1e30}"#)[0]["type"],
        "less_than_equal"
    );
}

#[test]
fn a_number_out_of_range_and_of_its_constraint_is_one_error() {
    // Beyond `i64` and over 10: only the constraint is reported.
    assert_eq!(
        errors::<Outer>(r#"{"c":9223372036854775808}"#),
        json!([{"type": "less_than_equal", "loc": ["body", "c"], "msg": "Input should be less than or equal to 10", "input": 9_223_372_036_854_775_808_u64, "ctx": {"le": 10}}])
    );
}

#[test]
fn nested_values_are_walked_in_the_order_of_the_schema() {
    assert_eq!(
        errors::<Outer>(r#"{"many":[1,{},{"b":true,"n":"q"}],"inner":{"b":"x"}}"#),
        json!([
            {"type": "bool_parsing", "loc": ["body", "inner", "b"], "msg": "Input should be a valid boolean, unable to interpret input", "input": "x"},
            {"type": "missing", "loc": ["body", "inner", "n"], "msg": "Field required", "input": {"b": "x"}},
            {"type": "model_attributes_type", "loc": ["body", "many", 0], "msg": "Input should be a valid dictionary or object to extract fields from", "input": 1},
            {"type": "missing", "loc": ["body", "many", 1, "b"], "msg": "Field required", "input": {}},
            {"type": "missing", "loc": ["body", "many", 1, "n"], "msg": "Field required", "input": {}},
            {"type": "int_parsing", "loc": ["body", "many", 2, "n"], "msg": "Input should be a valid integer, unable to parse string as an integer", "input": "q"},
        ])
    );
}

#[test]
fn a_nullable_struct_takes_null_and_a_required_one_does_not() {
    assert_eq!(errors::<Outer>(r#"{"inner":null}"#), json!([]));
    assert_eq!(
        errors::<Outer>(r#"{"inner":null,"req":null}"#),
        json!([{"type": "model_attributes_type", "loc": ["body", "req"], "msg": "Input should be a valid dictionary or object to extract fields from", "input": null}])
    );
}

#[test]
fn violated_constraints_are_reported_with_the_type_errors() {
    assert_eq!(
        errors::<Outer>(r#"{"c":11,"i":"x","oc":0,"cl":["a","bb",3]}"#),
        json!([
            {"type": "int_parsing", "loc": ["body", "i"], "msg": "Input should be a valid integer, unable to parse string as an integer", "input": "x"},
            {"type": "less_than_equal", "loc": ["body", "c"], "msg": "Input should be less than or equal to 10", "input": 11, "ctx": {"le": 10}},
            {"type": "string_too_short", "loc": ["body", "cl", 0], "msg": "String should have at least 2 characters", "input": "a", "ctx": {"min_length": 2}},
            {"type": "string_type", "loc": ["body", "cl", 2], "msg": "Input should be a valid string", "input": 3},
            {"type": "greater_than", "loc": ["body", "oc"], "msg": "Input should be greater than 0", "input": 0, "ctx": {"gt": 0.0}},
        ])
    );
}

#[test]
fn invalid_json_and_a_repeated_key_are_still_one_error() {
    assert_eq!(errors::<Inner>(r#"{"b":1,"#)[0]["type"], "json_invalid");
    let repeated = errors::<Inner>(r#"{"b":1,"b":2}"#);
    assert_eq!(repeated.as_array().unwrap().len(), 1);
    assert_eq!(repeated[0]["msg"], "duplicate field `b`");
}

#[test]
fn from_bytes_keeps_the_error_of_serde() {
    let error = Json::<Inner>::from_bytes(b"{}").unwrap_err();
    assert_eq!(error.details().len(), 1);
}

#[test]
fn at_most_a_thousand_errors_are_reported() {
    let body = |count: usize| serde_json::to_string(&vec![1; count]).unwrap();

    let all = errors::<Vec<String>>(&body(999));
    assert_eq!(all.as_array().unwrap().len(), 999);

    let first = errors::<Vec<String>>(&body(5000));
    assert_eq!(first.as_array().unwrap().len(), 1000);
    assert_eq!(first[999]["loc"], json!(["body", 999]));
}

/// A list where every node may hold the next one.
#[derive(Debug, Deserialize, Schema)]
#[allow(dead_code)]
struct Node {
    name: String,
    next: Option<Box<Node>>,
}

#[test]
fn a_recursive_type_is_walked_as_deep_as_the_body() {
    assert_eq!(
        errors::<Node>(r#"{"next":{"name":"a","next":{"name":1}}}"#),
        json!([
            {"type": "missing", "loc": ["body", "name"], "msg": "Field required", "input": {"next": {"name": "a", "next": {"name": 1}}}},
            {"type": "string_type", "loc": ["body", "next", "next", "name"], "msg": "Input should be a valid string", "input": 1},
        ])
    );
}

/// Documented as a plain string, but only `"red"` and `"blue"` are read.
#[derive(Debug)]
struct Color;

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "red" | "blue" => Ok(Color),
            other => Err(serde::de::Error::custom(format!("no color `{other}`"))),
        }
    }
}

impl Schema for Color {
    fn schema() -> JsonSchema {
        JsonSchema::String
    }
}

#[derive(Debug, Deserialize, Schema)]
#[allow(dead_code)]
struct Paint {
    color: Color,
    liters: f64,
}

#[test]
fn what_only_serde_refuses_is_reported_with_its_message() {
    let refused = json!({"type": "value_error", "loc": ["body", "color"], "msg": "no color `mud`", "input": "mud"});

    // The walk finds nothing: the error of serde alone, as in v1.
    assert_eq!(
        errors::<Paint>(r#"{"color":"mud","liters":1}"#),
        json!([refused])
    );
    // The walk finds something else: both.
    assert_eq!(
        errors::<Paint>(r#"{"color":"mud","liters":"x"}"#),
        json!([
            {"type": "float_parsing", "loc": ["body", "liters"], "msg": "Input should be a valid number, unable to parse string as a number", "input": "x"},
            refused,
        ])
    );
}

/// Never read, and documented as a reference that leads nowhere.
#[derive(Debug)]
struct Loop;

impl<'de> Deserialize<'de> for Loop {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom("never"))
    }
}

impl Schema for Loop {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Loop")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Loop", |_| {
            JsonSchema::nullable(JsonSchema::reference("Loop"))
        });
    }
}

/// Refers to a name nothing defines.
#[derive(Debug)]
struct Dangling;

impl<'de> Deserialize<'de> for Dangling {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom("never"))
    }
}

impl Schema for Dangling {
    fn schema() -> JsonSchema {
        JsonSchema::Object(ObjectSchema::new().optional("a", JsonSchema::reference("Nothing")))
    }
}

#[test]
fn a_reference_that_reaches_no_value_ends_the_walk() {
    assert_eq!(errors::<Loop>("1")[0]["msg"], "never");
    assert_eq!(errors::<Dangling>(r#"{"a":1}"#)[0]["msg"], "never");
}

#[test]
fn any_json_is_never_an_error_of_the_walk() {
    #[derive(Debug, Deserialize, Schema)]
    #[allow(dead_code)]
    struct Free {
        any: Value,
        n: i32,
    }

    let found = errors::<Free>(r#"{"any":{"x":[null]}}"#);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["loc"], json!(["body", "n"]));
}

/// Regressions found by the adversarial verification of step 15.
mod regressions {
    use super::*;
    use axum::response::IntoResponse;
    use http_body_util::BodyExt;

    #[derive(Debug, Deserialize, Schema)]
    #[allow(dead_code)]
    struct Mixed {
        single: Option<f32>,
        long: Option<i64>,
        s: String,
    }

    #[test]
    fn the_largest_f32_as_serde_json_writes_it_is_not_out_of_range() {
        let found = errors::<Mixed>(r#"{"single":3.4028235e38,"s":1}"#);
        assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
        assert_eq!(
            errors::<Mixed>(r#"{"single":1e39,"s":1}"#)[0]["type"],
            "less_than_equal"
        );
    }

    #[test]
    fn an_integer_just_below_i64_is_out_of_range() {
        for number in ["-9223372036854775809", "-9223372036854776000", "-1e30"] {
            let found = errors::<Mixed>(&format!(r#"{{"long":{number},"s":"a"}}"#));
            assert_eq!(found[0]["type"], "greater_than_equal", "{number}");
            assert_eq!(found[0]["ctx"], json!({"ge": i64::MIN}));
        }
    }

    /// A `u8` whose constraint allows more than the type.
    #[derive(Debug, Deserialize)]
    #[serde(transparent)]
    struct Wide(#[allow(dead_code)] u8);

    impl Schema for Wide {
        fn schema() -> JsonSchema {
            Constraints::new().le(1000).apply(u8::schema())
        }
    }

    /// An `i64` below 100.
    #[derive(Debug, Deserialize)]
    #[serde(transparent)]
    struct Below(#[allow(dead_code)] i64);

    impl Schema for Below {
        fn schema() -> JsonSchema {
            Constraints::new().lt(100).apply(i64::schema())
        }
    }

    #[test]
    fn the_narrower_of_the_type_and_the_constraint_is_reported() {
        let found = errors::<Vec<Wide>>("[2000]");
        assert_eq!(found[0]["ctx"], json!({"le": 255}), "{found}");
        // The bound of an integer stays an integer.
        let found = errors::<Vec<Below>>("[18446744073709551616]");
        assert!(
            found
                .as_array()
                .unwrap()
                .iter()
                .any(|error| error["ctx"] == json!({"lt": 100})),
            "{found}"
        );
    }

    #[test]
    fn a_huge_number_is_not_a_boolean_to_interpret() {
        for number in ["9223372036854775808", "1e30"] {
            let found = errors::<Outer>(&format!(r#"{{"b":{number}}}"#));
            assert_eq!(found[0]["type"], "bool_type", "{number}");
        }
    }

    /// Two types that claim one name.
    #[derive(Debug, Deserialize)]
    struct Clash {
        #[allow(dead_code)]
        a: first::Item,
        #[allow(dead_code)]
        b: second::Item,
    }

    mod first {
        #[derive(Debug, serde::Deserialize, fastapi_rust::Schema)]
        pub struct Item {
            #[allow(dead_code)]
            name: String,
        }
    }

    mod second {
        #[derive(Debug, serde::Deserialize, fastapi_rust::Schema)]
        pub struct Item {
            #[allow(dead_code)]
            qty: u8,
        }
    }

    impl Schema for Clash {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Clash")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("Clash", |definitions| {
                JsonSchema::Object(
                    ObjectSchema::new()
                        .required("a", definitions.schema_of::<first::Item>())
                        .required("b", definitions.schema_of::<second::Item>()),
                )
            });
        }
    }

    #[test]
    fn a_name_two_types_claim_is_not_walked() {
        let found = errors::<Clash>(r#"{"a":{"name":1},"b":{"qty":3}}"#);
        assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found[0]["loc"], json!(["body", "a", "name"]));
    }

    /// Every level lacks its name, and each error holds all that is below.
    #[tokio::test]
    async fn the_answer_to_a_deep_body_stays_small() {
        let zeros = vec!["0"; 500_000].join(",");
        let body = format!(
            "{}{{\"x\":[{zeros}]}}{}",
            r#"{"next":"#.repeat(100),
            "}".repeat(100)
        );
        let error = Json::<Node>::from_body(body.as_bytes()).unwrap_err();
        assert!(error.details().len() > 1);
        let response = error.into_response();
        let answer = response.into_body().collect().await.unwrap().to_bytes();
        assert!(answer.len() <= 5 << 20, "{} bytes", answer.len());
    }

    #[tokio::test]
    async fn the_answer_is_what_to_value_writes() {
        let body = r#"{"c":11,"i":"é\"","many":[1,{"b":null}],"inner":{}}"#;
        let error = Json::<Outer>::from_body(body.as_bytes()).unwrap_err();
        let expected = error.to_value().to_string();
        let response = error.into_response();
        let answer = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(answer, expected.as_bytes());
    }

    #[tokio::test]
    async fn one_error_is_reported_however_large_its_input() {
        let body = format!(r#"{{"x":"{}"}}"#, "a".repeat(6 << 20));
        let error = Json::<Inner>::from_body(body.as_bytes()).unwrap_err();
        assert_eq!(error.details().len(), 1);
    }
}
