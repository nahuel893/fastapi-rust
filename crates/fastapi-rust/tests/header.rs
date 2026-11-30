//! Header parameters (`Header<T>`), through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode};
use fastapi_rust::{
    FastApi, Field, Header, Json, OperationError, ParamValues, Params, Query, RouteError,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `GET uri` with `headers`, in order, to the app in-process and
/// returns the status and the JSON body.
async fn get_json(app: FastApi, uri: &str, headers: &[(&str, &[u8])]) -> (StatusCode, Value) {
    let mut request = Request::builder().uri(uri);
    for (name, value) in headers {
        request = request.header(*name, HeaderValue::from_bytes(value).unwrap());
    }
    let request = request.body(Body::empty()).unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

/// The OpenAPI operation of `GET path`.
async fn get_operation(app: FastApi, path: &str) -> Value {
    let (_, document) = get_json(app, "/openapi.json", &[]).await;
    document["paths"][path]["get"].clone()
}

/// The registration errors of a handler that reads `Header<P>`.
fn registration_errors<P: Params + Send + 'static>() -> Vec<RouteError> {
    FastApi::new()
        .get("/", |Header(_): Header<P>| async { "" })
        .into_router()
        .unwrap_err()
        .errors()
        .to_vec()
}

const INT_PARSING: &str = "Input should be a valid integer, unable to parse string as an integer";
const STRING_UNICODE: &str =
    "Input should be a valid string, unable to parse raw data as a unicode string";

/// One of each kind of header: required, with a default, repeated, optional.
struct Kinds {
    token: String,
    limit: u32,
    tags: Vec<String>,
    trace: Option<String>,
}

impl Params for Kinds {
    type Values = (String, u32, Vec<String>, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("x-token"),
            Field::new("x-limit").default(10),
            Field::new("x-tag"),
            Field::new("x-trace"),
        )
    }

    fn from_values((token, limit, tags, trace): Self::Values) -> Self {
        Self {
            token,
            limit,
            tags,
            trace,
        }
    }
}

fn kinds() -> FastApi {
    FastApi::new().get("/me", |Header(kinds): Header<Kinds>| async move {
        Json(json!({
            "token": kinds.token,
            "limit": kinds.limit,
            "tags": kinds.tags,
            "trace": kinds.trace,
        }))
    })
}

#[tokio::test]
async fn headers_reach_the_handler_as_their_types() {
    let (status, body) = get_json(
        kinds(),
        "/me",
        &[
            ("x-token", b"secret"),
            ("x-limit", b"25"),
            ("x-tag", b"a"),
            ("x-trace", b"t1"),
        ],
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"token": "secret", "limit": 25, "tags": ["a"], "trace": "t1"})
    );
}

#[tokio::test]
async fn absent_headers_take_their_default_none_or_empty() {
    let (status, body) = get_json(kinds(), "/me", &[("x-token", b"secret")]).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"token": "secret", "limit": 10, "tags": [], "trace": null})
    );
}

#[tokio::test]
async fn header_names_are_matched_without_regard_to_case() {
    let (status, body) =
        get_json(kinds(), "/me", &[("X-Token", b"secret"), ("X-LIMIT", b"3")]).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["token"], "secret");
    assert_eq!(body["limit"], 3);
}

#[tokio::test]
async fn a_missing_required_header_is_a_missing_error() {
    let (status, body) = get_json(kinds(), "/me", &[]).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "missing", "loc": ["header", "x-token"], "msg": "Field required", "input": null},
        ]})
    );
}

#[tokio::test]
async fn a_scalar_sent_on_several_lines_takes_the_last_line() {
    let (status, body) = get_json(
        kinds(),
        "/me",
        &[
            ("x-token", b"first"),
            ("x-limit", b"x"),
            ("x-trace", b"t1"),
            ("x-token", b"last"),
            ("x-limit", b"2"),
            ("x-trace", b"t2"),
        ],
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["token"], "last");
    assert_eq!(body["limit"], 2);
    assert_eq!(body["trace"], "t2");
}

#[tokio::test]
async fn a_vec_takes_one_item_per_line_in_order_without_splitting_commas() {
    let (status, body) = get_json(
        kinds(),
        "/me",
        &[
            ("x-tag", b"b, c"),
            ("x-token", b"t"),
            ("x-tag", b""),
            ("x-tag", b"a"),
        ],
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tags"], json!(["b, c", "", "a"]));
}

#[tokio::test]
async fn values_are_not_trimmed_or_decoded() {
    let (_, body) = get_json(kinds(), "/me", &[("x-token", b"a%20b+c\t\"d\"")]).await;

    assert_eq!(body["token"], "a%20b+c\t\"d\"");
}

#[tokio::test]
async fn a_utf_8_value_is_text() {
    let (status, body) = get_json(kinds(), "/me", &[("x-token", "café".as_bytes())]).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["token"], "café");
}

#[tokio::test]
async fn a_value_that_is_not_utf_8_is_a_string_unicode_error() {
    let (status, body) = get_json(
        kinds(),
        "/me",
        &[
            ("x-token", b"caf\xe9"),
            ("x-tag", b"ok"),
            ("x-tag", b"\xff\xfe!"),
        ],
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "string_unicode", "loc": ["header", "x-token"], "msg": STRING_UNICODE,
             "input": "caf\\xe9"},
            {"type": "string_unicode", "loc": ["header", "x-tag", 1], "msg": STRING_UNICODE,
             "input": "\\xff\\xfe!"},
        ]})
    );
}

#[tokio::test]
async fn several_invalid_headers_are_all_reported_in_declaration_order() {
    let app = FastApi::new().get("/n", |Header(_): Header<Numbers>| async { "ok" });

    let (status, body) = get_json(
        app,
        "/n",
        &[
            ("x-page", b"x"),
            ("x-id", b"1"),
            ("x-id", b"300"),
            ("x-id", b"y"),
        ],
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "less_than_equal", "loc": ["header", "x-id", 1],
             "msg": "Input should be less than or equal to 255", "input": "300", "ctx": {"le": 255}},
            {"type": "int_parsing", "loc": ["header", "x-id", 2], "msg": INT_PARSING, "input": "y"},
            {"type": "int_parsing", "loc": ["header", "x-page"], "msg": INT_PARSING, "input": "x"},
            {"type": "missing", "loc": ["header", "x-key"], "msg": "Field required", "input": null},
        ]})
    );
}

/// Repeated and optional numbers, then a required text.
struct Numbers;

impl Params for Numbers {
    type Values = (Vec<u8>, Option<u8>, String);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("x-id"),
            Field::new("x-page"),
            Field::new("x-key"),
        )
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[tokio::test]
async fn headers_are_documented_in_header_with_the_422() {
    let operation = get_operation(kinds(), "/me").await;

    assert_eq!(
        operation["parameters"],
        json!([
            {"name": "x-token", "in": "header", "required": true, "schema": {"type": "string"}},
            {"name": "x-limit", "in": "header", "required": false,
             "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 10}},
            {"name": "x-tag", "in": "header", "required": false,
             "schema": {"type": "array", "items": {"type": "string"}}},
            {"name": "x-trace", "in": "header", "required": false, "schema": {"type": "string"}},
        ])
    );
    assert_eq!(
        operation["responses"]["422"],
        json!({"description": "Validation Error"})
    );
}

/// Field names that are not valid lowercase header names.
const BAD_NAMES: [&str; 5] = ["X-Token", "x token", "x:token", "x-tökén", "x\ttoken"];

/// A group of one header, named `BAD_NAMES[I]`.
struct BadName<const I: usize>;

impl<const I: usize> Params for BadName<I> {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new(BAD_NAMES[I]),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

fn invalid_header_name(name: &str) -> Vec<OperationError> {
    vec![OperationError::InvalidHeaderName {
        name: name.to_owned(),
    }]
}

fn operation_errors(errors: Vec<RouteError>) -> Vec<OperationError> {
    errors
        .into_iter()
        .map(|error| match error {
            RouteError::InvalidHandler { error, .. } => Some(error),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .unwrap()
}

#[test]
fn a_field_name_that_is_not_a_lowercase_header_name_is_a_registration_error() {
    let errors = [
        registration_errors::<BadName<0>>(),
        registration_errors::<BadName<1>>(),
        registration_errors::<BadName<2>>(),
        registration_errors::<BadName<3>>(),
        registration_errors::<BadName<4>>(),
    ];

    for (errors, name) in errors.into_iter().zip(BAD_NAMES) {
        assert_eq!(operation_errors(errors), invalid_header_name(name));
    }
}

#[test]
fn the_registration_error_names_the_header() {
    let errors = registration_errors::<BadName<0>>();

    assert_eq!(
        errors[0].to_string(),
        "GET `/`: the handler declares the header parameter `X-Token`, which is not a valid \
         lowercase HTTP header name"
    );
}

/// Every character a header name may hold.
struct Unusual;

impl Params for Unusual {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x_a.b~c!#$%&'*+-^`|0"),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[tokio::test]
async fn a_lowercase_name_with_any_token_character_is_accepted() {
    let app = || {
        FastApi::new().get("/", |Header(_): Header<Unusual>| async {
            Json(json!("ok"))
        })
    };
    assert!(app().into_router().is_ok());

    let (status, _) = get_json(app(), "/", &[("x_a.b~c!#$%&'*+-^`|0", b"v")]).await;
    assert_eq!(status, StatusCode::OK);
}

/// A header with an empty name.
struct Empty;

impl Params for Empty {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new(""),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[test]
fn an_empty_name_is_still_an_empty_parameter_name() {
    assert_eq!(
        operation_errors(registration_errors::<Empty>()),
        [OperationError::EmptyParameterName]
    );
}

#[test]
fn two_header_arguments_with_a_shared_name_are_a_registration_error() {
    let errors = FastApi::new()
        .get(
            "/",
            |Header(_): Header<Kinds>, Header(_): Header<Numbers2>| async { "" },
        )
        .into_router()
        .unwrap_err()
        .errors()
        .to_vec();

    assert!(
        matches!(
            &operation_errors(errors)[..],
            [OperationError::DuplicateParameter { name, .. }] if name == "x-token"
        ),
        "two arguments read `x-token`"
    );
}

/// A second group that also reads `x-token`.
struct Numbers2;

impl Params for Numbers2 {
    type Values = (Option<String>,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// A query parameter named like a header.
struct Q(String);

impl Params for Q {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values((q,): Self::Values) -> Self {
        Self(q)
    }
}

#[tokio::test]
async fn a_header_and_a_query_parameter_may_share_a_name() {
    let app = FastApi::new().get(
        "/",
        |Header(kinds): Header<Kinds>, Query(Q(q)): Query<Q>| async move {
            Json(json!({"header": kinds.token, "query": q}))
        },
    );

    let (status, body) =
        get_json(app, "/?x-token=from-query", &[("x-token", b"from-header")]).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"header": "from-header", "query": "from-query"})
    );
}
