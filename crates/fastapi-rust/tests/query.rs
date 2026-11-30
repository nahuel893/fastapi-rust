//! Query parameters (`Query<T>`), through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use fastapi_rust::{FastApi, Field, Json, OperationError, ParamValues, Params, Query, RouteError};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `GET uri` to the app in-process and returns what came back.
async fn get(app: FastApi, uri: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The JSON body of `GET uri`, with its status.
async fn get_json(app: FastApi, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = get(app, uri).await;
    (status, serde_json::from_str(&body).unwrap())
}

const INT_PARSING: &str = "Input should be a valid integer, unable to parse string as an integer";

/// Two required parameters.
struct Required {
    q: String,
    limit: u32,
}

impl Params for Required {
    type Values = (String, u32);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("q"), Field::new("limit"))
    }

    fn from_values((q, limit): Self::Values) -> Self {
        Self { q, limit }
    }
}

fn required() -> FastApi {
    FastApi::new().get(
        "/search",
        |Query(Required { q, limit }): Query<Required>| async move {
            Json(json!({"q": q, "limit": limit}))
        },
    )
}

#[tokio::test]
async fn required_parameters_reach_the_handler_as_their_types() {
    let (status, body) = get_json(required(), "/search?q=rust&limit=25").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"q": "rust", "limit": 25}));
}

#[tokio::test]
async fn a_missing_required_parameter_is_a_missing_error() {
    let (status, headers, body) = get(required(), "/search?limit=1").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        body,
        r#"{"detail":[{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}]}"#
    );
}

#[tokio::test]
async fn a_badly_typed_parameter_is_reported_with_its_input() {
    let (status, body) = get_json(required(), "/search?q=a&limit=ten").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "int_parsing", "loc": ["query", "limit"], "msg": INT_PARSING, "input": "ten"},
        ]})
    );
}

#[tokio::test]
async fn no_query_string_is_the_same_as_an_empty_one() {
    let (status, without) = get_json(required(), "/search").await;
    let (_, empty) = get_json(required(), "/search?").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(without, empty);
    assert_eq!(
        without,
        json!({"detail": [
            {"type": "missing", "loc": ["query", "q"], "msg": "Field required", "input": null},
            {"type": "missing", "loc": ["query", "limit"], "msg": "Field required", "input": null},
        ]})
    );
}

#[tokio::test]
async fn unknown_parameters_are_ignored() {
    let (status, body) = get_json(required(), "/search?x=1&q=rust&y&limit=2&z=%FF").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"q": "rust", "limit": 2}));
}

#[tokio::test]
async fn a_scalar_sent_twice_takes_the_last_value() {
    let (status, body) = get_json(required(), "/search?q=a&limit=1&q=b&limit=2").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"q": "b", "limit": 2}));
}

#[tokio::test]
async fn a_scalar_sent_twice_is_validated_on_the_last_value_only() {
    let (_, first_bad) = get_json(required(), "/search?q=a&limit=x&limit=2").await;
    let (status, last_bad) = get_json(required(), "/search?q=a&limit=2&limit=x").await;

    assert_eq!(first_bad, json!({"q": "a", "limit": 2}));
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(last_bad["detail"][0]["input"], "x");
}

#[tokio::test]
async fn a_present_but_empty_value_is_the_empty_text() {
    for uri in ["/search?q=&limit=", "/search?q&limit"] {
        let (status, body) = get_json(required(), uri).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
        assert_eq!(
            body,
            json!({"detail": [
                {"type": "int_parsing", "loc": ["query", "limit"], "msg": INT_PARSING, "input": ""},
            ]}),
            "{uri}"
        );
    }
    let (status, body) = get_json(required(), "/search?q=&limit=0").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"q": "", "limit": 0}));
}

#[tokio::test]
async fn values_are_form_decoded() {
    let (_, body) = get_json(
        required(),
        "/search?q=red+shoes%2Bsocks%20caf%C3%A9&limit=%32",
    )
    .await;

    assert_eq!(body, json!({"q": "red shoes+socks café", "limit": 2}));
}

#[tokio::test]
async fn names_are_form_decoded_too() {
    let (_, body) = get_json(required(), "/search?%71=rust&lim%69t=3").await;

    assert_eq!(body, json!({"q": "rust", "limit": 3}));
}

#[tokio::test]
async fn invalid_utf_8_becomes_the_replacement_character() {
    let (status, body) = get_json(required(), "/search?q=a%FFb&limit=1").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"q": "a\u{FFFD}b", "limit": 1}));
}

/// Three parameters with defaults, of three types.
struct Page {
    skip: u32,
    limit: u32,
    order: String,
}

impl Params for Page {
    type Values = (u32, u32, String);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("skip").default(0),
            Field::new("limit").default(10),
            Field::new("order").default("name".to_owned()),
        )
    }

    fn from_values((skip, limit, order): Self::Values) -> Self {
        Self { skip, limit, order }
    }
}

fn page() -> FastApi {
    FastApi::new().get("/items", |Query(page): Query<Page>| async move {
        Json(json!({"skip": page.skip, "limit": page.limit, "order": page.order}))
    })
}

/// The OpenAPI operation of `GET path`.
async fn get_operation(app: FastApi, path: &str) -> Value {
    let (_, document) = get_json(app, "/openapi.json").await;
    document["paths"][path]["get"].clone()
}

#[tokio::test]
async fn an_absent_parameter_with_a_default_takes_the_default() {
    let (status, body) = get_json(page(), "/items?limit=3").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"skip": 0, "limit": 3, "order": "name"}));
}

#[tokio::test]
async fn a_sent_parameter_with_a_default_is_still_validated() {
    let (status, body) = get_json(page(), "/items?skip=-1").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["detail"][0]["type"], "greater_than_equal");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "skip"]));
}

#[tokio::test]
async fn a_parameter_with_a_default_is_documented_optional_with_schema_default() {
    let operation = get_operation(page(), "/items").await;

    assert_eq!(
        operation["parameters"],
        json!([
            {"name": "skip", "in": "query", "required": false,
             "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 0}},
            {"name": "limit", "in": "query", "required": false,
             "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 10}},
            {"name": "order", "in": "query", "required": false,
             "schema": {"type": "string", "default": "name"}},
        ])
    );
}

#[tokio::test]
async fn a_request_without_the_parameters_gets_exactly_the_published_defaults() {
    // Review Focus 2: the default is declared once and drives both.
    let operation = get_operation(page(), "/items").await;
    let (_, body) = get_json(page(), "/items").await;

    for parameter in operation["parameters"].as_array().unwrap() {
        let name = parameter["name"].as_str().unwrap();
        assert_eq!(body[name], parameter["schema"]["default"], "{name}");
    }
}

/// The `Search` of the plan: required, defaults, a repeated and an optional
/// parameter.
struct Search {
    q: String,
    skip: u32,
    limit: u32,
    tags: Vec<String>,
    sort: Option<String>,
}

impl Params for Search {
    type Values = (String, u32, u32, Vec<String>, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("q"),
            Field::new("skip").default(0),
            Field::new("limit").default(10),
            Field::new("tags"),
            Field::new("sort"),
        )
    }

    fn from_values((q, skip, limit, tags, sort): Self::Values) -> Self {
        Self {
            q,
            skip,
            limit,
            tags,
            sort,
        }
    }
}

fn search() -> FastApi {
    FastApi::new().get("/search", |Query(search): Query<Search>| async move {
        Json(json!({
            "q": search.q,
            "skip": search.skip,
            "limit": search.limit,
            "tags": search.tags,
            "sort": search.sort,
        }))
    })
}

#[tokio::test]
async fn an_absent_option_is_none_and_a_sent_one_is_some() {
    let (_, absent) = get_json(search(), "/search?q=a").await;
    let (_, sent) = get_json(search(), "/search?q=a&sort=price&sort=name").await;

    assert_eq!(absent["sort"], Value::Null);
    assert_eq!(sent["sort"], "name");
}

#[tokio::test]
async fn a_vec_takes_every_occurrence_in_order_and_none_is_empty() {
    let (_, none) = get_json(search(), "/search?q=a").await;
    let (_, some) = get_json(search(), "/search?tags=b&q=a&tags=a&tags=&tags=b").await;

    assert_eq!(none["tags"], json!([]));
    assert_eq!(some["tags"], json!(["b", "a", "", "b"]));
}

/// Repeated and optional numbers, to see their item errors.
struct Numbers {
    ids: Vec<u8>,
    page: Option<u8>,
}

impl Params for Numbers {
    type Values = (Vec<u8>, Option<u8>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("ids"), Field::new("page"))
    }

    fn from_values((ids, page): Self::Values) -> Self {
        Self { ids, page }
    }
}

fn numbers() -> FastApi {
    FastApi::new().get("/n", |Query(n): Query<Numbers>| async move {
        Json(json!({"ids": n.ids, "page": n.page}))
    })
}

#[tokio::test]
async fn a_bad_item_of_a_vec_is_located_at_its_index() {
    let (status, body) = get_json(numbers(), "/n?ids=1&ids=x&ids=3&ids=300").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "int_parsing", "loc": ["query", "ids", 1], "msg": INT_PARSING, "input": "x"},
            {"type": "less_than_equal", "loc": ["query", "ids", 3],
             "msg": "Input should be less than or equal to 255", "input": "300", "ctx": {"le": 255}},
        ]})
    );
}

#[tokio::test]
async fn a_bad_option_is_an_error_not_none() {
    let (status, body) = get_json(numbers(), "/n?page=x").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "int_parsing", "loc": ["query", "page"], "msg": INT_PARSING, "input": "x"},
        ]})
    );
}

#[tokio::test]
async fn several_invalid_parameters_are_all_reported_in_declaration_order() {
    // Review Focus 1: a missing required one, a badly typed one, a bad item
    // inside a repeated one, each with its own `loc`. The query string lists
    // them in another order than the declaration.
    let app = FastApi::new().get("/s", |Query(_): Query<Mixed>| async { "ok" });

    let (status, body) = get_json(app, "/s?tags=1&tags=x&limit=ten&tags=y").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        json!({"detail": [
            {"type": "missing", "loc": ["query", "q"], "msg": "Field required", "input": null},
            {"type": "int_parsing", "loc": ["query", "limit"], "msg": INT_PARSING, "input": "ten"},
            {"type": "int_parsing", "loc": ["query", "tags", 1], "msg": INT_PARSING, "input": "x"},
            {"type": "int_parsing", "loc": ["query", "tags", 2], "msg": INT_PARSING, "input": "y"},
        ]})
    );
}

/// `q` required, `limit` with a default, `tags` repeated numbers.
struct Mixed;

impl Params for Mixed {
    type Values = (String, u32, Vec<i32>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("q"),
            Field::new("limit").default(10),
            Field::new("tags"),
        )
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

#[tokio::test]
async fn option_and_vec_are_documented_optional_with_their_schemas() {
    let operation = get_operation(search(), "/search").await;

    assert_eq!(
        operation["parameters"],
        json!([
            {"name": "q", "in": "query", "required": true, "schema": {"type": "string"}},
            {"name": "skip", "in": "query", "required": false,
             "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 0}},
            {"name": "limit", "in": "query", "required": false,
             "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32, "default": 10}},
            {"name": "tags", "in": "query", "required": false,
             "schema": {"type": "array", "items": {"type": "string"}}},
            {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}},
        ])
    );
    assert_eq!(
        operation["responses"]["422"],
        json!({"description": "Validation Error"})
    );
}

/// One optional parameter, `sort`.
struct Sort(Option<String>);

impl Params for Sort {
    type Values = (Option<String>,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("sort"),)
    }

    fn from_values((sort,): Self::Values) -> Self {
        Self(sort)
    }
}

#[tokio::test]
async fn two_query_arguments_with_distinct_names_share_a_handler() {
    let app = || {
        FastApi::new().get(
            "/items",
            |Query(page): Query<Page>, Query(Sort(sort)): Query<Sort>| async move {
                Json(json!({"limit": page.limit, "sort": sort}))
            },
        )
    };

    let (status, body) = get_json(app(), "/items?sort=name&limit=2").await;
    let operation = get_operation(app(), "/items").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"limit": 2, "sort": "name"}));
    let names: Vec<&str> = operation["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["skip", "limit", "order", "sort"]);
}

#[test]
fn two_query_arguments_with_a_shared_name_are_a_registration_error() {
    let app = FastApi::new().get(
        "/search",
        |Query(_): Query<Required>, Query(_): Query<Search>| async { "" },
    );

    let errors = app.into_router().unwrap_err().errors().to_vec();

    assert!(
        matches!(
            &errors[..],
            [RouteError::InvalidHandler {
                error: OperationError::DuplicateParameter { name, .. },
                ..
            }] if name == "q"
        ),
        "{errors:?}"
    );
}

#[tokio::test]
async fn the_query_string_does_not_change_routing_or_path_parameters() {
    let app = FastApi::new().get(
        "/items/{id}",
        |fastapi_rust::Path(id): fastapi_rust::Path<u32>, Query(Sort(sort)): Query<Sort>| async move {
            Json(json!({"id": id, "sort": sort}))
        },
    );

    let (status, body) = get_json(app, "/items/7?sort=a&id=9").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"id": 7, "sort": "a"}));
}

/// Defines a `Params` type with one `$ty` field named `$name` whose default
/// is `$default`, and checks that a route reading it is rejected with
/// `InvalidDefault` naming the field.
macro_rules! assert_default_refused {
    ($group:ident, $ty:ty, $name:literal, $default:expr) => {{
        struct $group;
        impl Params for $group {
            type Values = ($ty,);
            fn fields() -> <Self::Values as ParamValues>::Fields {
                (Field::new($name).default($default),)
            }
            fn from_values(_: Self::Values) -> Self {
                Self
            }
        }
        let app = FastApi::new().get("/f", |Query(_): Query<$group>| async { "" });

        let errors = app.into_router().unwrap_err().errors().to_vec();

        assert!(
            matches!(
                &errors[..],
                [RouteError::InvalidHandler {
                    error: OperationError::InvalidDefault { name, .. },
                    ..
                }] if name == $name
            ),
            "{errors:?}"
        );
    }};
}

#[test]
fn a_default_without_a_json_form_is_a_registration_error() {
    assert_default_refused!(Nan64, f64, "nan64", f64::NAN);
    assert_default_refused!(Inf64, f64, "inf64", f64::INFINITY);
    assert_default_refused!(NegInf64, f64, "ninf64", f64::NEG_INFINITY);
    assert_default_refused!(Nan32, f32, "nan32", f32::NAN);
    assert_default_refused!(Inf32, f32, "inf32", f32::INFINITY);
    assert_default_refused!(NegInf32, f32, "ninf32", f32::NEG_INFINITY);
}

#[tokio::test]
async fn a_finite_float_default_is_still_published_and_used() {
    struct Ratio(f64);
    impl Params for Ratio {
        type Values = (f64,);
        fn fields() -> <Self::Values as ParamValues>::Fields {
            (Field::new("ratio").default(0.5),)
        }
        fn from_values((ratio,): Self::Values) -> Self {
            Self(ratio)
        }
    }
    let app = || {
        FastApi::new().get("/r", |Query(Ratio(ratio)): Query<Ratio>| async move {
            Json(json!(ratio))
        })
    };

    let (status, body) = get_json(app(), "/r").await;
    let operation = get_operation(app(), "/r").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!(0.5));
    assert_eq!(operation["parameters"][0]["schema"]["default"], json!(0.5));
}

#[tokio::test]
async fn the_errors_of_every_argument_are_reported_in_one_422() {
    // Each argument is its own extractor; fastapi-rust reads them all and joins
    // their errors in argument order, as FastAPI reports every parameter.
    let two_queries = FastApi::new().get(
        "/two",
        |Query(_): Query<Required>, Query(_): Query<Numbers>| async { "" },
    );
    let path_and_query = FastApi::new().get(
        "/items/{id}",
        |fastapi_rust::Path(_): fastapi_rust::Path<u32>, Query(_): Query<Required>| async { "" },
    );

    let (status, body) = get_json(two_queries, "/two?limit=x&page=y").await;
    let (path_status, path_body) = get_json(path_and_query, "/items/abc?limit=x").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(path_status, StatusCode::UNPROCESSABLE_ENTITY);
    let locs: Vec<&Value> = body["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["loc"])
        .collect();
    assert_eq!(
        locs,
        [
            &json!(["query", "q"]),
            &json!(["query", "limit"]),
            &json!(["query", "page"]),
        ]
    );
    let path_locs: Vec<&Value> = path_body["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["loc"])
        .collect();
    assert_eq!(
        path_locs,
        [
            &json!(["path", "id"]),
            &json!(["query", "q"]),
            &json!(["query", "limit"]),
        ]
    );
}

/// Query parameters whose schema is a named component.
mod named_schema {
    use fastapi_rust::{
        Definitions, FastApi, Field, FromParam, JsonSchema, ParamError, ParamValues, Params, Query,
        Schema,
    };
    use serde_json::json;

    use super::get_json;

    #[derive(Debug)]
    struct UserId(u32);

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

    struct ByUser {
        uid: UserId,
        also: Option<UserId>,
        many: Vec<UserId>,
    }

    impl Params for ByUser {
        type Values = (UserId, Option<UserId>, Vec<UserId>);

        fn fields() -> <Self::Values as ParamValues>::Fields {
            (Field::new("uid"), Field::new("also"), Field::new("many"))
        }

        fn from_values((uid, also, many): Self::Values) -> Self {
            Self { uid, also, many }
        }
    }

    fn app() -> FastApi {
        FastApi::new().get("/search", |Query(by): Query<ByUser>| async move {
            format!(
                "{} {:?} {}",
                by.uid.0,
                by.also.map(|uid| uid.0),
                by.many.len()
            )
        })
    }

    #[tokio::test]
    async fn named_parameter_schemas_are_published_as_a_component() {
        let (_, document) = get_json(app(), "/openapi.json").await;
        let parameters = &document["paths"]["/search"]["get"]["parameters"];

        assert_eq!(
            parameters[0]["schema"],
            json!({"$ref": "#/components/schemas/UserId"})
        );
        assert_eq!(
            parameters[1]["schema"],
            json!({"$ref": "#/components/schemas/UserId"})
        );
        assert_eq!(
            parameters[2]["schema"],
            json!({"type": "array", "items": {"$ref": "#/components/schemas/UserId"}}),
        );
        assert_eq!(
            document["components"]["schemas"],
            json!({"UserId": u32::schema().to_value()})
        );
    }

    #[tokio::test]
    async fn a_named_parameter_still_reads_its_value() {
        let app = app().into_router().unwrap();
        let request = axum::http::Request::get("/search?uid=3&many=1&many=2")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = tower::ServiceExt::oneshot(app, request).await.unwrap();
        let body = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap();

        assert_eq!(body.to_bytes(), "3 None 2");
    }
}
