//! The 422 validation error body, through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use fastapi_rust::{ErrorDetail, FromParam, Loc, LocSegment, ValidationError};
use http_body_util::BodyExt;
use serde_json::{Map, json};

/// Turns the error into its HTTP response and returns the status, the
/// content type and the body text.
async fn respond(error: ValidationError) -> (StatusCode, String, String) {
    let response = error.into_response();
    let status = response.status();
    let content_type = response.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .to_owned();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        content_type,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

fn path_loc(name: &str) -> Loc {
    Loc::new().key("path").key(name)
}

#[tokio::test]
async fn one_error_is_a_422_with_fastapi_s_body() {
    let error = ValidationError::new(ErrorDetail::new(
        "int_parsing",
        path_loc("id"),
        "Input should be a valid integer, unable to parse string as an integer",
        "abc",
    ));

    let (status, content_type, body) = respond(error).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(content_type, "application/json");
    assert_eq!(
        body,
        r#"{"detail":[{"type":"int_parsing","loc":["path","id"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"abc"}]}"#
    );
}

#[tokio::test]
async fn several_errors_keep_their_order_and_ctx_appears_only_when_present() {
    let range = u8::from_param("300").unwrap_err();
    let mut error = ValidationError::new(ErrorDetail::from_param(path_loc("a"), "300", &range));
    error.push(ErrorDetail::new(
        "bool_parsing",
        path_loc("b"),
        "Input should be a valid boolean, unable to interpret input",
        "maybe",
    ));

    let (status, _, body) = respond(error).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        concat!(
            r#"{"detail":["#,
            r#"{"type":"less_than_equal","loc":["path","a"],"msg":"Input should be less than or equal to 255","input":"300","ctx":{"le":255}},"#,
            r#"{"type":"bool_parsing","loc":["path","b"],"msg":"Input should be a valid boolean, unable to interpret input","input":"maybe"}"#,
            r#"]}"#
        )
    );
}

#[tokio::test]
async fn an_index_renders_as_a_number_and_a_key_as_a_string() {
    let mut ctx = Map::new();
    ctx.insert("ge".to_owned(), json!(0));
    let error = ValidationError::new(
        ErrorDetail::new(
            "greater_than_equal",
            Loc::new().key("body").key("items").index(2).key("0"),
            "Input should be greater than or equal to 0",
            -1,
        )
        .with_ctx(ctx),
    );

    let (_, _, body) = respond(error).await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"greater_than_equal","loc":["body","items",2,"0"],"msg":"Input should be greater than or equal to 0","input":-1,"ctx":{"ge":0}}]}"#
    );
}

#[test]
fn an_empty_ctx_is_left_out() {
    let detail = ErrorDetail::new("custom", path_loc("id"), "msg", "x").with_ctx(Map::new());

    assert_eq!(detail.ctx(), None);
    assert_eq!(
        detail.to_value().to_string(),
        r#"{"type":"custom","loc":["path","id"],"msg":"msg","input":"x"}"#
    );
}

#[test]
fn a_validation_error_is_never_empty() {
    assert!(ValidationError::from_details(Vec::new()).is_none());

    let detail = ErrorDetail::new("missing", path_loc("id"), "Field required", json!(null));
    let error = ValidationError::from_details(vec![detail.clone(), detail.clone()]).unwrap();

    assert_eq!(error.details(), [detail.clone(), detail]);
}

#[test]
fn the_parts_of_a_detail_are_readable() {
    let range = i8::from_param("-200").unwrap_err();
    let detail = ErrorDetail::from_param(path_loc("x"), "-200", &range);

    assert_eq!(detail.kind(), "greater_than_equal");
    assert_eq!(
        detail.loc().segments(),
        [
            LocSegment::Key("path".to_owned()),
            LocSegment::Key("x".to_owned())
        ]
    );
    assert_eq!(
        detail.msg(),
        "Input should be greater than or equal to -128"
    );
    assert_eq!(detail.input(), &json!("-200"));
    assert_eq!(detail.ctx().unwrap()["ge"], -128);
}

#[test]
fn a_loc_resolves_to_the_value_it_points_at() {
    let value = json!({"path": {"id": "abc"}, "body": {"items": [10, {"name": "x"}]}});

    assert_eq!(path_loc("id").resolve(&value), Some(&json!("abc")));
    assert_eq!(
        Loc::new()
            .key("body")
            .key("items")
            .index(1)
            .key("name")
            .resolve(&value),
        Some(&json!("x"))
    );
    assert_eq!(Loc::new().resolve(&value), Some(&value));
    assert_eq!(
        Loc::new().key("body").key("items").index(2).resolve(&value),
        None
    );
    assert_eq!(Loc::new().key("body").index(0).resolve(&value), None);
    assert_eq!(
        Loc::new().key("body").key("items").key("0").resolve(&value),
        None
    );
    assert_eq!(path_loc("id").key("more").resolve(&value), None);
}

#[test]
fn a_loc_renders_as_a_json_array() {
    let loc: Loc = [LocSegment::Key("query".to_owned()), LocSegment::Index(3)]
        .into_iter()
        .collect();

    assert_eq!(loc.to_value(), json!(["query", 3]));
}

// Property tests. Each one checks, on random inputs, the statement of the Lean
// theorem of the same name in `proofs/FastapiRustProofs/ErrorLoc.lean`.

mod properties {
    use fastapi_rust::{Loc, LocSegment};
    use proptest::prelude::*;
    use serde_json::Value;

    /// Keys and indexes from a small alphabet, so that locations often
    /// exist in the generated values.
    fn segment() -> impl Strategy<Value = LocSegment> {
        prop_oneof![
            "[abc]".prop_map(LocSegment::Key),
            (0usize..3).prop_map(LocSegment::Index),
        ]
    }

    fn loc() -> impl Strategy<Value = Vec<LocSegment>> {
        prop::collection::vec(segment(), 0..4)
    }

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            "[a-z]{0,3}".prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 32, 3, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Array),
                prop::collection::vec(("[abc]", inner), 0..3)
                    .prop_map(|fields| Value::Object(fields.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Mirrors the Lean theorem `resolve_append`: resolving `a ++ b` is
        /// resolving `a` and then `b` inside the result.
        #[test]
        fn resolve_append(v in value(), a in loc(), b in loc()) {
            let joined: Loc = a.iter().chain(&b).cloned().collect();
            let a: Loc = a.into_iter().collect();
            let b: Loc = b.into_iter().collect();

            prop_assert_eq!(joined.resolve(&v), a.resolve(&v).and_then(|w| b.resolve(w)));
        }
    }
}
