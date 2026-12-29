//! A number of a JSON body beyond the range of an `f32` is an error, as it is
//! in a parameter: `serde` reads it as an infinity.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use fastapi_rust::{
    At, Constraints, Definitions, ErrorDetail, Json, JsonSchema, ObjectSchema, Schema,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Schema)]
struct Reading {
    value: f32,
    #[serde(default)]
    more: Vec<Option<f32>>,
}

/// The `detail` list `body` is refused with as a `T`.
fn errors<T: serde::de::DeserializeOwned + Schema + std::fmt::Debug>(body: &str) -> Value {
    Json::<T>::from_body(body.as_bytes())
        .unwrap_err()
        .to_value()["detail"]
        .clone()
}

fn above(loc: &Value, input: &Value) -> Value {
    json!({
        "type": "less_than_equal",
        "loc": loc,
        "msg": "Input should be less than or equal to 3.4028234663852886e+38",
        "input": input,
        "ctx": {"le": f64::from(f32::MAX)},
    })
}

#[test]
fn a_number_beyond_f32_is_out_of_range() {
    assert_eq!(
        errors::<Reading>(r#"{"value":1e39}"#),
        json!([above(&json!(["body", "value"]), &json!(1e39))])
    );
    let below = errors::<Reading>(r#"{"value":-1e39}"#);
    assert_eq!(below[0]["type"], "greater_than_equal");
    assert_eq!(below[0]["ctx"], json!({"ge": f64::from(f32::MIN)}));
}

#[test]
fn every_number_beyond_f32_is_reported_where_it_is() {
    assert_eq!(
        errors::<Reading>(r#"{"value":1e39,"more":[1,null,1e40]}"#),
        json!([
            above(&json!(["body", "value"]), &json!(1e39)),
            above(&json!(["body", "more", 2]), &json!(1e40)),
        ])
    );
    assert_eq!(
        errors::<f32>("1e39"),
        json!([above(&json!(["body"]), &json!(1e39))])
    );
}

#[test]
fn the_answer_is_the_one_a_body_with_another_error_gets() {
    let alone = errors::<Reading>(r#"{"value":1e39}"#);
    let with_another = errors::<Reading>(r#"{"value":1e39,"more":1}"#);
    assert_eq!(alone[0], with_another[0]);
}

#[test]
fn the_edges_of_f32_are_accepted() {
    for number in [
        "3.4028235e38",
        "-3.4028235e38",
        "3.4028234663852886e38",
        "0",
        "1e-50",
    ] {
        let Json(read) =
            Json::<Reading>::from_body(format!(r#"{{"value":{number}}}"#).as_bytes()).unwrap();
        assert!(read.value.is_finite(), "{number}");
    }
}

fn no_limit() -> f32 {
    f32::INFINITY
}

#[derive(Debug, Deserialize, Schema)]
struct Limited {
    #[serde(default = "no_limit")]
    limit: f32,
    other: f32,
}

#[test]
fn an_infinite_default_is_not_an_error_of_the_body() {
    let Json(read) = Json::<Limited>::from_body(br#"{"other":1}"#).unwrap();
    assert!(read.limit.is_infinite());
    assert_eq!(read.other.to_bits(), 1_f32.to_bits());

    // An error elsewhere is still the only one reported.
    assert_eq!(
        errors::<Limited>(r#"{"other":1e39}"#),
        json!([above(&json!(["body", "other"]), &json!(1e39))])
    );
}

/// `x: f32` above 0, and `y: f32` from 0 to 10, checked by hand.
#[derive(Debug, Deserialize)]
struct Checked {
    x: f32,
    y: f32,
}

impl Checked {
    fn x_rules() -> Constraints {
        Constraints::new().gt(0)
    }

    fn y_rules() -> Constraints {
        Constraints::new().ge(0).le(10)
    }
}

impl Schema for Checked {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Checked")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Checked", |definitions| {
            let x = Self::x_rules().apply(definitions.schema_of::<f32>());
            let y = Self::y_rules().apply(definitions.schema_of::<f32>());
            JsonSchema::Object(ObjectSchema::new().required("x", x).required("y", y))
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::x_rules().check(&self.x, at.key("x"), errors);
        Self::y_rules().check(&self.y, at.key("y"), errors);
    }
}

#[test]
fn a_constrained_f32_is_checked_against_its_range_too() {
    // `gt(0)` alone lets an infinity through.
    assert_eq!(
        errors::<Checked>(r#"{"x":1e39,"y":1}"#),
        json!([above(&json!(["body", "x"]), &json!(1e39))])
    );
    // Both bounds are broken; the tighter one is the one published.
    let found = errors::<Checked>(r#"{"x":1,"y":1e39}"#);
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["ctx"], json!({"le": 10.0}));
}
