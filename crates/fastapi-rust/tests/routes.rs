//! Behavior of route registration and dispatch, through the public API.

// The shared helper below is not a `#[test]` function, so clippy's test
// exemption does not reach it. A failed `unwrap` here is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use fastapi_rust::{
    FastApi, Json, Method, PathTemplate, PathTemplateError, RouteError, ServeError,
};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

/// The errors `into_router` reports for `app`.
fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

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

#[tokio::test]
async fn get_route_returns_handler_output() {
    let app = FastApi::new().get("/", || async { "hello" });

    let (status, headers, body) = send(app, "GET", "/").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
    assert_eq!(body, "hello");
}

#[tokio::test]
async fn head_runs_the_get_handler_and_drops_the_body() {
    let app = FastApi::new().get("/", || async { "hello" });

    let (status, headers, body) = send(app, "HEAD", "/").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
    assert_eq!(body, "");
}

#[tokio::test]
async fn each_method_reaches_its_own_handler() {
    let app = || {
        FastApi::new()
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
    let app = FastApi::new().get("/", || async { Json(json!({"message": "Hello"})) });

    let (status, headers, body) = send(app, "GET", "/").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, r#"{"message":"Hello"}"#);
}

#[tokio::test]
async fn unknown_path_is_404() {
    let app = FastApi::new().get("/", || async { "hello" });

    let (status, _, body) = send(app, "GET", "/missing").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, r#"{"detail":"Not Found"}"#);
}

#[tokio::test]
async fn wrong_method_is_405_with_allow() {
    let app = FastApi::new().get("/items", || async { "items" });

    let (status, headers, body) = send(app, "POST", "/items").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers[header::ALLOW], "GET,HEAD");
    assert_eq!(body, r#"{"detail":"Method Not Allowed"}"#);
}

#[tokio::test]
async fn allow_lists_every_registered_method() {
    let app = FastApi::new()
        .post("/items", || async { "created" })
        .delete("/items", || async { "deleted" });

    let (status, headers, _) = send(app, "GET", "/items").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers[header::ALLOW], "POST,DELETE");
}

#[tokio::test]
async fn trailing_slash_is_not_the_same_route() {
    let app = FastApi::new().get("/items", || async { "items" });

    let (status, _, _) = send(app, "GET", "/items/").await;

    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
}

#[tokio::test]
async fn default_is_an_empty_app() {
    let (status, _, _) = send(FastApi::default(), "GET", "/").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn serve_returns_error_when_address_is_taken() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();

    let result = FastApi::new().serve(address).await;

    let ServeError::Io(error) = result.unwrap_err() else {
        panic!("expected an I/O error");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
}

#[tokio::test]
async fn serve_answers_a_request_over_tcp() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    // Ask the system for a free port, then release it for the app to bind.
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let server = tokio::spawn(FastApi::new().get("/", || async { "hello" }).serve(address));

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
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    server.abort();

    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.ends_with("\r\n\r\nhello"), "{response}");
}

// Invalid routes: each case listed in the foundation plan's "Inputs for the
// step 2 plan" table is a typed error from `into_router`, never a panic.

#[test]
fn a_path_without_leading_slash_is_an_invalid_path() {
    let app = FastApi::new().get("items", || async { "items" });

    assert_eq!(
        build_errors(app),
        [RouteError::InvalidPath {
            method: Method::Get,
            path: "items".to_owned(),
            error: PathTemplateError::MissingLeadingSlash,
        }]
    );
}

#[test]
fn the_same_method_and_path_twice_is_a_duplicate() {
    let app = FastApi::new()
        .get("/items", || async { "first" })
        .get("/items", || async { "second" });

    assert_eq!(
        build_errors(app),
        [RouteError::DuplicateRoute {
            method: Method::Get,
            path: "/items".to_owned(),
        }]
    );
}

#[test]
fn the_same_shape_with_other_parameter_names_conflicts() {
    let app = FastApi::new()
        .get("/items/{id}", || async { "read" })
        .delete("/items/{item_id}", || async { "deleted" });

    assert_eq!(
        build_errors(app),
        [RouteError::ConflictingParamNames {
            method: Method::Delete,
            path: "/items/{item_id}".to_owned(),
            existing: "/items/{id}".to_owned(),
        }]
    );
}

#[test]
fn two_parameters_in_one_segment_are_an_invalid_path() {
    let app = FastApi::new().get("/items/{a}-{b}", || async { "items" });

    assert_eq!(
        build_errors(app),
        [RouteError::InvalidPath {
            method: Method::Get,
            path: "/items/{a}-{b}".to_owned(),
            error: PathTemplateError::MixedSegment {
                segment: "{a}-{b}".to_owned(),
            },
        }]
    );
}

#[test]
fn a_segment_starting_with_colon_or_star_is_an_invalid_path() {
    let app = FastApi::new()
        .get("/items/:id", || async { "colon" })
        .get("/files/*rest", || async { "star" });

    assert_eq!(
        build_errors(app),
        [
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/items/:id".to_owned(),
                error: PathTemplateError::ReservedPrefix {
                    segment: ":id".to_owned(),
                },
            },
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/files/*rest".to_owned(),
                error: PathTemplateError::ReservedPrefix {
                    segment: "*rest".to_owned(),
                },
            },
        ]
    );
}

#[test]
fn a_question_mark_or_hash_is_an_invalid_path() {
    let app = FastApi::new()
        .get("/items?all", || async { "query" })
        .post("/items#top", || async { "fragment" });

    assert_eq!(
        build_errors(app),
        [
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/items?all".to_owned(),
                error: PathTemplateError::ForbiddenChar { character: '?' },
            },
            RouteError::InvalidPath {
                method: Method::Post,
                path: "/items#top".to_owned(),
                error: PathTemplateError::ForbiddenChar { character: '#' },
            },
        ]
    );
}

#[test]
fn a_fastapi_converter_is_an_invalid_path() {
    let app = FastApi::new().get("/files/{file_path:path}", || async { "file" });

    assert_eq!(
        build_errors(app),
        [RouteError::InvalidPath {
            method: Method::Get,
            path: "/files/{file_path:path}".to_owned(),
            error: PathTemplateError::InvalidParamName {
                name: "file_path:path".to_owned(),
            },
        }]
    );
}

#[test]
fn percent_space_and_non_ascii_are_rejected_without_panicking() {
    let app = FastApi::new()
        .get("/a%20b", || async { "percent" })
        .get("/a b", || async { "space" })
        .get("/café", || async { "non-ascii" });

    assert_eq!(
        build_errors(app),
        [
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/a%20b".to_owned(),
                error: PathTemplateError::ForbiddenChar { character: '%' },
            },
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/a b".to_owned(),
                error: PathTemplateError::ForbiddenChar { character: ' ' },
            },
            RouteError::InvalidPath {
                method: Method::Get,
                path: "/café".to_owned(),
                error: PathTemplateError::ForbiddenChar { character: 'é' },
            },
        ]
    );
}

/// A path of `count` parameter segments, `/{p0}/{p1}/...`, and a request
/// path that fills them.
fn many_params(count: usize) -> (String, String) {
    let mut template = String::new();
    let mut request = String::new();
    for index in 0..count {
        template.push_str("/{p");
        template.push_str(&index.to_string());
        template.push('}');
        request.push_str("/v");
        request.push_str(&index.to_string());
    }
    (template, request)
}

#[tokio::test]
async fn a_route_with_the_maximum_number_of_parameters_is_served() {
    let (path, request) = many_params(PathTemplate::MAX_PARAMS);
    let app = FastApi::new().get(&path, || async { "many" });

    let (status, _, body) = send(app, "GET", &request).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "many");
}

#[test]
fn a_route_with_too_many_parameters_is_an_invalid_path_not_a_panic() {
    let (path, _) = many_params(PathTemplate::MAX_PARAMS + 1);
    let app = FastApi::new().get(&path, || async { "too many" });

    assert_eq!(
        build_errors(app),
        [RouteError::InvalidPath {
            method: Method::Get,
            path,
            error: PathTemplateError::TooManyParams { count: 26, max: 25 },
        }]
    );
}

#[test]
fn every_invalid_route_is_reported_in_registration_order() {
    let app = FastApi::new()
        .get("/", || async { "root" })
        .post("items", || async { "no slash" })
        .get("/", || async { "again" })
        .put("/items/{id}", || async { "replaced" })
        .patch("/items/{item_id}", || async { "renamed" })
        .delete("/{x}/{x}", || async { "repeated" })
        .delete("/ok", || async { "fine" });

    assert_eq!(
        build_errors(app),
        [
            RouteError::InvalidPath {
                method: Method::Post,
                path: "items".to_owned(),
                error: PathTemplateError::MissingLeadingSlash,
            },
            RouteError::DuplicateRoute {
                method: Method::Get,
                path: "/".to_owned(),
            },
            RouteError::ConflictingParamNames {
                method: Method::Patch,
                path: "/items/{item_id}".to_owned(),
                existing: "/items/{id}".to_owned(),
            },
            RouteError::InvalidPath {
                method: Method::Delete,
                path: "/{x}/{x}".to_owned(),
                error: PathTemplateError::DuplicateParamName {
                    name: "x".to_owned(),
                },
            },
        ]
    );
}

#[tokio::test]
async fn colon_and_star_inside_a_segment_match_literally() {
    let app = || {
        FastApi::new()
            .get("/a:b", || async { "colon" })
            .get("/c*d", || async { "star" })
    };

    let (colon_status, _, colon_body) = send(app(), "GET", "/a:b").await;
    let (star_status, _, star_body) = send(app(), "GET", "/c*d").await;

    assert_eq!(colon_status, StatusCode::OK);
    assert_eq!(colon_body, "colon");
    assert_eq!(star_status, StatusCode::OK);
    assert_eq!(star_body, "star");
}

#[test]
fn route_errors_explain_themselves() {
    let cases = [
        (
            RouteError::InvalidPath {
                method: Method::Get,
                path: "items".to_owned(),
                error: PathTemplateError::MissingLeadingSlash,
            },
            "GET `items`: a path must start with `/`",
        ),
        (
            RouteError::DuplicateRoute {
                method: Method::Post,
                path: "/items".to_owned(),
            },
            "POST `/items`: this route is already registered",
        ),
        (
            RouteError::ConflictingParamNames {
                method: Method::Delete,
                path: "/items/{item_id}".to_owned(),
                existing: "/items/{id}".to_owned(),
            },
            "DELETE `/items/{item_id}`: names its parameters differently from the \
             registered `/items/{id}`; use the same names",
        ),
        (
            RouteError::ReservedPath {
                method: Method::Get,
                path: "/openapi.json".to_owned(),
            },
            "GET `/openapi.json`: this path is reserved for the OpenAPI document",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_build_error_lists_every_route_error() {
    let one = FastApi::new().get("items", || async { "items" });
    let two = FastApi::new()
        .get("items", || async { "items" })
        .get("/x?y", || async { "query" });

    let one = one.into_router().unwrap_err();
    let two = two.into_router().unwrap_err();

    assert_eq!(
        one.to_string(),
        "1 invalid route:\n- GET `items`: a path must start with `/`"
    );
    assert_eq!(
        two.to_string(),
        "2 invalid routes:\n\
         - GET `items`: a path must start with `/`\n\
         - GET `/x?y`: character '?' is not allowed in a path; use ASCII letters, \
         digits or -._~!$&'()*+,;=:@"
    );
}

#[tokio::test]
async fn serve_reports_invalid_routes_before_binding() {
    // The address is taken, so reaching the bind step would give an I/O error.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();
    let app = FastApi::new().get("items", || async { "items" });

    let result = app.serve(address).await;

    let ServeError::Build(error) = result.unwrap_err() else {
        panic!("expected a build error");
    };
    assert_eq!(
        error.errors(),
        [RouteError::InvalidPath {
            method: Method::Get,
            path: "items".to_owned(),
            error: PathTemplateError::MissingLeadingSlash,
        }]
    );
}

#[test]
fn serve_errors_show_the_underlying_error() {
    let build = FastApi::new()
        .get("items", || async { "items" })
        .into_router()
        .unwrap_err();
    let io = std::io::Error::new(std::io::ErrorKind::AddrInUse, "address in use");

    assert_eq!(
        ServeError::Build(build).to_string(),
        "1 invalid route:\n- GET `items`: a path must start with `/`"
    );
    assert_eq!(ServeError::Io(io).to_string(), "address in use");
}

// Defense in depth: fastapi-rust's path grammar must never be looser than what
// `axum` accepts and can match. This property registers random routes and
// checks that building the router never panics and that every route fastapi-rust
// accepted answers a request built from its own template.

mod reachability {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use fastapi_rust::{FastApi, Method, PathTemplate, RouteRegistry, Segment};
    use http_body_util::BodyExt;
    use proptest::prelude::*;
    use tower::ServiceExt;

    fn method() -> impl Strategy<Value = Method> {
        prop_oneof![
            Just(Method::Get),
            Just(Method::Put),
            Just(Method::Post),
            Just(Method::Delete),
            Just(Method::Patch),
        ]
    }

    /// One segment's text: a literal from `literal` or a `{name}` from `name`,
    /// a parameter with probability `param_weight` in 10.
    fn segment(
        literal: &'static str,
        name: &'static str,
        param_weight: u32,
    ) -> impl Strategy<Value = String> {
        prop_oneof![
            10 - param_weight => literal.prop_map(|text: String| text),
            param_weight => name.prop_map(|name: String| format!("{{{name}}}")),
        ]
    }

    /// Template texts of three kinds: short ones over a tiny alphabet, so
    /// that static and parameter segments overlap often; general ones over the
    /// whole allowed literal alphabet with long names; and long ones made
    /// mostly of parameters, around the router's parameter limit.
    fn template_text() -> impl Strategy<Value = String> {
        let pieces = prop_oneof![
            prop::collection::vec(segment("[ab]?", "[ab]", 5), 1..4),
            prop::collection::vec(
                segment(
                    "[a-zA-Z0-9._~!$&'()*+,;=:@-]{0,6}",
                    "[A-Za-z_][A-Za-z0-9_]{0,40}",
                    4
                ),
                1..10
            ),
            prop::collection::vec(
                segment("[a-z]{1,3}", "[A-Za-z_][A-Za-z0-9_]{0,12}", 9),
                20..32
            ),
        ];
        pieces.prop_map(|pieces| format!("/{}", pieces.join("/")))
    }

    fn routes() -> impl Strategy<Value = Vec<(Method, String)>> {
        prop::collection::vec((method(), template_text()), 1..12)
    }

    /// Registers every route; the handler of route `index` answers `route
    /// {index}`.
    fn register_all(routes: &[(Method, String)]) -> FastApi {
        let mut app = FastApi::new();
        for (index, (method, path)) in routes.iter().enumerate() {
            let body = format!("route {index}");
            let handler = move || {
                let body = body.clone();
                async move { body }
            };
            app = match method {
                Method::Get => app.get(path, handler),
                Method::Put => app.put(path, handler),
                Method::Post => app.post(path, handler),
                Method::Delete => app.delete(path, handler),
                Method::Patch => app.patch(path, handler),
            };
        }
        app
    }

    /// The routes fastapi-rust accepts, in order, worked out with its public pure
    /// core: the template parses, is not a reserved path, and the registry
    /// takes it.
    fn accepted(routes: &[(Method, String)]) -> Vec<(Method, String)> {
        let mut registry = RouteRegistry::new();
        routes
            .iter()
            .filter(|(method, path)| {
                path != "/openapi.json"
                    && path != "/docs"
                    && PathTemplate::parse(path)
                        .is_ok_and(|template| registry.register(*method, template).is_ok())
            })
            .cloned()
            .collect()
    }

    /// A request path for `template`: literals as written, each parameter
    /// replaced by a value longer than any generated literal, so the request
    /// cannot match a more specific route by accident.
    fn request_path(template: &PathTemplate) -> String {
        let pieces: Vec<String> = template
            .segments()
            .iter()
            .enumerate()
            .map(|(index, segment)| match segment {
                Segment::Literal(text) => text.clone(),
                Segment::Param(_) => format!("value{index:02}xyz"),
            })
            .collect();
        format!("/{}", pieces.join("/"))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        #[test]
        fn every_accepted_route_builds_and_is_reachable(routes in routes()) {
            // Building an app from all the routes, accepted or not, must not
            // panic, whatever it returns.
            let _ = register_all(&routes).into_router();

            let accepted = accepted(&routes);
            let router = register_all(&accepted).into_router();
            prop_assert!(router.is_ok(), "{:?}", router.err());
            let router = router.unwrap();

            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            for (index, (method, path)) in accepted.iter().enumerate() {
                let template = PathTemplate::parse(path).unwrap();
                let uri = request_path(&template);
                let request = Request::builder()
                    .method(method.to_string().as_str())
                    .uri(uri.as_str())
                    .body(Body::empty());
                prop_assert!(request.is_ok(), "{method} {path}: invalid request URI {uri}");
                let response = runtime.block_on(router.clone().oneshot(request.unwrap())).unwrap();
                let status = response.status();
                let bytes = runtime
                    .block_on(response.into_body().collect())
                    .unwrap()
                    .to_bytes();

                prop_assert_eq!(status, StatusCode::OK, "{} {} via {}", method, path, uri);
                let expected = format!("route {index}");
                prop_assert_eq!(bytes.as_ref(), expected.as_bytes());
            }
        }
    }
}

#[tokio::test]
async fn an_unknown_path_is_answered_like_fastapi_does() {
    let app = FastApi::new().get("/items", || async { "items" });

    let (status, headers, body) = send(app, "GET", "/nothing").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, r#"{"detail":"Not Found"}"#);
}

#[tokio::test]
async fn a_method_the_path_does_not_have_is_answered_like_fastapi_does() {
    let app = || {
        FastApi::new()
            .get("/items", || async { "items" })
            .post("/items", || async { "created" })
    };

    let (status, headers, body) = send(app(), "DELETE", "/items").await;

    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body, r#"{"detail":"Method Not Allowed"}"#);
    // The methods the path does have are still named.
    assert_eq!(headers[header::ALLOW], "GET,HEAD,POST");

    // The same holds for the paths the framework serves itself.
    let (status, _, body) = send(app(), "POST", "/openapi.json").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body, r#"{"detail":"Method Not Allowed"}"#);
}

#[tokio::test]
async fn a_head_request_to_an_unknown_path_has_no_body() {
    let app = FastApi::new().get("/items", || async { "items" });

    let (status, _, body) = send(app, "HEAD", "/nothing").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, "");
}
