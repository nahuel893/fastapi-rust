//! Typed path parameters (`Path<T>`), through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use fastapi_rust::{FastApi, Method, OperationError, Path, RouteError};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends one request to the router in-process and returns what came back.
async fn send_to(
    router: axum::Router,
    method: &str,
    path: &str,
) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn send(app: FastApi, method: &str, path: &str) -> (StatusCode, HeaderMap, String) {
    send_to(app.into_router().unwrap(), method, path).await
}

/// The OpenAPI operation of `GET path`.
async fn get_operation(app: FastApi, path: &str) -> Value {
    let (_, _, body) = send(app, "GET", "/openapi.json").await;
    let document: Value = serde_json::from_str(&body).unwrap();
    document["paths"][path]["get"].clone()
}

fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

fn items() -> FastApi {
    FastApi::new().get("/items/{id}", |Path(id): Path<u32>| async move {
        format!("item {id}")
    })
}

const INT_PARSING: &str = "Input should be a valid integer, unable to parse string as an integer";

#[tokio::test]
async fn a_valid_parameter_reaches_the_handler_as_its_type() {
    let (status, _, body) = send(items(), "GET", "/items/42").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "item 42");
}

#[tokio::test]
async fn an_invalid_parameter_is_a_422_with_fastapi_s_body() {
    let (status, headers, body) = send(items(), "GET", "/items/abc").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        body,
        format!(
            r#"{{"detail":[{{"type":"int_parsing","loc":["path","id"],"msg":"{INT_PARSING}","input":"abc"}}]}}"#
        )
    );
}

#[tokio::test]
async fn a_tuple_reads_several_parameters_in_template_order() {
    let app = FastApi::new().get(
        "/users/{user_id}/items/{name}",
        |Path((user_id, name)): Path<(u32, String)>| async move { format!("{user_id}:{name}") },
    );

    let (status, _, body) = send(app, "GET", "/users/7/items/shoes").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "7:shoes");
}

#[tokio::test]
async fn every_bad_parameter_is_reported_in_template_order() {
    // Review Focus 3.
    let app = FastApi::new().get(
        "/{a}/{b}/{c}/{d}",
        |Path(_): Path<(u8, bool, String, f64)>| async { "ok" },
    );

    let (status, _, body) = send(app, "GET", "/300/maybe/fine/nan").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"detail": [
            {
                "type": "less_than_equal",
                "loc": ["path", "a"],
                "msg": "Input should be less than or equal to 255",
                "input": "300",
                "ctx": {"le": 255},
            },
            {
                "type": "bool_parsing",
                "loc": ["path", "b"],
                "msg": "Input should be a valid boolean, unable to interpret input",
                "input": "maybe",
            },
            {
                "type": "finite_number",
                "loc": ["path", "d"],
                "msg": "Input should be a finite number",
                "input": "nan",
            },
        ]})
    );
}

#[tokio::test]
async fn percent_encoded_values_are_decoded_before_parsing() {
    let app = || {
        FastApi::new()
            .get(
                "/files/{name}",
                |Path(name): Path<String>| async move { name },
            )
            .get("/items/{id}", |Path(id): Path<u32>| async move {
                id.to_string()
            })
    };

    assert_eq!(send(app(), "GET", "/files/a%20b%2Fc").await.2, "a b/c");
    assert_eq!(send(app(), "GET", "/files/caf%C3%A9").await.2, "café");
    assert_eq!(send(app(), "GET", "/items/%34%32").await.2, "42");
}

#[tokio::test]
async fn text_that_is_not_utf_8_is_a_string_unicode_error() {
    let app = FastApi::new().get(
        "/files/{name}",
        |Path(name): Path<String>| async move { name },
    );

    let (status, headers, body) = send(app, "GET", "/files/a%FFb").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        body,
        concat!(
            r#"{"detail":[{"type":"string_unicode","loc":["path","name"],"#,
            r#""msg":"Input should be a valid string, unable to parse raw data as a unicode string","#,
            r#""input":"a%FFb"}]}"#
        )
    );
}

const NOT_UNICODE: &str =
    "Input should be a valid string, unable to parse raw data as a unicode string";

#[tokio::test]
async fn text_that_is_not_utf_8_does_not_hide_the_other_parameters_errors() {
    // Review Focus 3, with one parameter that is not UTF-8 once decoded.
    let app = || {
        FastApi::new()
            .get("/pair/{a}/{b}", |Path(_): Path<(u32, String)>| async {
                "ok"
            })
            .get("/rev/{a}/{b}", |Path(_): Path<(String, u32)>| async {
                "ok"
            })
            .get(
                "/both/{a}/{b}/{c}",
                |Path(_): Path<(String, u8, String)>| async { "ok" },
            )
    };

    let (pair_status, _, pair) = send(app(), "GET", "/pair/abc/a%FFb").await;
    let (_, _, rev) = send(app(), "GET", "/rev/a%FFb/abc").await;
    let (_, _, both) = send(app(), "GET", "/both/x%FE/7/caf%C3%A9%FF").await;

    assert_eq!(pair_status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        serde_json::from_str::<Value>(&pair).unwrap(),
        json!({"detail": [
            {"type": "int_parsing", "loc": ["path", "a"], "msg": INT_PARSING, "input": "abc"},
            {"type": "string_unicode", "loc": ["path", "b"], "msg": NOT_UNICODE, "input": "a%FFb"},
        ]})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&rev).unwrap(),
        json!({"detail": [
            {"type": "string_unicode", "loc": ["path", "a"], "msg": NOT_UNICODE, "input": "a%FFb"},
            {"type": "int_parsing", "loc": ["path", "b"], "msg": INT_PARSING, "input": "abc"},
        ]})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&both).unwrap(),
        json!({"detail": [
            {"type": "string_unicode", "loc": ["path", "a"], "msg": NOT_UNICODE, "input": "x%FE"},
            {"type": "string_unicode", "loc": ["path", "c"], "msg": NOT_UNICODE, "input": "caf%C3%A9%FF"},
        ]})
    );
}

#[tokio::test]
async fn an_escaped_brace_literal_is_not_taken_for_a_parameter() {
    // `PathTemplate` rejects braces in a literal, but a plain `axum` router
    // accepts them written twice: `{{ns}}` matches the text `{ns}`.
    let router = axum::Router::new().route(
        "/{{ns}}/{id}",
        axum::routing::get(|Path(id): Path<String>| async move { id }),
    );

    let (status, _, body) = send_to(router, "GET", "/{ns}/c%FEb").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"detail": [
            {"type": "string_unicode", "loc": ["path", "id"], "msg": NOT_UNICODE, "input": "c%FEb"},
        ]})
    );
}

#[tokio::test]
async fn a_literal_holding_an_invalid_escape_is_not_taken_for_the_parameter() {
    // `PathTemplate` rejects `%`, but a plain `axum` router accepts it.
    let router = axum::Router::new().route(
        "/a%FFb/{id}",
        axum::routing::get(|Path(id): Path<String>| async move { id }),
    );

    let (status, _, body) = send_to(router, "GET", "/a%FFb/c%FEb").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"detail": [
            {"type": "string_unicode", "loc": ["path", "id"], "msg": NOT_UNICODE, "input": "c%FEb"},
        ]})
    );
}

#[tokio::test]
async fn nesting_under_a_parameterized_prefix_is_not_supported() {
    // `axum` hands the prefix's parameters to the inner routes too, so
    // `Path<u32>` sees two values. `axum`'s own `Path` has the same limit.
    let inner = FastApi::new()
        .get("/items/{id}", |Path(id): Path<u32>| async move {
            format!("item {id}")
        })
        .into_router()
        .unwrap();
    let outer = axum::Router::new().nest("/tenants/{tenant}", inner);

    let (valid, _, valid_body) = send_to(outer.clone(), "GET", "/tenants/acme/items/42").await;
    let (not_unicode, _, not_unicode_body) = send_to(outer, "GET", "/tenants/a%FFb/items/42").await;

    assert_eq!(valid, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        valid_body,
        "wrong number of path parameters: `Path` reads 1, the route has 2"
    );
    assert_eq!(not_unicode, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(not_unicode_body, valid_body);
}

#[tokio::test]
async fn out_of_range_integers_are_rejected_with_the_published_bounds() {
    // Review Focus 4.
    let sixty = "9".repeat(60);
    let operation = get_operation(items(), "/items/{id}").await;
    let schema = &operation["parameters"][0]["schema"];

    for (text, kind, key, bound) in [
        ("-1", "greater_than_equal", "ge", &schema["minimum"]),
        ("4294967296", "less_than_equal", "le", &schema["maximum"]),
        (sixty.as_str(), "less_than_equal", "le", &schema["maximum"]),
        (
            &format!("-{sixty}"),
            "greater_than_equal",
            "ge",
            &schema["minimum"],
        ),
    ] {
        let (status, _, body) = send(items(), "GET", &format!("/items/{text}")).await;
        let body: Value = serde_json::from_str(&body).unwrap();
        let detail = &body["detail"][0];

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{text}");
        assert_eq!(detail["type"], kind, "{text}");
        assert_eq!(detail["input"], text);
        assert_eq!(&detail["ctx"][key], bound, "{text}");
        assert_eq!(body["detail"].as_array().unwrap().len(), 1);
    }
    assert_eq!(schema["minimum"], 0);
    assert_eq!(schema["maximum"], 4_294_967_295_u64);
}

#[tokio::test]
async fn the_parameter_is_documented_with_its_type_s_schema() {
    async fn schema_of<T: fastapi_rust::FromParam + Send + 'static>() -> Value {
        let app = FastApi::new().get("/x/{value}", |Path(_): Path<T>| async { "ok" });
        let operation = get_operation(app, "/x/{value}").await;
        let parameters = operation["parameters"].as_array().unwrap();
        assert_eq!(parameters.len(), 1);
        assert_eq!(parameters[0]["name"], "value");
        assert_eq!(parameters[0]["in"], "path");
        assert_eq!(parameters[0]["required"], true);
        parameters[0]["schema"].clone()
    }

    assert_eq!(schema_of::<bool>().await, json!({"type": "boolean"}));
    assert_eq!(
        schema_of::<i8>().await,
        json!({"type": "integer", "minimum": -128, "maximum": 127})
    );
    assert_eq!(
        schema_of::<i16>().await,
        json!({"type": "integer", "minimum": -32768, "maximum": 32767})
    );
    assert_eq!(
        schema_of::<i32>().await,
        json!({"type": "integer", "format": "int32", "minimum": i32::MIN, "maximum": i32::MAX})
    );
    assert_eq!(
        schema_of::<i64>().await,
        json!({"type": "integer", "format": "int64", "minimum": i64::MIN, "maximum": i64::MAX})
    );
    assert_eq!(
        schema_of::<isize>().await,
        json!({"type": "integer", "minimum": isize::MIN, "maximum": isize::MAX})
    );
    assert_eq!(
        schema_of::<u8>().await,
        json!({"type": "integer", "minimum": 0, "maximum": 255})
    );
    assert_eq!(
        schema_of::<u16>().await,
        json!({"type": "integer", "minimum": 0, "maximum": 65535})
    );
    assert_eq!(
        schema_of::<u32>().await,
        json!({"type": "integer", "minimum": 0, "maximum": u32::MAX})
    );
    assert_eq!(
        schema_of::<u64>().await,
        json!({"type": "integer", "minimum": 0, "maximum": u64::MAX})
    );
    assert_eq!(
        schema_of::<usize>().await,
        json!({"type": "integer", "minimum": 0, "maximum": usize::MAX})
    );
    // The document is read back with `serde_json`'s default float parser,
    // which may be one unit off in the last place; parse the expected text
    // the same way.
    let reparsed = |value: Value| serde_json::from_str::<Value>(&value.to_string()).unwrap();
    assert_eq!(
        schema_of::<f32>().await,
        reparsed(json!({
            "type": "number", "format": "float",
            "minimum": f64::from(f32::MIN), "maximum": f64::from(f32::MAX),
        }))
    );
    assert_eq!(
        schema_of::<f64>().await,
        reparsed(json!({
            "type": "number", "format": "double", "minimum": f64::MIN, "maximum": f64::MAX,
        }))
    );
    assert_eq!(schema_of::<String>().await, json!({"type": "string"}));
}

#[tokio::test]
async fn a_path_route_documents_its_parameters_and_the_422_response() {
    let app = FastApi::new().get(
        "/users/{user_id}/items/{name}",
        |Path(_): Path<(u8, String)>| async { "ok" },
    );

    let operation = get_operation(app, "/users/{user_id}/items/{name}").await;

    assert_eq!(
        operation.to_string(),
        concat!(
            r#"{"parameters":["#,
            r#"{"name":"user_id","in":"path","required":true,"schema":{"type":"integer","minimum":0,"maximum":255}},"#,
            r#"{"name":"name","in":"path","required":true,"schema":{"type":"string"}}"#,
            r#"],"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}},"422":{"description":"Validation Error"}}}"#
        )
    );
}

#[test]
fn a_path_with_another_parameter_count_than_the_template_is_rejected() {
    // Review Focus 2.
    let app = FastApi::new()
        .get("/items/{id}", |Path(_): Path<(u32, u32)>| async { "two" })
        .get("/items", |Path(_): Path<u32>| async { "one" })
        .get("/a/{x}/{y}", |Path(_): Path<u32>| async { "one" });

    assert_eq!(
        build_errors(app),
        [
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/items/{id}".to_owned(),
                error: OperationError::PathParameterCount {
                    declared: 2,
                    template: 1,
                },
            },
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/items".to_owned(),
                error: OperationError::PathParameterCount {
                    declared: 1,
                    template: 0,
                },
            },
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/a/{x}/{y}".to_owned(),
                error: OperationError::PathParameterCount {
                    declared: 1,
                    template: 2,
                },
            },
        ]
    );
}

#[test]
fn two_path_arguments_are_a_duplicate_path_extractor() {
    let app = FastApi::new().get(
        "/items/{id}",
        |Path(_): Path<u32>, Path(_): Path<String>| async { "twice" },
    );

    assert_eq!(
        build_errors(app),
        [RouteError::InvalidHandler {
            method: Method::Get,
            path: "/items/{id}".to_owned(),
            error: OperationError::DuplicatePathExtractor,
        }]
    );
}

#[tokio::test]
async fn head_behaves_as_get() {
    let (ok_status, ok_headers, ok_body) = send(items(), "HEAD", "/items/42").await;
    let (bad_status, bad_headers, bad_body) = send(items(), "HEAD", "/items/abc").await;

    assert_eq!(ok_status, StatusCode::OK);
    assert_eq!(
        ok_headers[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    assert_eq!(ok_body, "");
    assert_eq!(bad_status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(bad_body, "");
}

#[tokio::test]
async fn a_count_mismatch_outside_fastapi_rust_is_a_500_not_a_panic() {
    // Only `FastApi` checks the count when the route is registered; a plain
    // `axum` router does not.
    let router = axum::Router::new()
        .route(
            "/a/{x}/{y}",
            axum::routing::get(|Path(x): Path<u32>| async move { x.to_string() }),
        )
        .route(
            "/b",
            axum::routing::get(|Path(x): Path<u32>| async move { x.to_string() }),
        );

    let (two, _, two_body) = send_to(router.clone(), "GET", "/a/1/2").await;
    let (none, _, _) = send_to(router, "GET", "/b").await;

    assert_eq!(two, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        two_body,
        "wrong number of path parameters: `Path` reads 1, the route has 2"
    );
    assert_eq!(none, StatusCode::INTERNAL_SERVER_ERROR);
}

// Property tests. Each one checks, on random inputs and through HTTP, the
// statement of the Lean theorem of the same name in
// `proofs/FastapiRustProofs/ErrorLoc.lean`.

mod properties {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use fastapi_rust::{FastApi, FromParam, Loc, Path};
    use http_body_util::BodyExt;
    use proptest::prelude::*;
    use serde_json::{Map, Value};
    use tower::ServiceExt;

    const NAMES: [&str; 4] = ["a", "b", "c", "d"];

    /// Raw segments: texts some parameter types accept and others refuse,
    /// valid escapes, and escapes that do not decode to UTF-8.
    fn segment() -> impl Strategy<Value = String> {
        prop_oneof![
            "[0-9]{1,3}",
            "-[0-9]{1,2}",
            "(true|false|yes|no|maybe|on|x)",
            "[a-z0-9.]{1,4}",
            "[a-z]{0,2}%(C3%A9|31|2E)[a-z0-9]{0,2}",
            "[a-z0-9]{0,2}%(FF|FE|80|C3)[a-z]{0,2}",
        ]
    }

    /// Decodes `%XX` escapes, as the server does.
    fn decode(raw: &str) -> Vec<u8> {
        let bytes = raw.as_bytes();
        let mut decoded = Vec::new();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' && index + 2 < bytes.len() {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    decoded.push(byte);
                    index += 3;
                    continue;
                }
            }
            decoded.push(bytes[index]);
            index += 1;
        }
        decoded
    }

    /// What the server reports as `input` for a raw segment: the decoded
    /// text, or the raw segment when it is not UTF-8. `None` is not UTF-8.
    fn decoded(raw: &str) -> Option<String> {
        String::from_utf8(decode(raw)).ok()
    }

    fn input_of(raw: &str) -> String {
        decoded(raw).unwrap_or_else(|| raw.to_owned())
    }

    /// Whether the parameter at `index` accepts the raw segment: the Lean
    /// `ok`. Text that is not UTF-8 is never accepted.
    fn ok(index: usize, raw: &str) -> bool {
        let Some(text) = decoded(raw) else {
            return false;
        };
        match index {
            0 => u8::from_param(&text).is_ok(),
            1 => bool::from_param(&text).is_ok(),
            2 => i16::from_param(&text).is_ok(),
            _ => f32::from_param(&text).is_ok(),
        }
    }

    /// Sends `/{a}/{b}/{c}/{d}` read as `(u8, bool, i16, f32)` and returns
    /// the status and the `(name, input, loc)` of every reported error.
    fn reported(segments: &[String]) -> (StatusCode, Vec<(String, String, Loc)>) {
        let app = FastApi::new().get(
            "/{a}/{b}/{c}/{d}",
            |Path(_): Path<(u8, bool, i16, f32)>| async { "ok" },
        );
        let request = Request::builder()
            .uri(format!("/{}", segments.join("/")))
            .body(Body::empty())
            .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (status, body) = runtime.block_on(async {
            let response = app.into_router().unwrap().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (status, bytes)
        });
        if status != StatusCode::UNPROCESSABLE_ENTITY {
            return (status, Vec::new());
        }
        let body: Value = serde_json::from_slice(&body).unwrap();
        let details = body["detail"].as_array().unwrap();
        let errors = details
            .iter()
            .map(|detail| {
                let loc = detail["loc"].as_array().unwrap();
                assert_eq!(loc.len(), 2);
                assert_eq!(loc[0], "path");
                let name = loc[1].as_str().unwrap().to_owned();
                let input = detail["input"].as_str().unwrap().to_owned();
                (name.clone(), input, Loc::new().key("path").key(&name))
            })
            .collect();
        (status, errors)
    }

    /// The request's `(name, input)` pairs, inputs as the server reports
    /// them.
    fn request_pairs(segments: &[String]) -> Vec<(String, String)> {
        NAMES
            .iter()
            .zip(segments)
            .map(|(name, raw)| ((*name).to_owned(), input_of(raw)))
            .collect()
    }

    /// The object the parameters form: `{name: input, ...}`.
    fn params_object(segments: &[String]) -> Value {
        Value::Object(
            request_pairs(segments)
                .into_iter()
                .map(|(name, input)| (name, Value::String(input)))
                .collect::<Map<String, Value>>(),
        )
    }

    fn segments() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(segment(), 4)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Mirrors the Lean theorem `collect_sound`: every reported
        /// `(name, input)` is a parameter of the request, and it fails.
        #[test]
        fn collect_sound(segments in segments()) {
            let pairs = request_pairs(&segments);
            let (_, reported) = reported(&segments);

            for (name, input, _) in reported {
                let index = pairs.iter().position(|pair| *pair == (name.clone(), input.clone()));
                prop_assert!(index.is_some(), "{} {} not in {:?}", name, input, pairs);
                prop_assert!(!ok(index.unwrap(), &segments[index.unwrap()]));
            }
        }

        /// Mirrors the Lean theorem `collect_complete`: the report is exactly
        /// the failing parameters, in template order; with none, the request
        /// succeeds.
        #[test]
        fn collect_complete(segments in segments()) {
            let expected: Vec<(String, String)> = request_pairs(&segments)
                .into_iter()
                .enumerate()
                .filter(|(index, _)| !ok(*index, &segments[*index]))
                .map(|(_, pair)| pair)
                .collect();
            let (status, reported) = reported(&segments);
            let reported: Vec<(String, String)> = reported
                .into_iter()
                .map(|(name, input, _)| (name, input))
                .collect();

            if expected.is_empty() {
                prop_assert_eq!(status, StatusCode::OK);
            } else {
                prop_assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            }
            prop_assert_eq!(reported, expected);
        }

        /// Mirrors the Lean theorem `collect_loc_resolves`: the name of every
        /// reported error, as a location, resolves in the object the
        /// parameters form to exactly the reported input.
        #[test]
        fn collect_loc_resolves(segments in segments()) {
            let object = params_object(&segments);
            let (_, reported) = reported(&segments);

            for (name, input, _) in reported {
                prop_assert_eq!(Loc::new().key(&name).resolve(&object), Some(&Value::String(input)));
            }
        }

        /// Mirrors the Lean theorem `collect_path_loc_resolves`: the reported
        /// `loc`, `["path", name]`, resolves in the request's input
        /// `{"path": {name: input, ...}}` to exactly the reported input.
        #[test]
        fn collect_path_loc_resolves(segments in segments()) {
            let mut input_value = Map::new();
            input_value.insert("path".to_owned(), params_object(&segments));
            let input_value = Value::Object(input_value);
            let (_, reported) = reported(&segments);

            for (_, input, loc) in reported {
                prop_assert_eq!(loc.resolve(&input_value), Some(&Value::String(input)));
            }
        }
    }
}

/// A path parameter whose schema is a named component.
mod named_schema {
    use fastapi_rust::{Definitions, FastApi, FromParam, JsonSchema, ParamError, Path, Schema};
    use serde_json::json;

    use super::send;

    #[derive(Debug)]
    pub(crate) struct UserId(pub(crate) u32);

    impl Schema for UserId {
        fn schema() -> JsonSchema {
            JsonSchema::reference("UserId")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("UserId", Definitions::schema_of::<u32>);
        }
    }

    impl FromParam for UserId {
        fn from_param(text: &str) -> Result<Self, ParamError> {
            u32::from_param(text).map(UserId)
        }
    }

    #[tokio::test]
    async fn a_named_parameter_schema_is_published_as_a_component() {
        let app = || {
            FastApi::new().get("/users/{uid}", |Path(uid): Path<UserId>| async move {
                uid.0.to_string()
            })
        };
        let (_, _, body) = send(app(), "GET", "/openapi.json").await;
        let document: serde_json::Value = serde_json::from_str(&body).unwrap();

        assert_eq!(
            document["paths"]["/users/{uid}"]["get"]["parameters"][0]["schema"],
            json!({"$ref": "#/components/schemas/UserId"}),
        );
        assert_eq!(
            document["components"]["schemas"]["UserId"],
            u32::schema().to_value()
        );
        assert_eq!(send(app(), "GET", "/users/7").await.2, "7");
    }

    #[tokio::test]
    async fn a_named_schema_in_a_tuple_is_published_too() {
        let app = FastApi::new().get(
            "/users/{uid}/posts/{n}",
            |Path((uid, n)): Path<(UserId, u8)>| async move { format!("{} {n}", uid.0) },
        );
        let (_, _, body) = send(app, "GET", "/openapi.json").await;
        let document: serde_json::Value = serde_json::from_str(&body).unwrap();

        assert_eq!(
            document["components"]["schemas"]["UserId"],
            u32::schema().to_value()
        );
    }
}
