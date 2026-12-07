//! Errors: `HttpError` and `StatusError<CODE>`, FastAPI's `HTTPException`,
//! through the public API.
//!
//! Documents are compared as exact text, so the order of statuses and keys is
//! part of what is checked.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    FastApi, HttpError, Json, Operation, OperationError, OperationOutput, Path, RouteError,
    RouteInfo, StatusError,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `GET path` to the app in-process; returns status, headers and body.
async fn get(app: FastApi, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The whole OpenAPI document of `app`.
async fn document(app: FastApi) -> Value {
    let (status, _, body) = get(app, "/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_str(&body).unwrap()
}

/// The `responses` of the `get` operation at `path`, as compact JSON text.
async fn responses(app: FastApi, path: &str) -> String {
    document(app).await["paths"][path]["get"]["responses"].to_string()
}

/// The errors `into_router` reports for `app`.
fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

/// The values of `name` in `headers`, in order.
fn values<'a>(headers: &'a HeaderMap, name: &str) -> Vec<&'a str> {
    headers
        .get_all(name)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect()
}

/// The header name the tests add.
fn x_error() -> HeaderName {
    HeaderName::from_static("x-error")
}

/// The named schema every `StatusError` refers to.
const HTTP_ERROR_SCHEMA: &str =
    r#"{"type":"object","properties":{"detail":{}},"required":["detail"]}"#;

/// A `StatusError` response documented under its status.
const HTTP_ERROR_CONTENT: &str =
    r##""content":{"application/json":{"schema":{"$ref":"#/components/schemas/HTTPError"}}}"##;

const JSON_U32: &str = r#""content":{"application/json":{"schema":{"type":"integer","minimum":0,"maximum":4294967295}}}"#;

// `HttpError`: the status is a value, chosen when the handler runs.

async fn read_item(Path(id): Path<u32>) -> Result<Json<u32>, HttpError> {
    if id == 1 {
        Ok(Json(id))
    } else {
        Err(HttpError::new(StatusCode::NOT_FOUND, "Item not found"))
    }
}

#[tokio::test]
async fn an_http_error_answers_its_status_with_the_detail_as_json() {
    let app = || FastApi::new().get("/items/{id}", read_item);

    let (status, headers, body) = get(app(), "/items/2").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(values(&headers, "content-length"), ["27"]);
    assert_eq!(body, r#"{"detail":"Item not found"}"#);

    let (status, _, body) = get(app(), "/items/1").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "1"));
}

#[tokio::test]
async fn the_detail_is_any_json_value() {
    let app = FastApi::new().get("/", || async {
        HttpError::new(
            StatusCode::CONFLICT,
            json!({"code": "taken", "fields": ["name", 2], "retry": null}),
        )
    });

    let (status, headers, body) = get(app, "/").await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(
        body,
        r#"{"detail":{"code":"taken","fields":["name",2],"retry":null}}"#
    );
}

#[tokio::test]
async fn an_http_error_sends_its_headers() {
    let app = FastApi::new().get("/", || async {
        HttpError::new(StatusCode::UNAUTHORIZED, "Not authenticated")
            .with_header(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))
            .with_header(x_error(), HeaderValue::from_static("one"))
            .with_header(x_error(), HeaderValue::from_static("two"))
    });

    let (status, headers, body) = get(app, "/").await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(values(&headers, "www-authenticate"), ["Bearer"]);
    assert_eq!(values(&headers, "x-error"), ["one", "two"]);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(body, r#"{"detail":"Not authenticated"}"#);
}

#[tokio::test]
async fn a_content_type_header_replaces_the_json_one() {
    let app = FastApi::new().get("/", || async {
        HttpError::new(StatusCode::BAD_REQUEST, "bad").with_header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        )
    });

    let (status, headers, body) = get(app, "/").await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        values(&headers, "content-type"),
        ["application/problem+json"]
    );
    assert_eq!(body, r#"{"detail":"bad"}"#);
}

#[tokio::test]
async fn a_body_less_status_sends_no_body_but_keeps_the_headers() {
    for status in [
        StatusCode::NO_CONTENT,
        StatusCode::RESET_CONTENT,
        StatusCode::NOT_MODIFIED,
    ] {
        let app = FastApi::new().get("/", move || async move {
            HttpError::new(status, "ignored")
                .with_header(header::ETAG, HeaderValue::from_static("\"v1\""))
        });

        let (answered, headers, body) = get(app, "/").await;

        assert_eq!(answered, status);
        assert_eq!(body, "", "{status}");
        assert!(headers.get(header::CONTENT_TYPE).is_none(), "{status}");
        assert_eq!(values(&headers, "etag"), ["\"v1\""], "{status}");
    }
}

#[test]
fn a_body_less_status_drops_the_body_headers_it_was_given() {
    for status in [
        StatusCode::SWITCHING_PROTOCOLS,
        StatusCode::NO_CONTENT,
        StatusCode::RESET_CONTENT,
        StatusCode::NOT_MODIFIED,
    ] {
        let response = HttpError::new(status, "ignored")
            .with_header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )
            .with_header(header::CONTENT_LENGTH, HeaderValue::from_static("42"))
            .with_header(header::ETAG, HeaderValue::from_static("\"v1\""))
            .into_response();

        assert_eq!(response.status(), status);
        assert!(
            response.headers().get(header::CONTENT_TYPE).is_none(),
            "{status}"
        );
        assert!(
            response.headers().get(header::CONTENT_LENGTH).is_none(),
            "{status}"
        );
        assert_eq!(values(response.headers(), "etag"), ["\"v1\""], "{status}");
    }
}

/// Serves `app` on a free local port and sends it `GET /` over TCP; returns
/// the raw answer, status line, headers and body as they were written.
async fn get_over_tcp(app: FastApi) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    // Ask the system for a free port, then release it for the app to bind.
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let server = tokio::spawn(app.serve(address));
    let mut stream = loop {
        if let Ok(stream) = TcpStream::connect(address).await {
            break stream;
        }
        assert!(!server.is_finished(), "server stopped before accepting");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    stream
        .write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut answer = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream.read_to_end(&mut answer),
    )
    .await;
    server.abort();
    read.unwrap().unwrap();
    String::from_utf8(answer).unwrap()
}

/// An app whose `GET /` answers `error`.
fn answering<E>(error: E) -> FastApi
where
    E: IntoResponse + OperationOutput + Clone + Send + Sync + 'static,
{
    FastApi::new().get("/", move || {
        let error = error.clone();
        async move { error }
    })
}

#[tokio::test]
async fn the_body_is_framed_by_its_real_length_whatever_headers_say() {
    // A wrong `content-length` made `hyper` panic in debug builds (the
    // connection closed with no answer) and corrupted the framing in
    // release builds.
    for (name, value) in [
        (header::CONTENT_LENGTH, "999"),
        (header::CONTENT_LENGTH, "0"),
        (header::TRANSFER_ENCODING, "chunked"),
    ] {
        let value = HeaderValue::from_static(value);
        let http_error =
            HttpError::new(StatusCode::BAD_REQUEST, "hi").with_header(name.clone(), value.clone());
        let status_error = StatusError::<400>::new("hi").with_header(name.clone(), value.clone());

        for app in [answering(http_error), answering(status_error)] {
            let answer = get_over_tcp(app).await;

            assert!(
                answer.starts_with("HTTP/1.1 400 Bad Request\r\n"),
                "{name}: {value:?}: {answer:?}"
            );
            assert!(
                answer.contains("\r\ncontent-length: 15\r\n"),
                "{name}: {value:?}: {answer:?}"
            );
            assert!(
                !answer.contains("transfer-encoding"),
                "{name}: {value:?}: {answer:?}"
            );
            assert!(
                answer.ends_with("\r\n\r\n{\"detail\":\"hi\"}"),
                "{name}: {value:?}: {answer:?}"
            );
        }
    }
}

#[test]
fn errors_stay_small_enough_for_the_err_side_of_a_result() {
    // Clippy's `result_large_err` warns from 128 bytes on, in users' handlers.
    assert!(std::mem::size_of::<HttpError>() < 128);
    assert!(std::mem::size_of::<StatusError<404>>() < 128);
}

#[test]
fn an_http_error_built_by_hand_answers_the_same() {
    let error = HttpError::new(StatusCode::IM_A_TEAPOT, "short and stout")
        .with_header(x_error(), HeaderValue::from_static("1"));

    assert_eq!(error.status(), StatusCode::IM_A_TEAPOT);
    assert_eq!(error.detail(), &json!("short and stout"));
    assert_eq!(error.to_string(), r#"418 I'm a teapot: "short and stout""#);

    let response = error.into_response();
    assert_eq!(response.status(), StatusCode::IM_A_TEAPOT);
    assert_eq!(
        values(response.headers(), "content-type"),
        ["application/json"]
    );
    assert_eq!(values(response.headers(), "x-error"), ["1"]);
}

#[tokio::test]
async fn an_http_error_documents_nothing() {
    let app = || {
        FastApi::new()
            .get("/items/{id}", read_item)
            .get("/fail", || async {
                HttpError::new(StatusCode::GONE, "gone")
            })
    };

    assert_eq!(
        responses(app(), "/items/{id}").await,
        format!(
            r#"{{"200":{{"description":"Successful Response",{JSON_U32}}},"422":{{"description":"Validation Error"}}}}"#
        )
    );
    assert_eq!(
        responses(app(), "/fail").await,
        r#"{"200":{"description":"Successful Response"}}"#
    );
    assert!(document(app()).await.get("components").is_none());
}

// A user's error enum, turned into an `HttpError` by `?`.

/// Why the store could not answer.
enum StoreError {
    Missing(u32),
    Locked,
}

impl From<StoreError> for HttpError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Missing(id) => {
                HttpError::new(StatusCode::NOT_FOUND, format!("item {id} not found"))
            }
            StoreError::Locked => HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "locked")
                .with_header(header::RETRY_AFTER, HeaderValue::from_static("5")),
        }
    }
}

fn find(id: u32) -> Result<u32, StoreError> {
    match id {
        1 => Ok(10),
        2 => Err(StoreError::Locked),
        _ => Err(StoreError::Missing(id)),
    }
}

async fn price(Path(id): Path<u32>) -> Result<Json<u32>, HttpError> {
    let price = find(id)?;
    Ok(Json(price))
}

#[tokio::test]
async fn question_mark_turns_a_user_error_into_an_http_error() {
    let app = || FastApi::new().get("/prices/{id}", price);

    let (status, _, body) = get(app(), "/prices/1").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "10"));

    let (status, headers, body) = get(app(), "/prices/7").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(body, r#"{"detail":"item 7 not found"}"#);

    let (status, headers, body) = get(app(), "/prices/2").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(values(&headers, "retry-after"), ["5"]);
    assert_eq!(body, r#"{"detail":"locked"}"#);
}

// `StatusError<CODE>`: the status is in the type, so it documents itself.

async fn read_typed(Path(id): Path<u32>) -> Result<Json<u32>, StatusError<404>> {
    if id == 1 {
        Ok(Json(id))
    } else {
        Err(StatusError::new("Item not found")
            .with_header(x_error(), HeaderValue::from_static("missing")))
    }
}

#[tokio::test]
async fn a_status_error_answers_its_code_with_the_detail_as_json() {
    let app = FastApi::new().get("/items/{id}", read_typed);

    let (status, headers, body) = get(app, "/items/2").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(values(&headers, "x-error"), ["missing"]);
    assert_eq!(body, r#"{"detail":"Item not found"}"#);
}

#[tokio::test]
async fn a_status_error_documents_its_code_and_the_http_error_schema() {
    let app = || {
        FastApi::new()
            .get("/items/{id}", read_typed)
            .get("/conflict", || async {
                StatusError::<409>::new(json!({"id": 1}))
            })
    };

    assert_eq!(
        responses(app(), "/items/{id}").await,
        format!(
            r#"{{"200":{{"description":"Successful Response",{JSON_U32}}},"404":{{"description":"Not Found",{HTTP_ERROR_CONTENT}}},"422":{{"description":"Validation Error"}}}}"#
        )
    );
    assert_eq!(
        responses(app(), "/conflict").await,
        format!(r#"{{"409":{{"description":"Conflict",{HTTP_ERROR_CONTENT}}}}}"#)
    );
    // Published once, whatever the number of routes that refer to it.
    assert_eq!(
        document(app()).await["components"].to_string(),
        format!(r#"{{"schemas":{{"HTTPError":{HTTP_ERROR_SCHEMA}}}}}"#)
    );
    let (status, _, body) = get(app(), "/conflict").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::CONFLICT, r#"{"detail":{"id":1}}"#)
    );
}

#[tokio::test]
async fn a_status_error_without_a_body_is_a_registration_error() {
    let app = FastApi::new().get("/", || async { StatusError::<204>::new("never sent") });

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

#[tokio::test]
async fn a_status_error_becomes_an_http_error_with_question_mark() {
    fn check(id: u32) -> Result<u32, StatusError<404>> {
        if id == 1 {
            Ok(id)
        } else {
            Err(StatusError::new("no such id"))
        }
    }
    let app = FastApi::new().get("/{id}", |Path(id): Path<u32>| async move {
        let id = check(id)?;
        Ok::<_, HttpError>(Json(id))
    });

    let (status, headers, body) = get(app, "/3").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    assert_eq!(body, r#"{"detail":"no such id"}"#);
}

#[test]
fn a_status_error_built_by_hand_answers_the_same() {
    let error =
        StatusError::<403>::new("forbidden").with_header(x_error(), HeaderValue::from_static("1"));

    assert_eq!(error.detail(), &json!("forbidden"));
    assert_eq!(error.to_string(), r#"403 Forbidden: "forbidden""#);

    let error = HttpError::from(error);
    assert_eq!(error.status(), StatusCode::FORBIDDEN);
    assert_eq!(error.detail(), &json!("forbidden"));
    let response = error.into_response();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(values(response.headers(), "x-error"), ["1"]);
}

// A user's error enum that documents every status it answers.

/// Why an item cannot be updated.
enum UpdateError {
    Missing,
    Stale { version: u32 },
}

impl IntoResponse for UpdateError {
    fn into_response(self) -> Response {
        match self {
            UpdateError::Missing => StatusError::<404>::new("Item not found").into_response(),
            UpdateError::Stale { version } => {
                StatusError::<409>::new(json!({"msg": "stale", "version": version})).into_response()
            }
        }
    }
}

impl OperationOutput for UpdateError {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        StatusError::<404>::describe(route, operation)?;
        StatusError::<409>::describe(route, operation)
    }
}

async fn update(Path(id): Path<u32>) -> Result<Json<u32>, UpdateError> {
    match id {
        1 => Ok(Json(2)),
        2 => Err(UpdateError::Stale { version: 3 }),
        _ => Err(UpdateError::Missing),
    }
}

#[tokio::test]
async fn a_user_error_enum_documents_each_status_it_answers() {
    let app = || FastApi::new().get("/items/{id}", update);

    assert_eq!(
        responses(app(), "/items/{id}").await,
        format!(
            r#"{{"200":{{"description":"Successful Response",{JSON_U32}}},"404":{{"description":"Not Found",{HTTP_ERROR_CONTENT}}},"409":{{"description":"Conflict",{HTTP_ERROR_CONTENT}}},"422":{{"description":"Validation Error"}}}}"#
        )
    );
    let (status, _, body) = get(app(), "/items/2").await;
    assert_eq!(
        (status, body.as_str()),
        (
            StatusCode::CONFLICT,
            r#"{"detail":{"msg":"stale","version":3}}"#
        )
    );
    let (status, _, body) = get(app(), "/items/5").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::NOT_FOUND, r#"{"detail":"Item not found"}"#)
    );
}

#[tokio::test]
async fn another_schema_named_http_error_is_a_registration_error() {
    use fastapi_rust::{Definitions, JsonSchema, Schema};

    /// A type of the user's that claims the same name.
    struct Mine;

    impl Schema for Mine {
        fn schema() -> JsonSchema {
            JsonSchema::reference("HTTPError")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("HTTPError", |_| JsonSchema::String);
        }
    }
    impl serde::Serialize for Mine {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str("mine")
        }
    }

    let app = FastApi::new().get("/", || async {
        let r: Result<Json<Mine>, StatusError<404>> = Ok(Json(Mine));
        r
    });

    let errors = build_errors(app);

    assert!(
        matches!(&errors[..], [RouteError::InvalidSchema { .. }]),
        "{errors:?}"
    );
}
