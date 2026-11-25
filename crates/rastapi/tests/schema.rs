//! How Rust types describe themselves as JSON Schema, through the public API.
//!
//! Every test compares the exact serialized string, so the key order and the
//! number formatting are part of what is checked.

use rastapi::{JsonSchema, Schema};

/// Renders the schema of `T` as compact JSON text.
fn render<T: Schema>() -> String {
    T::schema().to_value().to_string()
}

#[test]
fn bool_is_a_boolean() {
    assert_eq!(render::<bool>(), r#"{"type":"boolean"}"#);
}

#[test]
fn i32_is_an_integer_with_int32_format() {
    assert_eq!(render::<i32>(), r#"{"type":"integer","format":"int32"}"#);
}

#[test]
fn i64_is_an_integer_with_int64_format() {
    assert_eq!(render::<i64>(), r#"{"type":"integer","format":"int64"}"#);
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
fn u64_is_a_non_negative_integer() {
    assert_eq!(render::<u64>(), r#"{"type":"integer","minimum":0}"#);
}

#[test]
fn usize_is_a_non_negative_integer() {
    assert_eq!(render::<usize>(), r#"{"type":"integer","minimum":0}"#);
}

#[test]
fn isize_is_an_integer_without_format_or_range() {
    assert_eq!(render::<isize>(), r#"{"type":"integer"}"#);
}

#[test]
fn f32_is_a_number_with_float_format() {
    assert_eq!(render::<f32>(), r#"{"type":"number","format":"float"}"#);
}

#[test]
fn f64_is_a_number_with_double_format() {
    assert_eq!(render::<f64>(), r#"{"type":"number","format":"double"}"#);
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
        r#"{"type":"array","items":{"type":"array","items":{"type":"integer","format":"int32"}}}"#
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
fn integer_bounds_outside_64_bits_still_render_as_numbers() {
    // `i128` bounds exist so that both `i64::MIN` and `u64::MAX` fit. A bound
    // outside both ranges cannot be written as a JSON integer by `serde_json`,
    // so it is rendered as the nearest floating point number instead.
    let schema = JsonSchema::Integer {
        format: None,
        minimum: Some(i128::MIN),
        maximum: Some(i128::from(u64::MAX)),
    };

    assert_eq!(
        schema.to_value().to_string(),
        r#"{"type":"integer","minimum":-1.7014118346046923e+38,"maximum":18446744073709551615}"#
    );
}
