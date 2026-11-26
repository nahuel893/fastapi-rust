//! Text parsing of parameter values (`FromParam`), through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use rastapi::{FromParam, JsonSchema, ParamError, Schema};
use serde_json::{Map, Value, json};

const INT_PARSING: &str = "Input should be a valid integer, unable to parse string as an integer";
const FLOAT_PARSING: &str = "Input should be a valid number, unable to parse string as a number";
const FINITE: &str = "Input should be a finite number";
const BOOL_PARSING: &str = "Input should be a valid boolean, unable to interpret input";

/// The `(kind, message, context)` of an error, for one-line comparisons.
fn parts(error: &ParamError) -> (&str, &str, Option<Value>) {
    (
        error.kind(),
        error.message(),
        error
            .context()
            .map(|context| Value::Object(context.clone())),
    )
}

/// A one-entry error context.
fn context(key: &str, value: Value) -> Value {
    Value::Object(Map::from_iter([(key.to_owned(), value)]))
}

fn int_error<T: FromParam + std::fmt::Debug>(text: &str) {
    let error = T::from_param(text).unwrap_err();
    assert_eq!(
        parts(&error),
        ("int_parsing", INT_PARSING, None),
        "{text:?}"
    );
}

fn below<T: FromParam + std::fmt::Debug>(text: &str, min: Value) {
    let error = T::from_param(text).unwrap_err();
    let message = format!("Input should be greater than or equal to {min}");
    assert_eq!(
        parts(&error),
        (
            "greater_than_equal",
            message.as_str(),
            Some(context("ge", min))
        ),
        "{text:?}"
    );
}

fn above<T: FromParam + std::fmt::Debug>(text: &str, max: Value) {
    let error = T::from_param(text).unwrap_err();
    let message = format!("Input should be less than or equal to {max}");
    assert_eq!(
        parts(&error),
        (
            "less_than_equal",
            message.as_str(),
            Some(context("le", max))
        ),
        "{text:?}"
    );
}

// Integers.

#[test]
fn integers_accept_digits_with_an_optional_sign() {
    assert_eq!(u32::from_param("42"), Ok(42));
    assert_eq!(u32::from_param("+1"), Ok(1));
    assert_eq!(u32::from_param("-0"), Ok(0));
    assert_eq!(i32::from_param("-17"), Ok(-17));
    assert_eq!(i64::from_param("007"), Ok(7));
    assert_eq!(
        u8::from_param("0000000000000000000000000000000000000000000255"),
        Ok(255)
    );
}

#[test]
fn integers_reject_text_that_is_not_plain_digits() {
    for text in [
        "", "+", "-", "abc", "1_000", " 1", "1 ", "1.0", "1e3", "0x10", "--1", "+-1", "١",
    ] {
        int_error::<u32>(text);
        int_error::<i64>(text);
    }
}

#[test]
fn every_integer_type_accepts_its_limits() {
    assert_eq!(i8::from_param("-128"), Ok(i8::MIN));
    assert_eq!(i8::from_param("127"), Ok(i8::MAX));
    assert_eq!(i16::from_param("-32768"), Ok(i16::MIN));
    assert_eq!(i16::from_param("32767"), Ok(i16::MAX));
    assert_eq!(i32::from_param(&i32::MIN.to_string()), Ok(i32::MIN));
    assert_eq!(i32::from_param(&i32::MAX.to_string()), Ok(i32::MAX));
    assert_eq!(i64::from_param(&i64::MIN.to_string()), Ok(i64::MIN));
    assert_eq!(i64::from_param(&i64::MAX.to_string()), Ok(i64::MAX));
    assert_eq!(isize::from_param(&isize::MIN.to_string()), Ok(isize::MIN));
    assert_eq!(isize::from_param(&isize::MAX.to_string()), Ok(isize::MAX));
    assert_eq!(u8::from_param("0"), Ok(0));
    assert_eq!(u8::from_param("255"), Ok(u8::MAX));
    assert_eq!(u16::from_param("65535"), Ok(u16::MAX));
    assert_eq!(u32::from_param("4294967295"), Ok(u32::MAX));
    assert_eq!(u64::from_param(&u64::MAX.to_string()), Ok(u64::MAX));
    assert_eq!(usize::from_param(&usize::MAX.to_string()), Ok(usize::MAX));
}

#[test]
fn one_past_each_limit_is_a_range_error() {
    below::<i8>("-129", json!(-128));
    above::<i8>("128", json!(127));
    below::<i16>("-32769", json!(-32768));
    above::<i16>("32768", json!(32767));
    below::<i32>("-2147483649", json!(i32::MIN));
    above::<i32>("2147483648", json!(i32::MAX));
    below::<i64>("-9223372036854775809", json!(i64::MIN));
    above::<i64>("9223372036854775808", json!(i64::MAX));
    below::<isize>(
        &(i128::try_from(isize::MIN).unwrap() - 1).to_string(),
        json!(isize::MIN),
    );
    above::<isize>(
        &(i128::try_from(isize::MAX).unwrap() + 1).to_string(),
        json!(isize::MAX),
    );
    below::<u8>("-1", json!(0));
    above::<u8>("256", json!(255));
    below::<u16>("-1", json!(0));
    above::<u16>("65536", json!(65535));
    below::<u32>("-1", json!(0));
    above::<u32>("4294967296", json!(u32::MAX));
    below::<u64>("-1", json!(0));
    above::<u64>("18446744073709551616", json!(u64::MAX));
    below::<usize>("-1", json!(0));
    above::<usize>(
        &(u128::try_from(usize::MAX).unwrap() + 1).to_string(),
        json!(usize::MAX),
    );
}

#[test]
fn numbers_longer_than_i128_are_range_errors_not_overflows() {
    let sixty = "1".repeat(60);
    above::<u32>(&sixty, json!(u32::MAX));
    above::<u64>(&format!("+{sixty}"), json!(u64::MAX));
    below::<i64>(&format!("-{sixty}"), json!(i64::MIN));
    below::<u8>(&format!("-{sixty}"), json!(0));
    // Past `u128::MAX` and `i128::MIN`.
    above::<i8>("340282366920938463463374607431768211456", json!(127));
    below::<i8>("-170141183460469231731687303715884105729", json!(-128));
}

#[test]
fn the_range_check_agrees_with_the_published_schema() {
    fn bounds<T: Schema>() -> (Option<i128>, Option<i128>) {
        match T::schema() {
            JsonSchema::Integer {
                minimum, maximum, ..
            } => (minimum, maximum),
            other => unreachable!("{other:?}"),
        }
    }
    fn check<T: FromParam + Schema + std::fmt::Debug>() {
        let (Some(min), Some(max)) = bounds::<T>() else {
            unreachable!("every integer type publishes both bounds")
        };
        assert!(T::from_param(&min.to_string()).is_ok());
        assert!(T::from_param(&max.to_string()).is_ok());
        assert_eq!(
            T::from_param(&(min - 1).to_string()).unwrap_err().kind(),
            "greater_than_equal"
        );
        assert_eq!(
            T::from_param(&(max + 1).to_string()).unwrap_err().kind(),
            "less_than_equal"
        );
    }
    check::<i8>();
    check::<i16>();
    check::<i32>();
    check::<i64>();
    check::<isize>();
    check::<u8>();
    check::<u16>();
    check::<u32>();
    check::<u64>();
    check::<usize>();
}

// Floats.

#[test]
fn floats_accept_what_rust_parses() {
    assert_eq!(f64::from_param("1.5"), Ok(1.5));
    assert_eq!(f64::from_param("-2"), Ok(-2.0));
    assert_eq!(f64::from_param("1e3"), Ok(1000.0));
    assert_eq!(f64::from_param("+.5"), Ok(0.5));
    assert_eq!(f32::from_param("0.25"), Ok(0.25));
    assert_eq!(f32::from_param("1e38"), Ok(1e38));
}

#[test]
fn floats_reject_text_that_is_not_a_number() {
    for text in ["", "abc", "1,5", " 1", "1_0", "0x1"] {
        for error in [
            f64::from_param(text).unwrap_err(),
            f32::from_param(text).unwrap_err(),
        ] {
            assert_eq!(
                parts(&error),
                ("float_parsing", FLOAT_PARSING, None),
                "{text:?}"
            );
        }
    }
}

#[test]
fn floats_reject_values_that_are_not_finite() {
    for text in ["nan", "NaN", "inf", "-inf", "infinity", "1e309"] {
        let error = f64::from_param(text).unwrap_err();
        assert_eq!(parts(&error), ("finite_number", FINITE, None), "{text:?}");
    }
    for text in ["nan", "inf", "1e39", "-1e39"] {
        let error = f32::from_param(text).unwrap_err();
        assert_eq!(parts(&error), ("finite_number", FINITE, None), "{text:?}");
    }
}

// Booleans.

#[test]
fn booleans_accept_pydantic_words_in_any_case() {
    for text in [
        "true", "TRUE", "True", "1", "on", "ON", "yes", "Yes", "t", "T", "y", "Y",
    ] {
        assert_eq!(bool::from_param(text), Ok(true), "{text:?}");
    }
    for text in [
        "false", "FALSE", "0", "off", "Off", "no", "NO", "f", "F", "n", "N",
    ] {
        assert_eq!(bool::from_param(text), Ok(false), "{text:?}");
    }
}

#[test]
fn booleans_reject_other_text() {
    for text in ["", "2", "maybe", " true", "truee", "00", "+1"] {
        let error = bool::from_param(text).unwrap_err();
        assert_eq!(
            parts(&error),
            ("bool_parsing", BOOL_PARSING, None),
            "{text:?}"
        );
    }
}

// Strings.

#[test]
fn strings_accept_anything() {
    for text in ["", "abc", " spaced ", "café", "1"] {
        assert_eq!(String::from_param(text), Ok(text.to_owned()));
    }
}

// The error type.

#[test]
fn a_param_error_can_be_built_for_your_own_types() {
    let mut context = Map::new();
    context.insert("pattern".to_owned(), json!("^[a-z]+$"));
    let error = ParamError::new("string_pattern_mismatch", "String should match pattern")
        .with_context("pattern", json!("^[a-z]+$"));

    assert_eq!(error.kind(), "string_pattern_mismatch");
    assert_eq!(error.message(), "String should match pattern");
    assert_eq!(error.context(), Some(&context));
    assert_eq!(error.to_string(), "String should match pattern");
}
