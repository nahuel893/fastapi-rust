//! The `Params` core and `Parameter` defaults, through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use rastapi::{Operation, Parameter, ParameterLocation, Schema};
use serde_json::json;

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
