//! The extension point: handler arguments that describe themselves to the
//! OpenAPI document.
//!
//! Everything here is written as a user of the crate would: the extractors
//! are defined in this file, implementing `OperationInput` and `axum`'s
//! extractor traits, without touching the library.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]
// `axum`'s extractor traits are async; these extractors need no `.await`.
#![allow(clippy::unused_async_trait_impl)]

use std::marker::PhantomData;

use axum::body::Body;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, Uri};
use fastapi_rust::{
    Endpoint, FastApi, JsonSchema, Method, Operation, OperationError, OperationInput, Parameter,
    ParameterLocation, PathTemplate, RequestBody, RouteError, RouteInfo, Schema,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends one request to the app in-process and returns the status and body.
async fn send(app: FastApi, request: Request) -> (StatusCode, String) {
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn get(path: &str) -> Request {
    Request::builder().uri(path).body(Body::empty()).unwrap()
}

/// The OpenAPI operation of `method` at `path`.
async fn operation(app: FastApi, path: &str, method: &str) -> Value {
    let (status, body) = send(app, get("/openapi.json")).await;
    assert_eq!(status, StatusCode::OK);
    let document: Value = serde_json::from_str(&body).unwrap();
    document["paths"][path][method].clone()
}

/// The errors `into_router` reports for `app`.
fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

const OK: &str = r#"{"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#;

// A header extractor, as a user would write it.

/// The `x-api-key` header; requests without it are rejected with 401.
struct ApiKey(String);

impl<S: Send + Sync> FromRequestParts<S> for ApiKey {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .headers
            .get("x-api-key")
            .and_then(|value| value.to_str().ok())
            .map(|value| ApiKey(value.to_owned()))
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}

impl OperationInput for ApiKey {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_parameter(Parameter::new(
            ParameterLocation::Header,
            "x-api-key",
            true,
            String::schema(),
        ))
    }
}

// A body extractor, as a user would write it.

/// The whole body as UTF-8 text.
struct Text(String);

impl<S: Send + Sync> FromRequest<S> for Text {
    type Rejection = StatusCode;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let text = String::from_request(request, state)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        Ok(Text(text))
    }
}

impl OperationInput for Text {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.set_request_body(RequestBody::new("text/plain", true, JsonSchema::String))
    }
}

#[tokio::test]
async fn user_extractors_document_themselves_and_work_at_request_time() {
    let app = || {
        FastApi::new().post(
            "/notes",
            |ApiKey(key): ApiKey, Text(text): Text| async move { format!("{key}:{text}") },
        )
    };
    let request = |key: Option<&str>| {
        let mut builder = Request::builder().method("POST").uri("/notes");
        if let Some(key) = key {
            builder = builder.header("x-api-key", key);
        }
        builder.body(Body::from("hello")).unwrap()
    };

    let documented = operation(app(), "/notes", "post").await;
    let (status, body) = send(app(), request(Some("secret"))).await;
    let (rejected, _) = send(app(), request(None)).await;

    assert_eq!(
        documented.to_string(),
        concat!(
            r#"{"parameters":[{"name":"x-api-key","in":"header","required":true,"schema":{"type":"string"}}],"#,
            r#""requestBody":{"content":{"text/plain":{"schema":{"type":"string"}}},"required":true},"#,
            r#""responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#
        )
    );
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "secret:hello");
    assert_eq!(rejected, StatusCode::UNAUTHORIZED);
}

// Extractors that only describe, to drive `Operation` from a test.

/// What a `Declare<D>` argument says about the operation.
trait Description {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
}

/// An argument that always extracts and describes the operation as `D` says.
struct Declare<D>(PhantomData<D>);

impl<S: Send + Sync, D> FromRequestParts<S> for Declare<D> {
    type Rejection = StatusCode;

    async fn from_request_parts(_parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Declare(PhantomData))
    }
}

impl<D: Description> OperationInput for Declare<D> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        D::describe(route, operation)
    }
}

/// Every template parameter is an integer.
struct IntegerPath;

impl Description for IntegerPath {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let count = route.template().param_names().count();
        operation.set_path_parameters(route, vec![u32::schema(); count])
    }
}

/// Two path parameters, whatever the template says.
struct TwoPathStrings;

impl Description for TwoPathStrings {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.set_path_parameters(route, vec![JsonSchema::String, JsonSchema::String])
    }
}

/// A path parameter declared as if it were any other parameter.
struct PathAsParameter;

impl Description for PathAsParameter {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_parameter(Parameter::new(
            ParameterLocation::Path,
            "id",
            true,
            JsonSchema::String,
        ))
    }
}

/// A request body, declared from a parts extractor.
struct PlainBody;

impl Description for PlainBody {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.set_request_body(RequestBody::new("text/plain", false, JsonSchema::String))
    }
}

/// An optional query parameter and a cookie, and the operation may answer
/// 422.
struct QueryAndCookie;

impl Description for QueryAndCookie {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_parameter(Parameter::new(
            ParameterLocation::Query,
            "q",
            false,
            <Option<String>>::schema(),
        ))?;
        operation.add_parameter(Parameter::new(
            ParameterLocation::Cookie,
            "session",
            true,
            JsonSchema::String,
        ))?;
        operation.may_fail_validation();
        Ok(())
    }
}

/// Reports what `RouteInfo` says, through the error it causes.
struct EchoRoute;

impl Description for EchoRoute {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        assert_eq!(route.method(), Method::Put);
        assert_eq!(route.template().to_string(), "/a/{x}/b/{y}");
        operation.may_fail_validation();
        Ok(())
    }
}

#[tokio::test]
async fn path_parameters_come_first_in_template_order_then_the_rest_as_added() {
    let app = FastApi::new().get(
        "/users/{user_id}/items/{item_id}",
        |_: ApiKey, _: Declare<IntegerPath>, _: Declare<QueryAndCookie>| async { "ok" },
    );

    let documented = operation(app, "/users/{user_id}/items/{item_id}", "get").await;

    assert_eq!(
        documented.to_string(),
        concat!(
            r#"{"parameters":["#,
            r#"{"name":"user_id","in":"path","required":true,"schema":{"type":"integer","minimum":0,"maximum":4294967295}},"#,
            r#"{"name":"item_id","in":"path","required":true,"schema":{"type":"integer","minimum":0,"maximum":4294967295}},"#,
            r#"{"name":"x-api-key","in":"header","required":true,"schema":{"type":"string"}},"#,
            r#"{"name":"q","in":"query","required":false,"schema":{"anyOf":[{"type":"string"},{"type":"null"}]}},"#,
            r#"{"name":"session","in":"cookie","required":true,"schema":{"type":"string"}}"#,
            r#"],"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}},"422":{"description":"Validation Error"}}}"#
        )
    );
}

#[tokio::test]
async fn the_route_info_names_the_method_and_the_template() {
    let app = FastApi::new().put("/a/{x}/b/{y}", |_: Declare<EchoRoute>| async { "ok" });

    let documented = operation(app, "/a/{x}/b/{y}", "put").await;

    assert_eq!(
        documented["responses"]["422"],
        json!({"description": "Validation Error"})
    );
}

#[tokio::test]
async fn a_template_parameter_nobody_declares_is_documented_as_a_required_string() {
    // Review Focus 1: an OpenAPI document with an undeclared template
    // parameter is invalid, so the route still documents it.
    let app = || {
        FastApi::new()
            .get("/items/{id}", || async { "item" })
            .get("/users/{user_id}/items/{item_id}", |_: HeaderMap| async {
                "item"
            })
    };

    let one = operation(app(), "/items/{id}", "get").await;
    let two = operation(app(), "/users/{user_id}/items/{item_id}", "get").await;
    let (status, body) = send(app(), get("/items/abc")).await;

    assert_eq!(
        one.to_string(),
        concat!(
            r#"{"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"#,
            r#""responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#
        )
    );
    assert_eq!(
        two.to_string(),
        concat!(
            r#"{"parameters":["#,
            r#"{"name":"user_id","in":"path","required":true,"schema":{"type":"string"}},"#,
            r#"{"name":"item_id","in":"path","required":true,"schema":{"type":"string"}}"#,
            r#"],"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#
        )
    );
    assert_eq!((status, body.as_str()), (StatusCode::OK, "item"));
}

#[tokio::test]
async fn an_operation_without_parameters_is_rendered_as_before() {
    let app = FastApi::new().get("/", || async { "hello" });

    let documented = operation(app, "/", "get").await;

    assert_eq!(documented.to_string(), OK);
}

#[tokio::test]
async fn handlers_reading_request_parts_still_register_and_describe_nothing() {
    let app = || {
        FastApi::new()
            .get("/", || async { "none" })
            .get("/headers", |headers: HeaderMap| async move {
                headers.len().to_string()
            })
            .get("/method", |method: axum::http::Method| async move {
                method.to_string()
            })
            .get("/uri", |uri: Uri| async move { uri.to_string() })
            .post("/request", |request: Request| async move {
                request.uri().to_string()
            })
            .get(
                "/all",
                |_: HeaderMap, _: axum::http::Method, _: Uri, _: Request| async { "all" },
            )
    };

    for (path, method) in [
        ("/", "get"),
        ("/headers", "get"),
        ("/method", "get"),
        ("/uri", "get"),
        ("/request", "post"),
        ("/all", "get"),
    ] {
        assert_eq!(
            operation(app(), path, method).await.to_string(),
            OK,
            "{path}"
        );
    }
    assert_eq!(send(app(), get("/method")).await.1, "GET");
    assert_eq!(send(app(), get("/uri")).await.1, "/uri");
    assert_eq!(
        send(app(), get("/all")).await,
        (StatusCode::OK, "all".to_owned())
    );
}

#[test]
fn every_operation_error_is_reported_as_an_invalid_handler() {
    let app = FastApi::new()
        .get("/items/{id}", |_: Declare<TwoPathStrings>| async {
            "count"
        })
        .get(
            "/a/{id}",
            |_: Declare<IntegerPath>, _: Declare<IntegerPath>| async { "twice" },
        )
        .get("/b", |_: ApiKey, _: ApiKey| async { "same header" })
        .post("/c", |_: Declare<PlainBody>, _: Text| async {
            "two bodies"
        })
        .get("/d/{id}", |_: Declare<PathAsParameter>| async { "path" });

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
                path: "/a/{id}".to_owned(),
                error: OperationError::DuplicatePathExtractor,
            },
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/b".to_owned(),
                error: OperationError::DuplicateParameter {
                    location: ParameterLocation::Header,
                    name: "x-api-key".to_owned(),
                },
            },
            RouteError::InvalidHandler {
                method: Method::Post,
                path: "/c".to_owned(),
                error: OperationError::DuplicateRequestBody,
            },
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/d/{id}".to_owned(),
                error: OperationError::PathParameterNotAllowed,
            },
        ]
    );
}

#[test]
fn an_invalid_handler_names_the_route_and_the_cause() {
    let messages: Vec<String> = build_errors(
        FastApi::new()
            .get("/items/{id}", |_: Declare<TwoPathStrings>| async {
                "count"
            })
            .get(
                "/a/{id}",
                |_: Declare<IntegerPath>, _: Declare<IntegerPath>| async { "twice" },
            )
            .get("/b", |_: ApiKey, _: ApiKey| async { "same header" })
            .post("/c", |_: Declare<PlainBody>, _: Text| async {
                "two bodies"
            })
            .get("/d/{id}", |_: Declare<PathAsParameter>| async { "path" }),
    )
    .iter()
    .map(ToString::to_string)
    .collect();

    assert_eq!(
        messages,
        [
            "GET `/items/{id}`: the handler declares 2 path parameters, the path has 1",
            "GET `/a/{id}`: the handler reads the path parameters more than once",
            "GET `/b`: the handler declares the header parameter `x-api-key` more than once",
            "POST `/c`: the handler reads the request body more than once",
            "GET `/d/{id}`: path parameters are declared with `set_path_parameters`, \
             not `add_parameter`",
        ]
    );
}

#[test]
fn header_names_are_compared_without_regard_to_case() {
    struct Lowercase;
    impl Description for Lowercase {
        fn describe(
            _route: &RouteInfo<'_>,
            operation: &mut Operation,
        ) -> Result<(), OperationError> {
            operation.add_parameter(Parameter::new(
                ParameterLocation::Header,
                "X-Api-Key",
                true,
                JsonSchema::String,
            ))
        }
    }

    let errors =
        build_errors(FastApi::new().get("/", |_: ApiKey, _: Declare<Lowercase>| async { "ok" }));

    assert_eq!(
        errors,
        [RouteError::InvalidHandler {
            method: Method::Get,
            path: "/".to_owned(),
            error: OperationError::DuplicateParameter {
                location: ParameterLocation::Header,
                name: "X-Api-Key".to_owned(),
            },
        }]
    );
}

#[test]
fn a_rejected_handler_leaves_the_route_free() {
    // The route was not registered, so registering it again with a valid
    // handler is not a duplicate.
    let app = FastApi::new()
        .get("/b", |_: ApiKey, _: ApiKey| async { "same header" })
        .get("/b", || async { "fine" });

    assert_eq!(build_errors(app).len(), 1);
}

#[test]
fn the_same_name_in_two_locations_is_not_a_duplicate() {
    struct QueryKey;
    impl Description for QueryKey {
        fn describe(
            _route: &RouteInfo<'_>,
            operation: &mut Operation,
        ) -> Result<(), OperationError> {
            operation.add_parameter(Parameter::new(
                ParameterLocation::Query,
                "x-api-key",
                true,
                JsonSchema::String,
            ))
        }
    }

    let router = FastApi::new()
        .get("/", |_: ApiKey, _: Declare<QueryKey>| async { "ok" })
        .into_router();

    assert!(router.is_ok());
}

/// A parameter with an empty name.
struct EmptyName;

impl Description for EmptyName {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_parameter(Parameter::new(
            ParameterLocation::Query,
            "",
            false,
            JsonSchema::String,
        ))
    }
}

/// A request body with an empty content type.
struct EmptyContentType;

impl Description for EmptyContentType {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.set_request_body(RequestBody::new("", true, JsonSchema::String))
    }
}

#[test]
fn empty_parameter_names_and_content_types_are_rejected() {
    let errors = build_errors(
        FastApi::new()
            .get("/a", |_: Declare<EmptyName>| async { "name" })
            .post("/b", |_: Declare<EmptyContentType>| async { "body" }),
    );

    assert_eq!(
        errors,
        [
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/a".to_owned(),
                error: OperationError::EmptyParameterName,
            },
            RouteError::InvalidHandler {
                method: Method::Post,
                path: "/b".to_owned(),
                error: OperationError::EmptyContentType,
            },
        ]
    );
    assert_eq!(
        errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "GET `/a`: the handler declares a parameter with an empty name",
            "POST `/b`: the handler declares a request body with an empty content type",
        ]
    );
}

#[test]
fn an_extractor_can_be_described_without_an_app() {
    let template = PathTemplate::parse("/users/{user_id}/items/{item_id}").unwrap();
    let route = RouteInfo::new(Method::Get, &template);
    let mut operation = Operation::default();

    <Declare<IntegerPath> as OperationInput>::describe(&route, &mut operation).unwrap();
    ApiKey::describe(&route, &mut operation).unwrap();

    assert_eq!(route.method(), Method::Get);
    assert_eq!(route.template(), &template);
    assert_eq!(
        operation.to_value(),
        json!({
            "parameters": [
                {"name": "user_id", "in": "path", "required": true,
                 "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32}},
                {"name": "item_id", "in": "path", "required": true,
                 "schema": {"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32}},
                {"name": "x-api-key", "in": "header", "required": true,
                 "schema": {"type": "string"}},
            ],
            "responses": {"200": {"description": "Successful Response"}},
        })
    );
}

#[test]
fn a_handler_can_be_described_without_an_app() {
    fn describe<H: Endpoint<T>, T>(_handler: &H, route: &RouteInfo<'_>) -> Operation {
        let mut operation = Operation::default();
        H::describe(route, &mut operation).unwrap();
        operation
    }
    let template = PathTemplate::parse("/notes").unwrap();
    let route = RouteInfo::new(Method::Post, &template);

    let operation = describe(&|_: ApiKey, _: Text| async { "ok" }, &route);

    assert_eq!(
        operation.to_value()["requestBody"],
        json!({"content": {"text/plain": {"schema": {"type": "string"}}}, "required": true})
    );
    assert_eq!(operation.to_value()["parameters"][0]["name"], "x-api-key");
}
