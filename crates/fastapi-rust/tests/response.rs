//! Responses: what a route answers, documented from its handler's return
//! type, through the public API.
//!
//! Documents are compared as exact text, so the order of statuses and keys is
//! part of what is checked.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use std::borrow::Cow;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use fastapi_rust::{
    Accepted, Created, Endpoint, ErrorDetail, FastApi, HttpError, Json, JsonSchema, Loc, Method,
    NoContent, Operation, OperationError, OperationOutput, Path, PathTemplate, ResponseDoc,
    RouteError, RouteInfo, Schema, Status, StatusError, Undocumented, ValidationError,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `method path` to the app in-process; returns status, headers and body.
async fn send(app: FastApi, method: &str, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The OpenAPI operation of `method` at `path`, as compact JSON text.
async fn operation(app: FastApi, method: &str, path: &str) -> String {
    let (status, _, body) = send(app, "GET", "/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    let document: Value = serde_json::from_str(&body).unwrap();
    document["paths"][path][method].to_string()
}

/// The errors `into_router` reports for `app`.
fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

/// The content type of a response, as the server sends it.
fn content_type(headers: &HeaderMap) -> &str {
    headers[header::CONTENT_TYPE].to_str().unwrap()
}

/// The rendering of an operation that documents nothing: the bytes every
/// route had before responses were documented.
const OK: &str = r#"{"responses":{"200":{"description":"Successful Response"}}}"#;

fn json_u32() -> ResponseDoc {
    ResponseDoc::content("application/json", u32::schema())
}

const JSON_U32: &str = r#""content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":4294967295}}}"#;

// The `Operation` building blocks.

#[test]
fn an_operation_that_documents_nothing_renders_as_before() {
    assert_eq!(Operation::default().to_value().to_string(), OK);
}

#[test]
fn an_empty_200_renders_like_the_default() {
    let mut operation = Operation::default();
    operation.add_response(200, ResponseDoc::empty()).unwrap();

    assert_eq!(operation.to_value().to_string(), OK);
}

#[test]
fn a_documented_status_replaces_the_default_200() {
    let mut operation = Operation::default();
    operation.add_response(201, json_u32()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        format!(r#"{{"responses":{{"201":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
}

#[test]
fn statuses_render_in_ascending_order_with_their_descriptions() {
    let mut operation = Operation::default();
    operation
        .add_response(
            404,
            ResponseDoc::content("text/plain; charset=utf-8", JsonSchema::String),
        )
        .unwrap();
    operation.add_response(299, ResponseDoc::empty()).unwrap();
    operation.add_response(200, json_u32()).unwrap();
    operation.add_response(599, ResponseDoc::empty()).unwrap();
    operation.add_response(101, ResponseDoc::empty()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        concat!(
            r#"{"responses":{"#,
            r#""101":{"description":"Switching Protocols"},"#,
            r#""200":{"description":"Successful Response","content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":4294967295}}}},"#,
            r#""299":{"description":"Successful Response"},"#,
            r#""404":{"description":"Not Found","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}},"#,
            r#""599":{"description":"Additional Response"}}}"#,
        )
    );
}

#[test]
fn the_validation_entry_is_unchanged_and_sorted_among_the_others() {
    let mut operation = Operation::default();
    operation.may_fail_validation();
    operation.add_response(500, ResponseDoc::empty()).unwrap();
    operation.add_response(201, ResponseDoc::empty()).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        concat!(
            r#"{"responses":{"#,
            r#""201":{"description":"Successful Response"},"#,
            r#""422":{"description":"Validation Error"},"#,
            r#""500":{"description":"Internal Server Error"}}}"#,
        )
    );
}

#[test]
fn a_422_the_handler_documents_is_kept_over_the_validation_entry() {
    let mut operation = Operation::default();
    operation.may_fail_validation();
    operation.add_response(422, json_u32()).unwrap();

    assert_eq!(
        operation.to_value()["responses"]["422"]["description"],
        "Unprocessable Entity"
    );
}

#[test]
fn the_same_response_documented_twice_is_accepted_once() {
    let mut operation = Operation::default();
    operation.add_response(200, json_u32()).unwrap();
    operation.add_response(200, json_u32()).unwrap();

    let expected =
        format!(r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}}}}}}"#);
    assert_eq!(operation.to_value().to_string(), expected);
}

#[test]
fn the_same_status_with_other_content_is_an_error_and_changes_nothing() {
    let mut operation = Operation::default();
    operation.add_response(200, json_u32()).unwrap();
    let before = operation.clone();

    assert_eq!(
        operation.add_response(200, ResponseDoc::content("text/plain", JsonSchema::String)),
        Err(OperationError::ConflictingResponse { status: 200 })
    );
    assert_eq!(
        operation.add_response(200, ResponseDoc::empty()),
        Err(OperationError::ConflictingResponse { status: 200 })
    );
    assert_eq!(operation, before);
}

#[test]
fn content_under_a_body_less_status_is_an_error() {
    for status in [100, 101, 199, 204, 205, 304] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.add_response(status, json_u32()),
            Err(OperationError::ResponseContentNotAllowed { status }),
            "status {status}"
        );
        assert_eq!(operation, Operation::default());
        operation
            .add_response(status, ResponseDoc::empty())
            .unwrap();
    }
}

#[test]
fn a_status_outside_100_to_999_is_an_error() {
    for status in [0, 99, 1000, u16::MAX] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.add_response(status, ResponseDoc::empty()),
            Err(OperationError::InvalidStatus { status })
        );
    }
    let mut operation = Operation::default();
    operation.add_response(100, ResponseDoc::empty()).unwrap();
    operation.add_response(999, ResponseDoc::empty()).unwrap();
}

#[test]
fn an_empty_response_content_type_is_an_error() {
    let mut operation = Operation::default();

    assert_eq!(
        operation.add_response(200, ResponseDoc::content("", JsonSchema::String)),
        Err(OperationError::EmptyResponseContentType { status: 200 })
    );
}

#[test]
fn with_status_moves_every_response_described_inside_to_the_status() {
    let mut operation = Operation::default();
    operation.add_response(404, ResponseDoc::empty()).unwrap();

    operation
        .with_status(201, |inner| {
            inner.add_response(200, json_u32())?;
            inner.may_fail_validation();
            Ok(())
        })
        .unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        format!(
            concat!(
                r#"{{"responses":{{"#,
                r#""201":{{"description":"Successful Response",{json}}},"#,
                r#""404":{{"description":"Not Found"}},"#,
                r#""422":{{"description":"Validation Error"}}}}}}"#,
            ),
            json = JSON_U32
        )
    );
}

#[test]
fn with_status_that_documents_nothing_documents_the_status_without_content() {
    let mut operation = Operation::default();

    operation.with_status(201, |_| Ok(())).unwrap();

    assert_eq!(
        operation.to_value().to_string(),
        r#"{"responses":{"201":{"description":"Successful Response"}}}"#
    );
}

#[test]
fn with_status_rejects_a_status_outside_100_to_999_even_when_nothing_is_documented() {
    for status in [0, 99, 1000, u16::MAX] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.with_status(status, |_| Ok(())),
            Err(OperationError::InvalidStatus { status })
        );
        assert_eq!(
            operation.with_status(status, |inner| inner
                .add_response(200, ResponseDoc::empty())),
            Err(OperationError::InvalidStatus { status })
        );
        assert_eq!(operation, Operation::default());
    }
}

#[test]
fn a_blank_response_content_type_is_an_error() {
    for blank in [" ", "   ", "\t"] {
        let mut operation = Operation::default();

        assert_eq!(
            operation.add_response(200, ResponseDoc::content(blank, JsonSchema::String)),
            Err(OperationError::EmptyResponseContentType { status: 200 }),
            "{blank:?}"
        );
    }
}

#[test]
fn with_status_reports_conflicts_and_leaves_the_responses_unchanged() {
    let mut operation = Operation::default();
    operation.add_response(201, ResponseDoc::empty()).unwrap();
    let before = operation.clone();

    assert_eq!(
        operation.with_status(201, |inner| inner.add_response(200, json_u32())),
        Err(OperationError::ConflictingResponse { status: 201 })
    );
    assert_eq!(operation, before);
    assert_eq!(
        operation.with_status(204, |inner| inner.add_response(200, json_u32())),
        Err(OperationError::ResponseContentNotAllowed { status: 204 })
    );
    assert_eq!(operation, before);
    assert_eq!(
        operation.with_status(201, |_| Err(OperationError::DuplicateRequestBody)),
        Err(OperationError::DuplicateRequestBody)
    );
    assert_eq!(operation, before);
}

#[test]
fn response_errors_explain_themselves() {
    let messages = [
        OperationError::ConflictingResponse { status: 200 },
        OperationError::ResponseContentNotAllowed { status: 204 },
        OperationError::InvalidStatus { status: 1000 },
        OperationError::EmptyResponseContentType { status: 200 },
    ]
    .map(|error| error.to_string());

    assert_eq!(
        messages,
        [
            "the handler documents the 200 response twice, with different content",
            "the handler documents content for the 204 response, which has no body",
            "the handler documents the status 1000, which is not between 100 and 999",
            "the handler documents the 200 response with an empty content type",
        ]
    );
}

// Return types, documented and answered.

const TEXT: &str = r#"{"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#;

#[tokio::test]
async fn json_documents_200_with_the_schema_of_its_value() {
    let app = || FastApi::new().get("/ids", || async { Json(vec![1_u32, 2]) });

    assert_eq!(
        operation(app(), "get", "/ids").await,
        r#"{"responses":{"200":{"description":"Successful Response","content":{"application/json":{"schema":{"type":"array","items":{"type":"integer","minimum":0,"maximum":4294967295}}}}}}}"#
    );
    let (status, headers, body) = send(app(), "GET", "/ids").await;
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (StatusCode::OK, "application/json", "[1,2]")
    );
}

#[tokio::test]
async fn a_json_value_documents_the_empty_schema() {
    let app = FastApi::new().get("/", || async { Json(json!({"any": "thing"})) });

    assert_eq!(
        operation(app, "get", "/").await,
        r#"{"responses":{"200":{"description":"Successful Response","content":{"application/json":{"schema":{}}}}}}"#
    );
}

#[tokio::test]
async fn text_documents_the_content_type_the_server_sends() {
    let app = || {
        FastApi::new()
            .get("/string", || async { String::from("string") })
            .get("/str", || async { "str" })
            .get("/cow", || async { Cow::<'static, str>::Borrowed("cow") })
    };

    for path in ["/string", "/str", "/cow"] {
        assert_eq!(operation(app(), "get", path).await, TEXT, "{path}");
        let (status, headers, body) = send(app(), "GET", path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type(&headers), "text/plain; charset=utf-8");
        assert_eq!(format!("/{body}"), path);
    }
}

#[tokio::test]
async fn html_documents_the_content_type_the_server_sends() {
    let app = || FastApi::new().get("/", || async { Html("<p>hi</p>") });

    assert_eq!(
        operation(app(), "get", "/").await,
        r#"{"responses":{"200":{"description":"Successful Response","content":{"text/html; charset=utf-8":{"schema":{"type":"string"}}}}}}"#
    );
    let (status, headers, body) = send(app(), "GET", "/").await;
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (StatusCode::OK, "text/html; charset=utf-8", "<p>hi</p>")
    );
}

#[tokio::test]
async fn unit_documents_200_without_content() {
    let app = || FastApi::new().post("/ping", || async {});

    assert_eq!(operation(app(), "post", "/ping").await, OK);
    let (status, _, body) = send(app(), "POST", "/ping").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, ""));
}

#[tokio::test]
async fn status_answers_and_documents_its_code_never_200() {
    let app = || {
        FastApi::new().post("/items", || async {
            let created: Status<201, Json<u32>> = Status(Json(7));
            created
        })
    };

    assert_eq!(
        operation(app(), "post", "/items").await,
        format!(r#"{{"responses":{{"201":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
    let (status, headers, body) = send(app(), "POST", "/items").await;
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (StatusCode::CREATED, "application/json", "7")
    );
}

async fn create() -> Created<Json<u32>> {
    Status(Json(1))
}

async fn accept() -> Accepted<String> {
    Status("queued".to_owned())
}

async fn remove() -> NoContent {
    Status(())
}

#[tokio::test]
async fn the_aliases_are_their_status() {
    let app = || {
        FastApi::new()
            .post("/create", create)
            .post("/accept", accept)
            .delete("/remove", remove)
    };

    assert_eq!(
        operation(app(), "post", "/create").await,
        format!(r#"{{"responses":{{"201":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
    assert_eq!(
        operation(app(), "post", "/accept").await,
        TEXT.replace("200", "202")
    );
    assert_eq!(
        operation(app(), "delete", "/remove").await,
        r#"{"responses":{"204":{"description":"Successful Response"}}}"#
    );
    assert_eq!(send(app(), "POST", "/create").await.0, StatusCode::CREATED);
    assert_eq!(send(app(), "POST", "/accept").await.0, StatusCode::ACCEPTED);
    let (status, _, body) = send(app(), "DELETE", "/remove").await;
    assert_eq!((status, body.as_str()), (StatusCode::NO_CONTENT, ""));
}

#[test]
fn content_under_a_body_less_status_is_a_registration_error() {
    let errors = build_errors(
        FastApi::new()
            .get("/fine", || async {})
            .delete("/items", || async {
                let gone: Status<204, Json<u32>> = Status(Json(1));
                gone
            })
            .get("/old", || async {
                let same: Status<304, String> = Status(String::new());
                same
            }),
    );

    assert_eq!(
        errors,
        [
            RouteError::InvalidHandler {
                method: Method::Delete,
                path: "/items".to_owned(),
                error: OperationError::ResponseContentNotAllowed { status: 204 },
            },
            RouteError::InvalidHandler {
                method: Method::Get,
                path: "/old".to_owned(),
                error: OperationError::ResponseContentNotAllowed { status: 304 },
            },
        ]
    );
    assert_eq!(
        errors[0].to_string(),
        "DELETE `/items`: the handler documents content for the 204 response, which has no body"
    );
}

async fn find(Path(id): Path<u32>) -> Result<Json<u32>, Status<404, String>> {
    if id == 1 {
        Ok(Json(id))
    } else {
        Err(Status(format!("no item {id}")))
    }
}

#[tokio::test]
async fn a_result_documents_both_sides_after_the_arguments() {
    let app = || FastApi::new().get("/items/{id}", find);

    assert_eq!(
        operation(app(), "get", "/items/{id}").await,
        format!(
            concat!(
                r#"{{"parameters":[{{"name":"id","in":"path","required":true,"schema":{{"type":"integer","minimum":0,"maximum":4294967295}}}}],"#,
                r#""responses":{{"#,
                r#""200":{{"description":"Successful Response",{json}}},"#,
                r#""404":{{"description":"Not Found","content":{{"text/plain; charset=utf-8":{{"schema":{{"type":"string"}}}}}}}},"#,
                r#""422":{{"description":"Validation Error"}}}}}}"#,
            ),
            json = JSON_U32
        )
    );
    assert_eq!(send(app(), "GET", "/items/1").await.0, StatusCode::OK);
    let (status, _, body) = send(app(), "GET", "/items/2").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::NOT_FOUND, "no item 2")
    );
}

#[tokio::test]
async fn a_result_whose_sides_agree_documents_the_response_once() {
    let app = FastApi::new().get("/", || async { Ok::<_, String>(String::new()) });

    assert_eq!(operation(app, "get", "/").await, TEXT);
}

#[test]
fn a_result_whose_sides_disagree_on_one_status_is_a_registration_error() {
    let errors =
        build_errors(FastApi::new().get("/", || async { Ok::<_, Json<String>>(Json(1_u32)) }));

    assert_eq!(
        errors,
        [RouteError::InvalidHandler {
            method: Method::Get,
            path: "/".to_owned(),
            error: OperationError::ConflictingResponse { status: 200 },
        }]
    );
}

#[tokio::test]
async fn types_whose_status_is_only_known_at_run_time_document_nothing() {
    let app = || {
        FastApi::new()
            .get("/status", || async { StatusCode::IM_A_TEAPOT })
            .get("/response", || async {
                StatusCode::CREATED.into_response()
            })
            .get("/tuple", || async { (StatusCode::ACCEPTED, "tuple") })
            .get("/undocumented", || async {
                Undocumented((StatusCode::CREATED, Json(1_u32)))
            })
            .get("/error", || async {
                Err::<Json<u32>, StatusCode>(StatusCode::GONE)
            })
    };

    for path in ["/status", "/response", "/tuple", "/undocumented"] {
        assert_eq!(operation(app(), "get", path).await, OK, "{path}");
    }
    assert_eq!(
        operation(app(), "get", "/error").await,
        format!(r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
    assert_eq!(
        send(app(), "GET", "/status").await.0,
        StatusCode::IM_A_TEAPOT
    );
    assert_eq!(send(app(), "GET", "/response").await.0, StatusCode::CREATED);
    assert_eq!(send(app(), "GET", "/tuple").await.0, StatusCode::ACCEPTED);
    let (status, _, body) = send(app(), "GET", "/undocumented").await;
    assert_eq!((status, body.as_str()), (StatusCode::CREATED, "1"));
    assert_eq!(send(app(), "GET", "/error").await.0, StatusCode::GONE);
}

#[tokio::test]
async fn status_wrapping_an_undocumented_value_documents_its_code_without_content() {
    let app = || {
        FastApi::new().get("/", || async {
            let wrapped: Status<201, Undocumented<Response>> =
                Status(Undocumented(StatusCode::OK.into_response()));
            wrapped
        })
    };

    assert_eq!(
        operation(app(), "get", "/").await,
        r#"{"responses":{"201":{"description":"Successful Response"}}}"#
    );
    assert_eq!(send(app(), "GET", "/").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn status_overrides_every_status_its_value_documents() {
    let app = || {
        FastApi::new().get("/", || async {
            let nested: Status<202, Status<201, String>> = Status(Status("x".to_owned()));
            nested
        })
    };

    assert_eq!(
        operation(app(), "get", "/").await,
        TEXT.replace("200", "202")
    );
    assert_eq!(send(app(), "GET", "/").await.0, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_head_request_to_a_status_route_answers_its_code_without_a_body() {
    let app = FastApi::new().get("/", create);

    let (status, _, body) = send(app, "HEAD", "/").await;

    assert_eq!((status, body.as_str()), (StatusCode::CREATED, ""));
}

/// A return type written outside the crate: a JSON id answered with 201.
struct NewId(u64);

impl IntoResponse for NewId {
    fn into_response(self) -> Response {
        (StatusCode::CREATED, Json(self.0)).into_response()
    }
}

impl OperationOutput for NewId {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_response(201, ResponseDoc::content("application/json", u64::schema()))
    }
}

#[tokio::test]
async fn a_user_return_type_documents_itself() {
    let app = || FastApi::new().post("/ids", || async { NewId(9) });

    assert_eq!(
        operation(app(), "post", "/ids").await,
        r#"{"responses":{"201":{"description":"Successful Response","content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":18446744073709551615}}}}}}"#
    );
    let (status, _, body) = send(app(), "POST", "/ids").await;
    assert_eq!((status, body.as_str()), (StatusCode::CREATED, "9"));
}

#[test]
fn a_handler_describes_its_return_type_without_an_app() {
    fn describe<H: Endpoint<T>, T>(_handler: &H, route: &RouteInfo<'_>) -> Operation {
        let mut operation = Operation::default();
        H::describe(route, &mut operation).unwrap();
        operation
    }
    let template = PathTemplate::parse("/items/{id}").unwrap();
    let route = RouteInfo::new(Method::Post, &template);

    let operation = describe(&create, &route);
    assert_eq!(
        operation.to_value()["responses"]["201"]["content"]["application/json"]["schema"],
        json!({"type": "integer", "minimum": 0, "maximum": 4_294_967_295_u32})
    );
    let operation = describe(&find, &route);
    assert_eq!(
        operation.to_value()["responses"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["200", "404", "422"]
    );
}

#[test]
fn an_output_can_be_described_without_an_app() {
    let template = PathTemplate::parse("/").unwrap();
    let route = RouteInfo::new(Method::Get, &template);
    let mut operation = Operation::default();

    <Result<Created<Json<u32>>, Status<409, String>> as OperationOutput>::describe(
        &route,
        &mut operation,
    )
    .unwrap();

    assert_eq!(
        operation.to_value()["responses"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["201", "409"]
    );
    assert_eq!(
        operation.to_value()["responses"]["409"]["description"],
        "Conflict"
    );
}

// Struct responses: published as `$ref`s with their component.

/// `struct User { id: u32, name: String }`
#[derive(serde::Serialize, serde::Deserialize)]
struct User {
    id: u32,
    name: String,
}

impl Schema for User {
    fn schema() -> JsonSchema {
        JsonSchema::reference("User")
    }

    fn definitions(definitions: &mut fastapi_rust::Definitions) {
        definitions.define::<Self>("User", |definitions| {
            JsonSchema::Object(
                fastapi_rust::ObjectSchema::new()
                    .required("id", definitions.schema_of::<u32>())
                    .required("name", definitions.schema_of::<String>()),
            )
        });
    }
}

/// `struct Problem { detail: String }`, only ever answered.
#[derive(serde::Serialize)]
struct Problem {
    detail: String,
}

impl Schema for Problem {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Problem")
    }

    fn definitions(definitions: &mut fastapi_rust::Definitions) {
        definitions.define::<Self>("Problem", |definitions| {
            JsonSchema::Object(
                fastapi_rust::ObjectSchema::new()
                    .required("detail", definitions.schema_of::<String>()),
            )
        });
    }
}

const USER_COMPONENT: &str = r#"{"type":"object","properties":{"id":{"type":"integer","minimum":0,"maximum":4294967295},"name":{"type":"string"}},"required":["id","name"]}"#;
const PROBLEM_COMPONENT: &str =
    r#"{"type":"object","properties":{"detail":{"type":"string"}},"required":["detail"]}"#;
const USER_REF: &str = r##"{"$ref":"#/components/schemas/User"}"##;

/// The whole OpenAPI document of `app`, parsed.
async fn document(app: FastApi) -> Value {
    let (status, _, body) = send(app, "GET", "/openapi.json").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    serde_json::from_str(&body).unwrap()
}

async fn read_user(Path(id): Path<u32>) -> Json<User> {
    Json(User {
        id,
        name: "Ada".to_owned(),
    })
}

#[tokio::test]
async fn a_struct_response_is_a_reference_to_its_component() {
    let app = || FastApi::new().get("/users/{id}", read_user);

    let document = document(app()).await;

    assert_eq!(
        document["paths"]["/users/{id}"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]
            .to_string(),
        USER_REF
    );
    assert_eq!(
        document["components"]["schemas"].to_string(),
        format!(r#"{{"User":{USER_COMPONENT}}}"#)
    );
    let (status, _, body) = send(app(), "GET", "/users/7").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::OK, r#"{"id":7,"name":"Ada"}"#)
    );
}

async fn replace_user(Json(user): Json<User>) -> Created<Json<User>> {
    Status(Json(user))
}

#[tokio::test]
async fn the_same_struct_as_body_and_response_is_one_component() {
    let document = document(FastApi::new().put("/users", replace_user)).await;
    let operation = &document["paths"]["/users"]["put"];

    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"].to_string(),
        USER_REF
    );
    assert_eq!(
        operation["responses"]["201"]["content"]["application/json"]["schema"].to_string(),
        USER_REF
    );
    assert_eq!(
        document["components"]["schemas"].to_string(),
        format!(r#"{{"User":{USER_COMPONENT}}}"#)
    );
}

async fn find_user(Path(id): Path<u32>) -> Result<Json<User>, Status<404, Json<Problem>>> {
    Err(Status(Json(Problem {
        detail: format!("no user {id}"),
    })))
}

async fn list_users() -> Json<Vec<User>> {
    Json(Vec::new())
}

#[tokio::test]
async fn structs_used_across_routes_are_published_once_each() {
    let app = || {
        FastApi::new()
            .get("/users", list_users)
            .post("/users", replace_user)
            .get("/users/{id}", find_user)
    };

    let document = document(app()).await;

    assert_eq!(
        document["paths"]["/users"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]
            .to_string(),
        format!(r#"{{"type":"array","items":{USER_REF}}}"#)
    );
    assert_eq!(
        document["paths"]["/users/{id}"]["get"]["responses"]["404"]["content"]["application/json"]
            ["schema"]
            .to_string(),
        r##"{"$ref":"#/components/schemas/Problem"}"##
    );
    assert_eq!(
        document["components"]["schemas"].to_string(),
        format!(r#"{{"Problem":{PROBLEM_COMPONENT},"User":{USER_COMPONENT}}}"#)
    );
    let (status, _, body) = send(app(), "GET", "/users/3").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::NOT_FOUND, r#"{"detail":"no user 3"}"#)
    );
}

// Corrections after adversarial verification.

/// A value whose serialization always fails: `Json` answers it with `500`.
struct BrokenSerialize;

impl serde::Serialize for BrokenSerialize {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("cannot serialize"))
    }
}

impl Schema for BrokenSerialize {
    fn schema() -> JsonSchema {
        JsonSchema::Any
    }
}

#[tokio::test]
async fn status_keeps_a_server_error_of_its_value() {
    let app = || {
        FastApi::new()
            .post("/plain", || async { Json(BrokenSerialize) })
            .post("/created", || async {
                let created: Created<Json<BrokenSerialize>> = Status(Json(BrokenSerialize));
                created
            })
            .get("/teapot", || async {
                let not_an_error: Status<201, StatusCode> = Status(StatusCode::IM_A_TEAPOT);
                not_an_error
            })
    };

    let (plain_status, plain_headers, plain_body) = send(app(), "POST", "/plain").await;
    let (status, headers, body) = send(app(), "POST", "/created").await;

    assert_eq!(plain_status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (
            plain_status,
            content_type(&plain_headers),
            plain_body.as_str()
        )
    );
    assert_eq!(send(app(), "GET", "/teapot").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn status_keeps_the_server_error_of_a_route_parameter_count_mismatch() {
    let response =
        Status::<200, fastapi_rust::PathRejection>(fastapi_rust::PathRejection::WrongCount {
            expected: 1,
            found: 2,
        })
        .into_response();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn status_answers_its_code_for_a_server_error_answered_on_purpose() {
    let app = || {
        FastApi::new()
            .get("/status-error", || async {
                let r: Status<400, StatusError<503>> = Status(StatusError::new("service down"));
                r
            })
            .get("/http-error", || async {
                let r: Status<400, HttpError> =
                    Status(HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "down"));
                r
            })
            .get("/status-code", || async {
                let r: Status<201, StatusCode> = Status(StatusCode::INTERNAL_SERVER_ERROR);
                r
            })
            .get("/body-less", || async {
                let r: Status<204, HttpError> =
                    Status(HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "boom"));
                r
            })
    };

    assert_eq!(
        operation(app(), "get", "/status-error").await,
        r##"{"responses":{"400":{"description":"Bad Request","content":{"application/json":{"schema":{"$ref":"#/components/schemas/HTTPError"}}}}}}"##
    );
    let (status, headers, body) = send(app(), "GET", "/status-error").await;
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (
            StatusCode::BAD_REQUEST,
            "application/json",
            r#"{"detail":"service down"}"#
        )
    );
    let (status, _, body) = send(app(), "GET", "/http-error").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::BAD_REQUEST, r#"{"detail":"down"}"#)
    );
    assert_eq!(
        send(app(), "GET", "/status-code").await.0,
        StatusCode::CREATED
    );
    let (status, headers, body) = send(app(), "GET", "/body-less").await;
    assert_eq!((status, body.as_str()), (StatusCode::NO_CONTENT, ""));
    assert_eq!(headers.get(header::CONTENT_TYPE), None);
}

/// A validation error with one detail, as a handler builds it.
fn bad_body() -> ValidationError {
    ValidationError::new(ErrorDetail::new(
        "custom",
        Loc::new().key("body"),
        "bad",
        Value::Null,
    ))
}

/// The content `Status<CODE, ValidationError>` documents under `CODE`.
const VALIDATION_CONTENT: &str = r#""content":{"application/json":{"schema":{"type":"object","properties":{"detail":{"type":"array","items":{}}},"required":["detail"]}}}"#;

#[tokio::test]
async fn status_around_a_validation_error_documents_it_under_its_code() {
    let app = || {
        FastApi::new()
            .get("/", || async {
                let r: Status<400, ValidationError> = Status(bad_body());
                r
            })
            .get("/items/{id}", |Path(_id): Path<u32>| async {
                let r: Status<400, ValidationError> = Status(bad_body());
                r
            })
    };

    assert_eq!(
        operation(app(), "get", "/").await,
        format!(
            r#"{{"responses":{{"400":{{"description":"Bad Request",{VALIDATION_CONTENT}}}}}}}"#
        )
    );
    // The `422` of a validating argument stays.
    let responses = operation(app(), "get", "/items/{id}").await;
    assert!(
        responses.ends_with(&format!(
            r#""responses":{{"400":{{"description":"Bad Request",{VALIDATION_CONTENT}}},"422":{{"description":"Validation Error"}}}}}}"#
        )),
        "{responses}"
    );
    let (status, headers, body) = send(app(), "GET", "/").await;
    assert_eq!(
        (status, content_type(&headers), body.as_str()),
        (
            StatusCode::BAD_REQUEST,
            "application/json",
            r#"{"detail":[{"type":"custom","loc":["body"],"msg":"bad","input":null}]}"#
        )
    );
}

#[test]
fn status_around_a_validation_error_rejects_a_body_less_code() {
    let app = FastApi::new().get("/", || async {
        let r: Status<204, ValidationError> = Status(bad_body());
        r
    });

    let errors = build_errors(app);

    assert!(
        matches!(
            &errors[..],
            [RouteError::InvalidHandler {
                error: OperationError::ResponseContentNotAllowed { status: 204 },
                ..
            }]
        ),
        "{errors:?}"
    );
}

/// Every way of reaching a body-less status with a value that has a body.
fn body_less_app() -> FastApi {
    FastApi::new()
        .get("/s204-undocumented", || async {
            let r: Status<204, Undocumented<Json<u32>>> = Status(Undocumented(Json(42)));
            r
        })
        .get("/undocumented-s204", || async {
            let r: Undocumented<Status<204, Json<u32>>> = Undocumented(Status(Json(42)));
            r
        })
        .get("/s204-tuple", || async {
            let r: Status<204, (StatusCode, Json<u32>)> = Status((StatusCode::OK, Json(42)));
            r
        })
        .get("/s304-undocumented", || async {
            let r: Status<304, Undocumented<String>> =
                Status(Undocumented(String::from("body on 304")));
            r
        })
        .get("/s205-undocumented", || async {
            let r: Status<205, Undocumented<&'static str>> = Status(Undocumented("reset"));
            r
        })
}

#[tokio::test]
async fn a_body_less_status_never_sends_a_body() {
    for (path, code) in [
        ("/s204-undocumented", StatusCode::NO_CONTENT),
        ("/undocumented-s204", StatusCode::NO_CONTENT),
        ("/s204-tuple", StatusCode::NO_CONTENT),
        ("/s304-undocumented", StatusCode::NOT_MODIFIED),
        ("/s205-undocumented", StatusCode::RESET_CONTENT),
    ] {
        let (status, headers, body) = send(body_less_app(), "GET", path).await;

        assert_eq!((status, body.as_str()), (code, ""), "{path}");
        assert_eq!(headers.get(header::CONTENT_TYPE), None, "{path}");
        // `axum`'s router writes the exact length of the (empty) body.
        assert!(
            headers
                .get(header::CONTENT_LENGTH)
                .is_none_or(|length| length == "0"),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_body_less_status_called_directly_sends_no_body() {
    let response = Status::<204, Json<u32>>(Json(42)).into_response();

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers().get(header::CONTENT_TYPE), None);
    assert_eq!(response.headers().get(header::CONTENT_LENGTH), None);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty());
}

#[tokio::test]
async fn status_around_a_run_time_status_documents_its_code() {
    let app = || {
        FastApi::new()
            .get("/status-code", || async {
                let r: Status<201, StatusCode> = Status(StatusCode::NOT_FOUND);
                r
            })
            .get("/response", || async {
                let r: Status<201, Response> = Status((StatusCode::OK, "hi").into_response());
                r
            })
            .get("/tuple", || async {
                let r: Status<201, (StatusCode, &'static str)> = Status((StatusCode::OK, "hi"));
                r
            })
            .get("/undocumented", || async {
                let r: Status<201, Undocumented<Json<u32>>> = Status(Undocumented(Json(1)));
                r
            })
            .delete("/gone", || async {
                let r: Status<204, StatusCode> = Status(StatusCode::OK);
                r
            })
    };

    for path in ["/status-code", "/response", "/tuple", "/undocumented"] {
        assert_eq!(
            operation(app(), "get", path).await,
            r#"{"responses":{"201":{"description":"Successful Response"}}}"#,
            "{path}"
        );
        assert_eq!(
            send(app(), "GET", path).await.0,
            StatusCode::CREATED,
            "{path}"
        );
    }
    assert_eq!(
        operation(app(), "delete", "/gone").await,
        r#"{"responses":{"204":{"description":"Successful Response"}}}"#
    );
}

#[tokio::test]
async fn an_undocumented_error_side_with_a_status_documents_that_status() {
    let app = || {
        FastApi::new().get("/", || async {
            let r: Result<Json<u32>, Status<404, Undocumented<&'static str>>> =
                Err(Status(Undocumented("nope")));
            r
        })
    };

    assert_eq!(
        operation(app(), "get", "/").await,
        format!(
            r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}},"404":{{"description":"Not Found"}}}}}}"#
        )
    );
    let (status, _, body) = send(app(), "GET", "/").await;
    assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, "nope"));
}

// fastapi-rust's own response types document what they answer.

async fn checked(Path(id): Path<u32>) -> Result<Json<u32>, fastapi_rust::ValidationError> {
    if id < 10 {
        Ok(Json(id))
    } else {
        Err(fastapi_rust::ValidationError::new(
            fastapi_rust::ErrorDetail::new(
                "too_large",
                fastapi_rust::Loc::new().key("path").key("id"),
                "Too large",
                id,
            ),
        ))
    }
}

#[tokio::test]
async fn a_validation_error_documents_the_validation_entry_once() {
    let app = || FastApi::new().get("/items/{id}", checked);

    let responses = operation(app(), "get", "/items/{id}").await;

    assert!(
        responses.ends_with(&format!(
            r#""responses":{{"200":{{"description":"Successful Response",{JSON_U32}}},"422":{{"description":"Validation Error"}}}}}}"#
        )),
        "{responses}"
    );
    let (status, headers, body) = send(app(), "GET", "/items/12").await;
    assert_eq!(
        (status, content_type(&headers)),
        (StatusCode::UNPROCESSABLE_ENTITY, "application/json")
    );
    assert_eq!(
        body,
        r#"{"detail":[{"type":"too_large","loc":["path","id"],"msg":"Too large","input":12}]}"#
    );
}

#[tokio::test]
async fn a_validation_error_without_validated_arguments_documents_422() {
    let app = FastApi::new().get("/", || async {
        let r: Result<Json<u32>, fastapi_rust::ValidationError> = Ok(Json(1));
        r
    });

    assert_eq!(
        operation(app, "get", "/").await,
        format!(
            r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}},"422":{{"description":"Validation Error"}}}}}}"#
        )
    );
}

#[tokio::test]
async fn a_handler_that_only_answers_a_validation_error_documents_only_422() {
    let app = || {
        FastApi::new().get("/", || async {
            fastapi_rust::ValidationError::new(fastapi_rust::ErrorDetail::new(
                "missing",
                fastapi_rust::Loc::new().key("query").key("q"),
                "Field required",
                Value::Null,
            ))
        })
    };

    assert_eq!(
        operation(app(), "get", "/").await,
        r#"{"responses":{"422":{"description":"Validation Error"}}}"#
    );
    let (status, headers, body) = send(app(), "GET", "/").await;
    assert_eq!(
        (status, content_type(&headers)),
        (StatusCode::UNPROCESSABLE_ENTITY, "application/json")
    );
    assert_eq!(
        body,
        r#"{"detail":[{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}]}"#
    );
}

#[tokio::test]
async fn a_validation_error_beside_an_undocumented_success_documents_only_422() {
    // As for any documented error side: nothing documents a `200`.
    let app = FastApi::new().get("/", || async {
        let r: Result<StatusCode, fastapi_rust::ValidationError> = Ok(StatusCode::OK);
        r
    });

    assert_eq!(
        operation(app, "get", "/").await,
        r#"{"responses":{"422":{"description":"Validation Error"}}}"#
    );
}

#[tokio::test]
async fn validating_arguments_alone_keep_the_default_200() {
    let app = FastApi::new().get("/items/{id}", |Path(_id): Path<u32>| async {
        Undocumented(StatusCode::OK)
    });

    let responses = operation(app, "get", "/items/{id}").await;

    assert!(
        responses.ends_with(
            r#""responses":{"200":{"description":"Successful Response"},"422":{"description":"Validation Error"}}}"#
        ),
        "{responses}"
    );
}

/// The keys of the documented responses of the only route of `app`.
async fn statuses(app: FastApi, method: &str, path: &str) -> Vec<String> {
    let documented: Value = serde_json::from_str(&operation(app, method, path).await).unwrap();
    documented["responses"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

#[tokio::test]
async fn rejections_document_every_status_they_answer() {
    let app = || {
        FastApi::new()
            .get("/path", || async {
                let r: Result<Json<u32>, fastapi_rust::PathRejection> = Ok(Json(1));
                r
            })
            .get("/json", || async {
                let r: Result<Json<u32>, fastapi_rust::JsonRejection> =
                    Err(fastapi_rust::JsonRejection::UnsupportedMediaType);
                r
            })
    };

    assert_eq!(statuses(app(), "get", "/path").await, ["200", "422", "500"]);
    let path: Value = serde_json::from_str(&operation(app(), "get", "/path").await).unwrap();
    assert_eq!(
        path["responses"]["500"].to_string(),
        r#"{"description":"Internal Server Error","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}"#
    );

    assert_eq!(
        statuses(app(), "get", "/json").await,
        ["200", "400", "413", "415", "422"]
    );
    let json: Value = serde_json::from_str(&operation(app(), "get", "/json").await).unwrap();
    assert_eq!(
        json["responses"]["415"].to_string(),
        r#"{"description":"Unsupported Media Type","content":{"application/json":{"schema":{"type":"object","properties":{"detail":{"type":"string"}},"required":["detail"]}}}}"#
    );
    for status in ["400", "413"] {
        assert_eq!(
            json["responses"][status]["content"].to_string(),
            r#"{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}"#,
            "{status}"
        );
    }
    let (status, headers, body) = send(app(), "GET", "/json").await;
    assert_eq!(
        (status, content_type(&headers)),
        (StatusCode::UNSUPPORTED_MEDIA_TYPE, "application/json")
    );
    assert_eq!(
        body,
        r#"{"detail":"Expected request with `Content-Type: application/json`"}"#
    );
}

#[tokio::test]
async fn infallible_documents_nothing() {
    let app = FastApi::new().get("/", || async {
        Ok::<_, std::convert::Infallible>(Json(1_u32))
    });

    assert_eq!(
        operation(app, "get", "/").await,
        format!(r#"{{"responses":{{"200":{{"description":"Successful Response",{JSON_U32}}}}}}}"#)
    );
}
