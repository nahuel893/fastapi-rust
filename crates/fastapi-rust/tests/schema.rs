//! How Rust types describe themselves as JSON Schema, through the public API.
//!
//! Every test compares the exact serialized string, so the key order and the
//! number formatting are part of what is checked.

use fastapi_rust::{JsonSchema, Schema};

/// Renders the schema of `T` as compact JSON text.
fn render<T: Schema>() -> String {
    T::schema().to_value().to_string()
}

#[test]
fn bool_is_a_boolean() {
    assert_eq!(render::<bool>(), r#"{"type":"boolean"}"#);
}

#[test]
fn i32_is_an_integer_with_int32_format_and_its_range() {
    assert_eq!(
        render::<i32>(),
        r#"{"type":"integer","format":"int32","minimum":-2147483648,"maximum":2147483647}"#
    );
}

#[test]
fn i64_is_an_integer_with_int64_format_and_its_range() {
    assert_eq!(
        render::<i64>(),
        r#"{"type":"integer","format":"int64","minimum":-9223372036854775808,"maximum":9223372036854775807}"#
    );
}

#[test]
fn i8_is_an_integer_with_its_range() {
    assert_eq!(
        render::<i8>(),
        r#"{"type":"integer","minimum":-128,"maximum":127}"#
    );
}

#[test]
fn i16_is_an_integer_with_its_range() {
    assert_eq!(
        render::<i16>(),
        r#"{"type":"integer","minimum":-32768,"maximum":32767}"#
    );
}

#[test]
fn u8_is_an_integer_with_its_range() {
    assert_eq!(
        render::<u8>(),
        r#"{"type":"integer","minimum":0,"maximum":255}"#
    );
}

#[test]
fn u16_is_an_integer_with_its_range() {
    assert_eq!(
        render::<u16>(),
        r#"{"type":"integer","minimum":0,"maximum":65535}"#
    );
}

#[test]
fn u32_is_an_integer_with_its_range() {
    assert_eq!(
        render::<u32>(),
        r#"{"type":"integer","minimum":0,"maximum":4294967295}"#
    );
}

#[test]
fn u64_is_an_integer_with_its_range() {
    assert_eq!(
        render::<u64>(),
        r#"{"type":"integer","minimum":0,"maximum":18446744073709551615}"#
    );
}

#[test]
fn usize_is_an_integer_with_the_range_of_this_platform() {
    let expected = format!(
        r#"{{"type":"integer","minimum":0,"maximum":{}}}"#,
        usize::MAX
    );

    assert_eq!(render::<usize>(), expected);
}

#[test]
fn isize_is_an_integer_with_the_range_of_this_platform() {
    let expected = format!(
        r#"{{"type":"integer","minimum":{},"maximum":{}}}"#,
        isize::MIN,
        isize::MAX
    );

    assert_eq!(render::<isize>(), expected);
}

#[test]
fn f32_is_a_number_with_float_format_and_its_finite_range() {
    assert_eq!(
        f32::schema(),
        JsonSchema::Number {
            format: Some("float"),
            minimum: Some(f64::from(f32::MIN)),
            maximum: Some(f64::from(f32::MAX)),
        }
    );
    assert_eq!(
        render::<f32>(),
        r#"{"type":"number","format":"float","minimum":-3.4028234663852886e+38,"maximum":3.4028234663852886e+38}"#
    );
}

#[test]
fn f64_is_a_number_with_double_format_and_its_finite_range() {
    assert_eq!(
        f64::schema(),
        JsonSchema::Number {
            format: Some("double"),
            minimum: Some(f64::MIN),
            maximum: Some(f64::MAX),
        }
    );
    assert_eq!(
        render::<f64>(),
        r#"{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308}"#
    );
}

#[test]
fn string_is_a_string() {
    assert_eq!(render::<String>(), r#"{"type":"string"}"#);
}

#[test]
fn vec_is_an_array_of_its_item_schema() {
    assert_eq!(
        render::<Vec<bool>>(),
        r#"{"type":"array","items":{"type":"boolean"}}"#
    );
}

#[test]
fn option_is_any_of_its_inner_schema_or_null() {
    assert_eq!(
        render::<Option<String>>(),
        r#"{"anyOf":[{"type":"string"},{"type":"null"}]}"#
    );
}

#[test]
fn vec_of_vec_nests_arrays() {
    assert_eq!(
        render::<Vec<Vec<i32>>>(),
        r#"{"type":"array","items":{"type":"array","items":{"type":"integer","format":"int32","minimum":-2147483648,"maximum":2147483647}}}"#
    );
}

#[test]
fn vec_of_option_has_nullable_items() {
    assert_eq!(
        render::<Vec<Option<String>>>(),
        r#"{"type":"array","items":{"anyOf":[{"type":"string"},{"type":"null"}]}}"#
    );
}

#[test]
fn option_of_vec_is_a_nullable_array() {
    assert_eq!(
        render::<Option<Vec<u8>>>(),
        r#"{"anyOf":[{"type":"array","items":{"type":"integer","minimum":0,"maximum":255}},{"type":"null"}]}"#
    );
}

#[test]
fn option_of_option_is_the_same_as_option() {
    assert_eq!(<Option<Option<bool>>>::schema(), <Option<bool>>::schema());
    assert_eq!(
        render::<Option<Option<bool>>>(),
        r#"{"anyOf":[{"type":"boolean"},{"type":"null"}]}"#
    );
}

#[test]
fn nullable_twice_is_the_same_as_nullable_once() {
    let once = JsonSchema::nullable(JsonSchema::String);
    let twice = JsonSchema::nullable(JsonSchema::nullable(JsonSchema::String));

    assert_eq!(twice, once);
    assert_eq!(
        twice.to_value().to_string(),
        r#"{"anyOf":[{"type":"string"},{"type":"null"}]}"#
    );
}

#[test]
fn nested_nullable_built_by_hand_renders_null_once() {
    // The variant is public, so a caller can bypass `JsonSchema::nullable`.
    // Rendering must still not repeat the `null` alternative.
    let nested = JsonSchema::Nullable(Box::new(JsonSchema::Nullable(Box::new(
        JsonSchema::Boolean,
    ))));

    assert_eq!(
        nested.to_value().to_string(),
        r#"{"anyOf":[{"type":"boolean"},{"type":"null"}]}"#
    );
}

#[test]
fn nullable_normalizes_a_nested_nullable_built_by_hand() {
    let nested = JsonSchema::Nullable(Box::new(JsonSchema::Nullable(Box::new(
        JsonSchema::Boolean,
    ))));

    assert_eq!(
        JsonSchema::nullable(nested),
        JsonSchema::nullable(JsonSchema::Boolean)
    );
}

#[test]
fn integer_renders_format_before_bounds() {
    let schema = JsonSchema::Integer {
        format: Some("int32"),
        minimum: Some(-1),
        maximum: Some(1),
    };

    assert_eq!(
        schema.to_value().to_string(),
        r#"{"type":"integer","format":"int32","minimum":-1,"maximum":1}"#
    );
}

#[test]
fn number_without_format_or_bounds_is_a_plain_number() {
    let schema = JsonSchema::Number {
        format: None,
        minimum: None,
        maximum: None,
    };

    assert_eq!(schema.to_value().to_string(), r#"{"type":"number"}"#);
}

#[test]
fn number_bounds_are_rendered_and_non_finite_ones_omitted() {
    let bounded = JsonSchema::Number {
        format: None,
        minimum: Some(-0.5),
        maximum: Some(2.0),
    };
    let not_finite = JsonSchema::Number {
        format: None,
        minimum: Some(f64::NEG_INFINITY),
        maximum: Some(f64::NAN),
    };

    assert_eq!(
        bounded.to_value().to_string(),
        r#"{"type":"number","minimum":-0.5,"maximum":2.0}"#
    );
    assert_eq!(not_finite.to_value().to_string(), r#"{"type":"number"}"#);
}

#[test]
fn minimum_below_64_bits_is_omitted_and_maximum_is_kept() {
    // `serde_json` cannot write this bound exactly. Omitting it keeps the
    // schema truthful: it may accept more, but never rejects a valid value.
    let schema = JsonSchema::Integer {
        format: None,
        minimum: Some(i128::from(i64::MIN) - 1),
        maximum: Some(5),
    };

    assert_eq!(
        schema.to_value().to_string(),
        r#"{"type":"integer","maximum":5}"#
    );
}

#[test]
fn maximum_above_64_bits_is_omitted_and_minimum_is_kept() {
    let schema = JsonSchema::Integer {
        format: None,
        minimum: Some(0),
        maximum: Some(i128::from(u64::MAX) + 1),
    };

    assert_eq!(
        schema.to_value().to_string(),
        r#"{"type":"integer","minimum":0}"#
    );
}

#[test]
fn bounds_at_the_edges_of_64_bits_are_written_exactly() {
    let schema = JsonSchema::Integer {
        format: None,
        minimum: Some(i128::from(i64::MIN)),
        maximum: Some(i128::from(u64::MAX)),
    };

    assert_eq!(
        schema.to_value().to_string(),
        r#"{"type":"integer","minimum":-9223372036854775808,"maximum":18446744073709551615}"#
    );
}

#[test]
fn non_finite_floats_serialize_as_null() {
    // Pins the `serde_json` behavior the "Known gaps" note in the docs relies
    // on: these values have no JSON number, so `{"type":"number"}` does not
    // describe them.
    assert_eq!(serde_json::to_string(&f64::NAN).unwrap(), "null");
    assert_eq!(serde_json::to_string(&f64::INFINITY).unwrap(), "null");
    assert_eq!(serde_json::to_string(&f32::NEG_INFINITY).unwrap(), "null");
}

/// Object and reference schemas (step 6).
mod objects {
    use fastapi_rust::{JsonSchema, ObjectSchema, Schema};

    #[test]
    fn an_object_lists_its_properties_in_declaration_order_then_the_required_ones() {
        let schema = JsonSchema::Object(
            ObjectSchema::new()
                .required("name", String::schema())
                .optional("tags", <Vec<String>>::schema())
                .required("price", bool::schema()),
        );

        assert_eq!(
            schema.to_value().to_string(),
            r#"{"type":"object","properties":{"name":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}},"price":{"type":"boolean"}},"required":["name","price"]}"#
        );
    }

    #[test]
    fn an_object_without_required_properties_omits_required() {
        let schema = JsonSchema::Object(ObjectSchema::new().optional("note", String::schema()));

        assert_eq!(
            schema.to_value().to_string(),
            r#"{"type":"object","properties":{"note":{"type":"string"}}}"#
        );
    }

    #[test]
    fn an_object_without_properties_has_empty_properties() {
        assert_eq!(
            JsonSchema::Object(ObjectSchema::new())
                .to_value()
                .to_string(),
            r#"{"type":"object","properties":{}}"#
        );
    }

    #[test]
    fn declaring_a_property_again_replaces_it_in_its_first_position() {
        let schema = JsonSchema::Object(
            ObjectSchema::new()
                .required("a", String::schema())
                .required("b", String::schema())
                .optional("a", bool::schema()),
        );

        assert_eq!(
            schema.to_value().to_string(),
            r#"{"type":"object","properties":{"a":{"type":"boolean"},"b":{"type":"string"}},"required":["b"]}"#
        );
    }

    #[test]
    fn object_schemas_with_the_same_properties_are_equal() {
        let one = ObjectSchema::new().required("a", String::schema());
        let two = ObjectSchema::new().required("a", String::schema());

        assert_eq!(one, two);
        assert_ne!(one, ObjectSchema::new().optional("a", String::schema()));
    }

    #[test]
    fn a_reference_points_into_the_components() {
        let schema = JsonSchema::reference("Item");

        assert_eq!(schema, JsonSchema::Ref("Item".to_owned()));
        assert_eq!(
            schema.to_value().to_string(),
            r##"{"$ref":"#/components/schemas/Item"}"##
        );
    }

    #[test]
    fn references_nest_like_any_other_schema() {
        let schema = JsonSchema::Array {
            items: Box::new(JsonSchema::nullable(JsonSchema::reference("Node"))),
        };

        assert_eq!(
            schema.to_value().to_string(),
            r##"{"type":"array","items":{"anyOf":[{"$ref":"#/components/schemas/Node"},{"type":"null"}]}}"##
        );
    }
}

#[test]
fn a_json_value_is_the_empty_schema() {
    assert_eq!(serde_json::Value::schema(), JsonSchema::Any);
    assert_eq!(render::<serde_json::Value>(), "{}");
}

#[test]
fn str_and_references_have_the_schema_of_what_they_point_to() {
    assert_eq!(<str as Schema>::schema(), JsonSchema::String);
    assert_eq!(render::<&'static str>(), r#"{"type":"string"}"#);
    assert_eq!(render::<&Vec<u8>>(), render::<Vec<u8>>());
    assert_eq!(
        render::<Vec<&str>>(),
        r#"{"type":"array","items":{"type":"string"}}"#
    );
}

#[test]
fn a_reference_registers_the_definitions_of_what_it_points_to() {
    use fastapi_rust::{Definitions, ObjectSchema};

    /// `struct Point { x: i32 }`
    struct Point;

    impl Schema for Point {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Point")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("Point", |definitions| {
                JsonSchema::Object(
                    ObjectSchema::new().required("x", definitions.schema_of::<i32>()),
                )
            });
        }
    }

    let mut definitions = Definitions::new();
    let schema = definitions.schema_of::<&Point>();

    assert_eq!(schema, JsonSchema::reference("Point"));
    let names: Vec<String> = definitions
        .finish()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["Point"]);
}
