//! `Json<T>`: the JSON request body and response, through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::IntoResponse;
use fastapi_rust::{Definitions, FastApi, Json, JsonSchema, ObjectSchema, Schema};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;

/// The FastAPI tutorial's `Item`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
    #[serde(default)]
    tags: Vec<String>,
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .required("price", definitions.schema_of::<f64>())
                    .optional("tags", definitions.schema_of::<Vec<String>>()),
            )
        });
    }
}

/// A body with nested values, to check `loc` paths.
#[derive(Debug, Deserialize)]
struct Order {
    #[allow(dead_code)]
    items: Vec<Item>,
}

impl Schema for Order {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Order")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Order", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().required("items", definitions.schema_of::<Vec<Item>>()),
            )
        });
    }
}

/// A field whose JSON name holds a backtick, the character serde's
/// "missing field" message quotes names with.
#[derive(Debug, Deserialize)]
struct Odd {
    #[allow(dead_code)]
    #[serde(rename = "a`b")]
    field: u8,
}

impl Schema for Odd {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Odd")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Odd", |definitions| {
            JsonSchema::Object(ObjectSchema::new().required("a`b", definitions.schema_of::<u8>()))
        });
    }
}

async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

async fn create_order(Json(_): Json<Order>) -> &'static str {
    "ok"
}

async fn create_odd(Json(_): Json<Odd>) -> &'static str {
    "ok"
}

fn app() -> FastApi {
    FastApi::new()
        .post("/items", create_item)
        .post("/orders", create_order)
        .post("/odd", create_odd)
}

/// Sends one request in-process and returns what came back.
async fn send_to(
    router: axum::Router,
    path: &str,
    content_type: Option<&str>,
    body: impl Into<Body>,
) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::post(path);
    if let Some(content_type) = content_type {
        request = request.header(header::CONTENT_TYPE, content_type);
    }
    let response = router
        .oneshot(request.body(body.into()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn send(
    path: &str,
    content_type: Option<&str>,
    body: &str,
) -> (StatusCode, HeaderMap, String) {
    send_to(
        app().into_router().unwrap(),
        path,
        content_type,
        body.to_owned(),
    )
    .await
}

async fn post_json(path: &str, body: &str) -> (StatusCode, String) {
    let (status, _, body) = send(path, Some("application/json"), body).await;
    (status, body)
}

/// The `detail` list of a 422 answer, checking its status and headers.
async fn detail(path: &str, body: &str) -> Value {
    let (status, headers, body) = send(path, Some("application/json"), body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    serde_json::from_str::<Value>(&body).unwrap()["detail"].clone()
}

// Row: valid body.

#[tokio::test]
async fn a_valid_body_is_read_and_answered() {
    let (status, body) = post_json(
        "/items",
        r#"{"name":"Widget","price":9.99,"tags":["a","b"]}"#,
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"name":"Widget","price":9.99,"tags":["a","b"]}"#);
}

#[tokio::test]
async fn an_optional_property_may_be_left_out() {
    let (status, body) = post_json("/items", r#"{"name":"Widget","price":1}"#).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"name":"Widget","price":1.0,"tags":[]}"#);
}

/// Counts how many times it is deserialized.
#[derive(Debug)]
struct Counted;

static DESERIALIZED: AtomicUsize = AtomicUsize::new(0);

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        DESERIALIZED.fetch_add(1, Ordering::SeqCst);
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| Counted)
    }
}

impl Schema for Counted {
    fn schema() -> JsonSchema {
        JsonSchema::String
    }
}

#[tokio::test]
async fn a_valid_body_is_deserialized_once() {
    let router = FastApi::new()
        .post("/counted", |_: Json<Counted>| async { "" })
        .into_router()
        .unwrap();

    let (status, _, _) = send_to(
        router,
        "/counted",
        Some("application/json"),
        r#"{"a":[1,2]}"#,
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(DESERIALIZED.load(Ordering::SeqCst), 1);
}

// Row: `Content-Type`.

#[tokio::test]
async fn json_media_types_with_parameters_suffixes_or_capitals_are_accepted() {
    for content_type in [
        "application/json",
        "application/json; charset=utf-8",
        "application/vnd.api+json",
        "Application/JSON",
    ] {
        let (status, _, body) = send(
            "/items",
            Some(content_type),
            r#"{"name":"Widget","price":1}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{content_type}: {body}");
    }
}

#[tokio::test]
async fn a_missing_or_other_content_type_is_415() {
    for content_type in [
        None,
        Some("text/plain"),
        Some("application/jsonx"),
        Some("application/x-www-form-urlencoded"),
        Some("json"),
        Some(""),
    ] {
        let (status, headers, body) =
            send("/items", content_type, r#"{"name":"W","price":1}"#).await;

        assert_eq!(
            status,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{content_type:?}"
        );
        assert_eq!(headers[header::CONTENT_TYPE], "application/json");
        assert_eq!(
            body,
            r#"{"detail":"Expected request with `Content-Type: application/json`"}"#
        );
    }
}

#[tokio::test]
async fn a_content_type_that_is_not_text_is_415() {
    let router = app().into_router().unwrap();
    let request = Request::post("/items")
        .header(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_bytes(b"application/json\xff").unwrap(),
        )
        .body(Body::from("{}"))
        .unwrap();

    let response = router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn an_empty_body_without_content_type_is_415() {
    let (status, _, _) = send("/items", None, "").await;

    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

// Row: empty body.

#[tokio::test]
async fn an_empty_body_is_a_missing_body() {
    assert_eq!(
        detail("/items", "").await,
        json!([{"type": "missing", "loc": ["body"], "msg": "Field required", "input": null}])
    );
}

// Row: not JSON.

#[tokio::test]
async fn a_syntax_error_is_json_invalid_at_its_byte_offset() {
    assert_eq!(
        detail("/items", r#"{"name":}"#).await,
        json!([{
            "type": "json_invalid",
            "loc": ["body", 8],
            "msg": "JSON decode error",
            "input": {},
            "ctx": {"error": "expected value at line 1 column 9"}
        }])
    );
}

#[tokio::test]
async fn the_byte_offset_counts_the_lines_before_the_error() {
    assert_eq!(
        detail("/items", "{\n  \"name\": }").await[0]["loc"],
        json!(["body", 12])
    );
}

#[tokio::test]
async fn the_byte_offset_counts_bytes_not_characters() {
    // "é" is two bytes.
    assert_eq!(
        detail("/items", "{\"é\": }").await[0]["loc"],
        json!(["body", 7])
    );
}

#[tokio::test]
async fn a_premature_end_is_json_invalid_at_the_end_of_the_body() {
    assert_eq!(
        detail("/items", r#"{"name":"#).await,
        json!([{
            "type": "json_invalid",
            "loc": ["body", 8],
            "msg": "JSON decode error",
            "input": {},
            "ctx": {"error": "EOF while parsing a value at line 1 column 8"}
        }])
    );
}

#[tokio::test]
async fn trailing_characters_are_json_invalid() {
    let detail = detail("/items", r#"{"name":"W","price":1} x"#).await;

    assert_eq!(detail[0]["type"], "json_invalid");
    assert_eq!(detail[0]["loc"], json!(["body", 23]));
}

#[tokio::test]
async fn a_syntax_error_after_a_shape_error_is_still_json_invalid() {
    // The price is of the wrong type before the JSON breaks: the JSON error
    // wins, as in FastAPI, which decodes the JSON before validating it.
    let detail = detail("/items", r#"{"price":"x","#).await;

    assert_eq!(detail.as_array().unwrap().len(), 1);
    assert_eq!(detail[0]["type"], "json_invalid");
}

#[tokio::test]
async fn whitespace_only_is_json_invalid_not_missing() {
    assert_eq!(detail("/items", "  ").await[0]["type"], "json_invalid");
}

// Row: a required field absent.

#[tokio::test]
async fn a_missing_field_is_located_at_the_field_with_the_object_as_input() {
    assert_eq!(
        detail("/items", r#"{"price":1}"#).await,
        json!([{"type": "missing", "loc": ["body", "name"], "msg": "Field required", "input": {"price": 1}}])
    );
}

#[tokio::test]
async fn a_missing_field_in_a_nested_value_is_located_by_its_path() {
    assert_eq!(
        detail(
            "/orders",
            r#"{"items":[{"name":"a","price":1},{"price":2}]}"#
        )
        .await,
        json!([{"type": "missing", "loc": ["body", "items", 1, "name"], "msg": "Field required", "input": {"price": 2}}])
    );
}

#[tokio::test]
async fn a_missing_field_whose_name_has_a_backtick_is_recognized() {
    assert_eq!(
        detail("/odd", "{}").await,
        json!([{"type": "missing", "loc": ["body", "a`b"], "msg": "Field required", "input": {}}])
    );
}

// Row: anything else of the wrong shape.

#[tokio::test]
async fn a_value_of_the_wrong_type_is_reported_at_its_path() {
    assert_eq!(
        detail("/items", r#"{"name":"W","price":"cheap"}"#).await,
        json!([{
            "type": "float_parsing",
            "loc": ["body", "price"],
            "msg": "Input should be a valid number, unable to parse string as a number",
            "input": "cheap"
        }])
    );
}

#[tokio::test]
async fn a_wrong_item_in_a_nested_list_is_located_by_its_index() {
    assert_eq!(
        detail(
            "/orders",
            r#"{"items":[{"name":"a","price":1,"tags":["x",7]}]}"#
        )
        .await,
        json!([{
            "type": "string_type",
            "loc": ["body", "items", 0, "tags", 1],
            "msg": "Input should be a valid string",
            "input": 7
        }])
    );
}

#[tokio::test]
async fn a_body_of_the_wrong_kind_is_reported_at_the_body() {
    assert_eq!(
        detail("/items", r#""text""#).await,
        json!([{
            "type": "model_attributes_type",
            "loc": ["body"],
            "msg": "Input should be a valid dictionary or object to extract fields from",
            "input": "text"
        }])
    );
}

#[tokio::test]
async fn a_struct_may_be_sent_as_an_array_of_its_fields() {
    // A known difference from FastAPI: serde reads a struct from an array
    // of its fields, in order. An array it refuses gets FastAPI's answer.
    assert_eq!(
        detail("/items", "[1]").await,
        json!([{
            "type": "model_attributes_type",
            "loc": ["body"],
            "msg": "Input should be a valid dictionary or object to extract fields from",
            "input": [1]
        }])
    );
    assert_eq!(post_json("/items", r#"["W", 2.5]"#).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_duplicate_field_is_a_value_error() {
    let detail = detail("/items", r#"{"name":"a","name":"b","price":1}"#).await;

    assert_eq!(
        detail,
        json!([{
            "type": "value_error",
            "loc": ["body", "name"],
            "msg": "duplicate field `name`",
            "input": "a",
        }])
    );
}

// Row: body over the limit.

#[tokio::test]
async fn a_body_over_the_default_limit_is_413() {
    let body = format!(r#"{{"name":"{}","price":1}}"#, "x".repeat(2 * 1024 * 1024));

    let (status, _, _) = send("/items", Some("application/json"), &body).await;

    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn a_body_over_a_configured_limit_is_413() {
    let router = app().into_router().unwrap().layer(DefaultBodyLimit::max(8));

    let (status, _, _) = send_to(
        router,
        "/items",
        Some("application/json"),
        r#"{"name":"Widget","price":1}"#,
    )
    .await;

    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

// Row: OpenAPI and components.

#[tokio::test]
async fn the_body_is_documented_with_its_schema_and_a_422_answer() {
    let router = FastApi::new()
        .post("/items", create_item)
        .into_router()
        .unwrap();
    let request = Request::get("/openapi.json").body(Body::empty()).unwrap();
    let response = router.oneshot(request).await.unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let document: Value = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(
        document["paths"]["/items"]["post"],
        json!({
            "requestBody": {
                "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Item"}}},
                "required": true
            },
            "responses": {
                "200": {
                    "description": "Successful Response",
                    "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Item"}}}
                },
                "422": {"description": "Validation Error"}
            }
        })
    );
    assert_eq!(
        document["components"]["schemas"]["Item"]["required"],
        json!(["name", "price"])
    );
}

// The response side: the same bytes and headers as `axum::Json`.

#[tokio::test]
async fn a_response_has_the_bytes_and_headers_of_axum_json() {
    let value = json!({"message": "Hello", "n": [1, 2.5, null]});

    let ours = Json(value.clone()).into_response();
    let theirs = axum::Json(value).into_response();

    assert_eq!(ours.status(), theirs.status());
    assert_eq!(ours.headers(), theirs.headers());
    let ours = ours.into_body().collect().await.unwrap().to_bytes();
    let theirs = theirs.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(ours, theirs);
}

#[tokio::test]
async fn a_value_that_cannot_be_serialized_fails_like_axum_json() {
    let mut map = HashMap::new();
    map.insert(vec![1u8], 1);

    let ours = Json(map.clone()).into_response();
    let theirs = axum::Json(map).into_response();

    assert_eq!(ours.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(ours.headers(), theirs.headers());
    let ours = ours.into_body().collect().await.unwrap().to_bytes();
    let theirs = theirs.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(ours, theirs);
}

#[test]
fn json_wraps_and_unwraps_its_value() {
    let mut json = Json::from(3);
    *json += 1;

    assert_eq!(*json, 4);
    assert_eq!(json.0, 4);
}

/// Hostile bodies: whatever arrives, `Json` answers without panicking and
/// every location it reports is real.
mod properties {
    use fastapi_rust::{Json, Loc, LocSegment};
    use proptest::prelude::*;
    use serde_json::Value;

    use super::{Item, Order};

    /// JSON values whose keys are often the ones `Order` and `Item` expect.
    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            (-1e6f64..1e6).prop_map(Value::from),
            "[a-z`]{0,3}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 32, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                prop::collection::vec(
                    (
                        prop::sample::select(vec!["items", "name", "price", "tags", "x"]),
                        inner
                    ),
                    0..4
                )
                .prop_map(|fields| Value::Object(
                    fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
                )),
            ]
        })
    }

    /// The location without its leading `"body"`.
    fn inside_body(loc: &Loc) -> Loc {
        loc.segments().iter().skip(1).cloned().collect()
    }

    fn check_locations<T: serde::de::DeserializeOwned>(value: &Value) -> Result<(), TestCaseError> {
        let bytes = serde_json::to_vec(value).unwrap_or_default();
        let Err(error) = Json::<T>::from_bytes(&bytes) else {
            return Ok(());
        };
        // Compare with the body as parsed: `serde_json` does not promise
        // that a float reads back to the exact bits it was written from.
        let value = &serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        prop_assert_eq!(error.details().len(), 1);
        let detail = &error.details()[0];
        prop_assert_eq!(
            &detail.loc().segments()[0],
            &LocSegment::Key("body".to_owned())
        );
        let path = inside_body(detail.loc());
        match detail.kind() {
            "value_error" => prop_assert_eq!(path.resolve(value), Some(detail.input())),
            "missing" => {
                let (last, parent) = path.segments().split_last().unwrap();
                let parent: Loc = parent.iter().cloned().collect();
                prop_assert_eq!(parent.resolve(value), Some(detail.input()));
                prop_assert!(path.resolve(value).is_none(), "{last:?} is not missing");
            }
            kind => prop_assert!(false, "unexpected type {kind}"),
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Any bytes: an answer, never a panic; a `json_invalid` offset is
        /// inside the body.
        #[test]
        fn any_bytes_get_an_answer(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            if let Err(error) = Json::<Order>::from_bytes(&bytes) {
                for detail in error.details() {
                    if detail.kind() == "json_invalid" {
                        let offset = &detail.loc().segments()[1];
                        prop_assert!(matches!(offset, LocSegment::Index(i) if *i <= bytes.len()));
                    }
                }
            }
        }

        /// Well-formed JSON of the wrong shape: the location of a
        /// `value_error` resolves to its `input`; the location of a
        /// `missing` field is absent, and its parent is the `input`.
        #[test]
        fn shape_errors_point_at_their_input(value in value()) {
            check_locations::<Order>(&value)?;
            check_locations::<Item>(&value)?;
        }
    }
}

/// Regressions found by the adversarial verification of step 6.
mod regressions {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use std::collections::HashMap;

    use fastapi_rust::Json;
    use serde::Deserialize;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::{Item, app, detail};

    #[tokio::test]
    async fn malformed_json_media_types_are_415() {
        for content_type in [
            "application/+json",
            "application/a/b+json",
            "application/a b+json",
            "application/xml, text/plain+json",
            "/json",
            "application/",
            "application/json+",
            "application /json",
        ] {
            let (status, _, _) =
                super::send("/items", Some(content_type), r#"{"name":"W","price":1}"#).await;
            assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{content_type}");
        }
    }

    #[tokio::test]
    async fn json_media_types_with_parameters_and_suffixes_still_pass() {
        for content_type in [
            "application/problem+json",
            "application/vnd.a.b-c+json; charset=utf-8",
            "application/json ; charset = utf-8",
            "application/json;",
        ] {
            let (status, _, body) =
                super::send("/items", Some(content_type), r#"{"name":"W","price":1}"#).await;
            assert_eq!(status, StatusCode::OK, "{content_type}: {body}");
        }
    }

    #[tokio::test]
    async fn two_content_type_lines_are_415_in_either_order() {
        for (first, second) in [
            ("application/json", "text/plain"),
            ("text/plain", "application/json"),
            ("application/json", "application/json"),
        ] {
            let request = Request::post("/items")
                .header(header::CONTENT_TYPE, first)
                .header(header::CONTENT_TYPE, second)
                .body(Body::from(r#"{"name":"W","price":1}"#))
                .unwrap();
            let response = app().into_router().unwrap().oneshot(request).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{first}, {second}"
            );
        }
    }

    #[tokio::test]
    async fn a_raw_newline_in_a_string_is_located_at_the_newline() {
        // serde_json reports this error at column 0 of the next line.
        let detail = detail("/items", "{\"name\":\"a\nb\",\"price\":1}").await;

        assert_eq!(detail[0]["type"], "json_invalid");
        assert_eq!(detail[0]["loc"], json!(["body", 10]));
    }

    #[test]
    fn a_raw_newline_on_a_later_line_is_located_at_it() {
        let error = Json::<Item>::from_bytes(b"{\n\"name\":\"a\nb\"}").unwrap_err();

        assert_eq!(error.details()[0].loc().to_value(), json!(["body", 11]));
    }

    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    struct Inner {
        x: i32,
    }

    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    struct Outer {
        a: Inner,
    }

    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    #[serde(tag = "type")]
    enum Tagged {
        A { sub: Inner },
    }

    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    struct Flat {
        a: String,
        #[serde(flatten)]
        inner: Nested,
    }

    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    struct Nested {
        nested: Inner,
    }

    /// Fails with a message that looks like serde's "missing field".
    #[derive(Debug)]
    struct Ghost;

    impl<'de> Deserialize<'de> for Ghost {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            serde::de::IgnoredAny::deserialize(deserializer)?;
            Err(serde::de::Error::custom("missing field `ghost`"))
        }
    }

    fn details<T: serde::de::DeserializeOwned + std::fmt::Debug>(body: &str) -> Value {
        Json::<T>::from_bytes(body.as_bytes())
            .unwrap_err()
            .to_value()["detail"]
            .clone()
    }

    fn one(kind: &str, loc: &Value, msg: &str, input: &Value) -> Value {
        json!([{"type": kind, "loc": loc, "msg": msg, "input": input}])
    }

    #[test]
    fn a_key_sent_twice_is_reported_at_its_first_occurrence() {
        for body in [
            r#"{"a":{"x":"bad"},"a":{"x":1}}"#,
            r#"{"a":{"x":"bad"},"a":42}"#,
        ] {
            assert_eq!(
                details::<Outer>(body),
                one(
                    "value_error",
                    &json!(["body", "a"]),
                    "duplicate field `a`",
                    &json!({"x": "bad"})
                ),
                "{body}"
            );
        }
        assert_eq!(
            details::<Outer>(r#"{"a":{},"a":{"x":1}}"#),
            one(
                "value_error",
                &json!(["body", "a"]),
                "duplicate field `a`",
                &json!({})
            ),
        );
    }

    #[test]
    fn a_nested_key_sent_twice_is_located_through_its_parents() {
        assert_eq!(
            details::<Outer>(r#"{"a":{"x":"bad","x":1}}"#),
            one(
                "value_error",
                &json!(["body", "a", "x"]),
                "duplicate field `x`",
                &json!("bad")
            ),
        );
        assert_eq!(
            details::<Vec<Outer>>(r#"[{"a":{"x":1}},{"a":{"x":1},"a":{"x":2}}]"#),
            one(
                "value_error",
                &json!(["body", 1, "a"]),
                "duplicate field `a`",
                &json!({"x": 1})
            ),
        );
    }

    #[test]
    fn the_first_repeat_in_reading_order_is_the_one_reported() {
        assert_eq!(
            details::<Outer>(r#"{"a":{"x":1,"x":2},"a":{"x":3}}"#),
            one(
                "value_error",
                &json!(["body", "a", "x"]),
                "duplicate field `x`",
                &json!(1)
            ),
        );
        assert_eq!(
            details::<Outer>(r#"{"a":1,"a":{"x":1,"x":2}}"#),
            one(
                "value_error",
                &json!(["body", "a"]),
                "duplicate field `a`",
                &json!(1)
            ),
        );
    }

    #[test]
    fn a_failing_body_with_a_repeated_ignored_key_reports_that_key() {
        assert_eq!(
            details::<Item>(r#"{"name":"W","u":1,"u":2}"#),
            one(
                "value_error",
                &json!(["body", "u"]),
                "duplicate field `u`",
                &json!(1)
            ),
        );
    }

    #[test]
    fn a_body_that_converts_keeps_the_last_of_a_repeated_key() {
        let Json(map) = Json::<HashMap<String, i32>>::from_bytes(br#"{"a":1,"a":2}"#).unwrap();

        assert_eq!(map["a"], 2);
    }

    #[test]
    fn an_internally_tagged_enum_is_not_blamed_for_a_field_it_has() {
        let body = r#"{"type":"A","x":99,"sub":{}}"#;
        let input: Value = serde_json::from_str(body).unwrap();

        assert_eq!(
            details::<Tagged>(body),
            one("value_error", &json!(["body"]), "missing field `x`", &input),
        );
    }

    #[test]
    fn a_flattened_struct_is_not_blamed_for_a_field_it_has() {
        let body = r#"{"a":"hi","x":99,"nested":{}}"#;
        let input: Value = serde_json::from_str(body).unwrap();

        assert_eq!(
            details::<Flat>(body),
            one("value_error", &json!(["body"]), "missing field `x`", &input),
        );
    }

    #[test]
    fn a_missing_field_message_on_a_value_that_is_not_an_object_is_a_value_error() {
        assert_eq!(
            details::<Ghost>("123"),
            one(
                "value_error",
                &json!(["body"]),
                "missing field `ghost`",
                &json!(123)
            ),
        );
    }

    #[test]
    fn a_missing_field_of_a_plain_struct_is_still_missing() {
        assert_eq!(
            details::<Outer>(r#"{"a":{}}"#),
            one(
                "missing",
                &json!(["body", "a", "x"]),
                "Field required",
                &json!({})
            ),
        );
    }
}
