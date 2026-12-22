//! The `/docs` Swagger UI page, through the public API.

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

/// Fetches `/docs`, checks the status and headers, returns the body.
async fn page(app: FastApi) -> String {
    let (status, headers, body) = send(app, "GET", "/docs").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CONTENT_LENGTH], body.len().to_string());
    assert_eq!(headers.len(), 2, "{headers:?}");
    body
}

/// The `<title>` element the page has for an app titled `title`, already
/// escaped by the caller.
fn title_element(escaped: &str) -> String {
    format!("<title>{escaped} - Swagger UI</title>")
}

const CSS: &str = "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css";
const BUNDLE: &str = "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js";

#[tokio::test]
async fn the_page_is_the_swagger_ui_shell() {
    let body = page(FastApi::new()).await;

    assert_eq!(
        body,
        concat!(
            "<!DOCTYPE html>\n",
            "<html>\n",
            "<head>\n",
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n",
            "<link type=\"text/css\" rel=\"stylesheet\" href=\"https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css\">\n",
            "<title>fastapi-rust - Swagger UI</title>\n",
            "</head>\n",
            "<body>\n",
            "<div id=\"swagger-ui\">\n",
            "</div>\n",
            "<script src=\"https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js\"></script>\n",
            "<script>\n",
            "const ui = SwaggerUIBundle({\n",
            "    url: \"/openapi.json\",\n",
            "    dom_id: \"#swagger-ui\",\n",
            "    layout: \"BaseLayout\",\n",
            "    deepLinking: true,\n",
            "    showExtensions: true,\n",
            "    showCommonExtensions: true,\n",
            "    presets: [\n",
            "        SwaggerUIBundle.presets.apis,\n",
            "    ],\n",
            "})\n",
            "</script>\n",
            "</body>\n",
            "</html>\n",
        )
    );
}

#[tokio::test]
async fn the_page_loads_swagger_ui_from_the_cdn_and_points_at_the_document() {
    let body = page(FastApi::new()).await;

    assert!(body.contains(&format!("href=\"{CSS}\"")), "{body}");
    assert!(body.contains(&format!("src=\"{BUNDLE}\"")), "{body}");
    assert!(body.contains("url: \"/openapi.json\""), "{body}");
    assert!(body.contains("id=\"swagger-ui\""), "{body}");
    assert!(body.contains("dom_id: \"#swagger-ui\""), "{body}");
}

#[tokio::test]
async fn the_title_of_the_app_is_the_page_title() {
    let body = page(FastApi::new().title("Items API")).await;

    assert!(body.contains(&title_element("Items API")), "{body}");
    assert!(!body.contains("<title>fastapi-rust"), "{body}");
}

#[tokio::test]
async fn the_title_appears_only_inside_the_title_element() {
    let body = page(FastApi::new().title("Unique Marker")).await;

    assert_eq!(body.matches("Unique Marker").count(), 1, "{body}");
    assert!(body.contains(&title_element("Unique Marker")), "{body}");
}

#[tokio::test]
async fn html_in_the_title_cannot_close_the_title_or_open_a_script() {
    let body = page(FastApi::new().title("</title><script>alert(1)</script>")).await;

    assert!(
        body.contains(&title_element(
            "&lt;/title&gt;&lt;script&gt;alert(1)&lt;/script&gt;"
        )),
        "{body}"
    );
    assert!(!body.contains("<script>alert(1)"), "{body}");
    assert_eq!(body.matches("<script").count(), 2, "{body}");
    assert_eq!(body.matches("</title>").count(), 1, "{body}");
}

#[tokio::test]
async fn each_special_character_of_the_title_is_escaped() {
    let cases = [
        ("&", "&amp;"),
        ("<", "&lt;"),
        (">", "&gt;"),
        ("\"", "&quot;"),
        ("'", "&#x27;"),
        (
            "Tom & Jerry's \"<API>\"",
            "Tom &amp; Jerry&#x27;s &quot;&lt;API&gt;&quot;",
        ),
        // Already-escaped text is escaped again: the title is text, not HTML.
        ("&amp;", "&amp;amp;"),
        ("plain café API", "plain café API"),
        ("", ""),
    ];

    for (title, escaped) in cases {
        let body = page(FastApi::new().title(title)).await;

        assert!(body.contains(&title_element(escaped)), "{title:?}: {body}");
    }
}

#[test]
fn the_docs_path_is_reserved_for_every_method() {
    let app = FastApi::new()
        .get("/docs", || async { "mine" })
        .put("/docs", || async { "mine" })
        .post("/docs", || async { "mine" })
        .delete("/docs", || async { "mine" })
        .patch("/docs", || async { "mine" });

    let error = app.into_router().unwrap_err();

    let reserved = |method| RouteError::ReservedPath {
        method,
        path: "/docs".to_owned(),
    };
    assert_eq!(
        error.errors(),
        [
            reserved(Method::Get),
            reserved(Method::Put),
            reserved(Method::Post),
            reserved(Method::Delete),
            reserved(Method::Patch),
        ]
    );
}

#[test]
fn the_reserved_docs_path_error_names_the_page() {
    let error = RouteError::ReservedPath {
        method: Method::Post,
        path: "/docs".to_owned(),
    };

    assert_eq!(
        error.to_string(),
        "POST `/docs`: this path is reserved for the Swagger UI page"
    );
}

#[tokio::test]
async fn the_document_does_not_list_the_page() {
    let app = FastApi::new().get("/items", || async { "items" });

    let (status, _, body) = send(app, "GET", "/openapi.json").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        concat!(
            r#"{"openapi":"3.1.0","info":{"title":"fastapi-rust","version":"0.1.0"},"#,
            r#""paths":{"/items":{"get":{"responses":{"200":{"description":"Successful Response","content":{"text/plain; charset=utf-8":{"schema":{"type":"string"}}}}}}}}}"#
        )
    );
}

#[tokio::test]
async fn the_page_only_answers_get_and_head() {
    let (status, headers, body) = send(FastApi::new(), "POST", "/docs").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers[header::ALLOW], "GET,HEAD");
    assert_eq!(body, r#"{"detail":"Method Not Allowed"}"#);
}

#[tokio::test]
async fn a_trailing_slash_redirects_to_the_page() {
    let (status, headers, body) = send(FastApi::new(), "GET", "/docs/").await;

    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/docs");
    assert_eq!(body, "");
}

#[tokio::test]
async fn head_answers_with_the_headers_and_no_body() {
    let (status, headers, body) = send(FastApi::new(), "HEAD", "/docs").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(body, "");
}

#[tokio::test]
async fn a_parameter_route_at_the_root_does_not_capture_the_page() {
    let app = || FastApi::new().get("/{name}", || async { "user route" });

    let body = page(app()).await;
    let (status, _, other) = send(app(), "GET", "/other").await;

    assert!(body.contains(&title_element("fastapi-rust")), "{body}");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other, "user route");
}

#[tokio::test]
async fn the_page_path_is_reserved_for_every_method_of_a_parameter_route() {
    // `/{name}` takes `POST /other`, but `/docs` stays the page's path for
    // every method: a POST there is not routed to the user's handler.
    let app = || FastApi::new().post("/{name}", || async { "user route" });

    let (reserved_status, reserved_headers, reserved_body) = send(app(), "POST", "/docs").await;
    let (other_status, _, other_body) = send(app(), "POST", "/other").await;

    assert_eq!(reserved_status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reserved_headers[header::ALLOW], "GET,HEAD");
    assert_eq!(reserved_body, r#"{"detail":"Method Not Allowed"}"#);
    assert_eq!(other_status, StatusCode::OK);
    assert_eq!(other_body, "user route");
}

#[test]
fn reserved_path_message_does_not_guess_the_owner_of_an_unknown_path() {
    let error = RouteError::ReservedPath {
        method: Method::Get,
        path: "/redoc".to_owned(),
    };
    assert_eq!(error.to_string(), "GET `/redoc`: this path is reserved");
}
