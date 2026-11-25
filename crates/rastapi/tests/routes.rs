//! Behavior of route registration and dispatch, through the public API.

// The shared helper below is not a `#[test]` function, so clippy's test
// exemption does not reach it. A failed `unwrap` here is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use rastapi::{Json, RastApi};
use serde_json::json;
use tower::ServiceExt;

/// Sends one request to the app in-process and returns what came back.
async fn send(app: RastApi, method: &str, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = app.into_router().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn get_route_returns_handler_output() {
    let app = RastApi::new().get("/", || async { "hello" });

    let (status, _, body) = send(app, "GET", "/").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "hello");
}

#[tokio::test]
async fn each_method_reaches_its_own_handler() {
    let app = || {
        RastApi::new()
            .get("/items", || async { "GET" })
            .post("/items", || async { "POST" })
            .put("/items", || async { "PUT" })
            .patch("/items", || async { "PATCH" })
            .delete("/items", || async { "DELETE" })
    };

    for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        let (status, _, body) = send(app(), method, "/items").await;

        assert_eq!(status, StatusCode::OK, "{method}");
        assert_eq!(body, method);
    }
}

#[tokio::test]
async fn json_response_has_json_content_type() {
    let app = RastApi::new().get("/", || async { Json(json!({"message": "Hello"})) });

    let (status, headers, body) = send(app, "GET", "/").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, r#"{"message":"Hello"}"#);
}

#[tokio::test]
async fn unknown_path_is_404() {
    let app = RastApi::new().get("/", || async { "hello" });

    let (status, _, _) = send(app, "GET", "/missing").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wrong_method_is_405_with_allow() {
    let app = RastApi::new().get("/items", || async { "items" });

    let (status, headers, _) = send(app, "POST", "/items").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let allow = headers[header::ALLOW].to_str().unwrap();
    assert!(allow.contains("GET"), "allow header was {allow:?}");
}

#[tokio::test]
async fn trailing_slash_is_not_the_same_route() {
    let app = RastApi::new().get("/items", || async { "items" });

    let (status, _, _) = send(app, "GET", "/items/").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn default_is_an_empty_app() {
    let (status, _, _) = send(RastApi::default(), "GET", "/").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn serve_returns_error_when_address_is_taken() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();

    let result = RastApi::new().serve(address).await;

    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
}
