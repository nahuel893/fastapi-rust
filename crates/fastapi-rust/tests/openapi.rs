//! The `/openapi.json` document, through the public API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use fastapi_rust::{FastApi, Method, RouteError};
use http_body_util::BodyExt;
use tower::ServiceExt;

/// Sends one request to the app in-process and returns what came back.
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

/// Fetches `/openapi.json`, checks the status and headers, returns the body.
async fn document(app: FastApi) -> String {
    let (status, headers, body) = send(app, "GET", "/openapi.json").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(headers[header::CONTENT_LENGTH], body.len().to_string());
    assert_eq!(headers.len(), 2, "{headers:?}");
    body
}

const OK: &str = r#"{"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#;

// A handler that reads no path parameter still documents the template's
// parameters, as required strings: an OpenAPI operation must list every
// parameter of its path.
const ID: &str = r#"{"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#;
const NAME: &str = r#"{"parameters":[{"name":"name","in":"path","required":true,"schema":{"type":"string"}}],"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}"#;

#[tokio::test]
async fn an_empty_app_has_no_paths() {
    let body = document(FastApi::new()).await;

    assert_eq!(
        body,
        r#"{"openapi":"3.1.0","info":{"title":"fastapi-rust","version":"0.1.0"},"paths":{}}"#
    );
}

#[tokio::test]
async fn one_route_is_one_path_with_one_operation() {
    let app = FastApi::new().get("/items/{id}", || async { "item" });

    let body = document(app).await;

    assert_eq!(
        body,
        format!(
            r#"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"/items/{{id}}":{{"get":{ID}}}}}}}"#
        )
    );
}

#[tokio::test]
async fn paths_are_sorted_and_operations_follow_method_order() {
    let app = FastApi::new()
        .patch("/items/{id}", || async { "updated" })
        .post("/items", || async { "created" })
        .get("/items/{id}", || async { "read" })
        .delete("/items/{id}", || async { "deleted" })
        .put("/items/{id}", || async { "replaced" })
        .get("/", || async { "root" });

    let body = document(app).await;

    assert_eq!(
        body,
        format!(
            concat!(
                r#"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"#,
                r#""/":{{"get":{OK}}},"#,
                r#""/items":{{"post":{OK}}},"#,
                r#""/items/{{id}}":{{"get":{ID},"put":{ID},"delete":{ID},"patch":{ID}}}"#,
                r#"}}}}"#
            ),
            OK = OK,
            ID = ID
        )
    );
}

#[tokio::test]
async fn registration_order_does_not_change_the_document() {
    let forward = FastApi::new()
        .get("/b", || async { "b" })
        .post("/a/{id}", || async { "a" })
        .get("/a/{id}", || async { "a" })
        .delete("/a", || async { "a" });
    let backward = FastApi::new()
        .delete("/a", || async { "a" })
        .get("/a/{id}", || async { "a" })
        .post("/a/{id}", || async { "a" })
        .get("/b", || async { "b" });

    let forward = document(forward).await;
    let backward = document(backward).await;

    assert_eq!(forward, backward);
    assert_eq!(
        forward,
        format!(
            concat!(
                r#"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"#,
                r#""/a":{{"delete":{OK}}},"#,
                r#""/a/{{id}}":{{"get":{ID},"post":{ID}}},"#,
                r#""/b":{{"get":{OK}}}"#,
                r#"}}}}"#
            ),
            OK = OK,
            ID = ID
        )
    );
}

#[tokio::test]
async fn title_and_version_are_set_by_the_app() {
    let app = FastApi::new().title("Items API").version("2.1.0");

    let body = document(app).await;

    assert_eq!(
        body,
        r#"{"openapi":"3.1.0","info":{"title":"Items API","version":"2.1.0"},"paths":{}}"#
    );
}

#[tokio::test]
async fn title_and_version_are_escaped_as_json() {
    let app = FastApi::new().title("The \"best\" API").version("1.0");

    let body = document(app).await;

    assert_eq!(
        body,
        r#"{"openapi":"3.1.0","info":{"title":"The \"best\" API","version":"1.0"},"paths":{}}"#
    );
}

#[test]
fn the_openapi_path_is_reserved_for_every_method() {
    let app = FastApi::new()
        .get("/openapi.json", || async { "mine" })
        .post("/openapi.json", || async { "mine" });

    let error = app.into_router().unwrap_err();

    assert_eq!(
        error.errors(),
        [
            RouteError::ReservedPath {
                method: Method::Get,
                path: "/openapi.json".to_owned(),
            },
            RouteError::ReservedPath {
                method: Method::Post,
                path: "/openapi.json".to_owned(),
            },
        ]
    );
}

#[tokio::test]
async fn the_document_only_answers_get_and_head() {
    let (status, headers, body) = send(FastApi::new(), "POST", "/openapi.json").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers[header::ALLOW], "GET,HEAD");
    assert_eq!(body, r#"{"detail":"Method Not Allowed"}"#);
}

#[tokio::test]
async fn a_parameter_route_at_the_root_does_not_capture_the_document() {
    let app = || FastApi::new().get("/{name}", || async { "user route" });

    let body = document(app()).await;
    let (status, _, other) = send(app(), "GET", "/other.json").await;

    assert_eq!(
        body,
        format!(
            r#"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"/{{name}}":{{"get":{NAME}}}}}}}"#
        )
    );
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other, "user route");
}

#[tokio::test]
async fn the_document_path_is_reserved_for_every_method_of_a_parameter_route() {
    // `/{name}` is accepted and listed, but `/openapi.json` stays the
    // document's path for every method: a POST there is not routed to it.
    let app = || FastApi::new().post("/{name}", || async { "user route" });

    let body = document(app()).await;
    let (reserved_status, reserved_headers, reserved_body) =
        send(app(), "POST", "/openapi.json").await;
    let (other_status, _, other_body) = send(app(), "POST", "/other.json").await;

    assert_eq!(
        body,
        format!(
            r#"{{"openapi":"3.1.0","info":{{"title":"fastapi-rust","version":"0.1.0"}},"paths":{{"/{{name}}":{{"post":{NAME}}}}}}}"#
        )
    );
    assert_eq!(reserved_status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reserved_headers[header::ALLOW], "GET,HEAD");
    assert_eq!(reserved_body, r#"{"detail":"Method Not Allowed"}"#);
    assert_eq!(other_status, StatusCode::OK);
    assert_eq!(other_body, "user route");
}
