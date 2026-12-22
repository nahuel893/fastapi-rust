//! The `307` to the path with its trailing slash toggled, as Starlette
//! answers it.

#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use fastapi_rust::{FastApi, Path};
use http_body_util::BodyExt;
use proptest::prelude::*;
use tower::ServiceExt;

fn router() -> Router {
    FastApi::new()
        .get("/", || async { "root" })
        .get("/items", || async { "items" })
        .get("/items/{id}", |Path(id): Path<String>| async move { id })
        .post("/slash/", || async { "slash" })
        .get("/both", || async { "both" })
        .get("/both/", || async { "both/" })
        .into_router()
        .unwrap()
}

/// The status, the `Location` and the body of the answer.
async fn send(
    router: Router,
    method: &str,
    uri: &str,
    host: Option<&str>,
) -> (StatusCode, Option<String>, String) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(host) = host {
        request = request.header(header::HOST, host);
    }
    let response = router
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, location, String::from_utf8(body.to_vec()).unwrap())
}

async fn location(uri: &str) -> Option<String> {
    let (status, location, body) = send(router(), "GET", uri, Some("api.test:8000")).await;
    if location.is_some() {
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::TEMPORARY_REDIRECT, "")
        );
    }
    location
}

#[tokio::test]
async fn an_extra_slash_is_removed() {
    assert_eq!(
        location("/items/").await.unwrap(),
        "http://api.test:8000/items"
    );
    assert_eq!(
        location("/items/7/").await.unwrap(),
        "http://api.test:8000/items/7"
    );
    assert_eq!(
        location("/items/7///").await.unwrap(),
        "http://api.test:8000/items/7"
    );
}

#[tokio::test]
async fn a_missing_slash_is_added_whatever_the_method() {
    for method in ["GET", "POST", "DELETE", "OPTIONS"] {
        let (status, location, _) = send(router(), method, "/slash", Some("h")).await;
        assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(location.unwrap(), "http://h/slash/");
    }
}

#[tokio::test]
async fn the_query_and_the_encoding_are_kept_as_sent() {
    assert_eq!(
        location("/items/a%2Fb%25%20c/?q=h%C3%A9&x=/&x")
            .await
            .unwrap(),
        "http://api.test:8000/items/a%2Fb%25%20c?q=h%C3%A9&x=/&x"
    );
    assert_eq!(
        location("/items/?").await.unwrap(),
        "http://api.test:8000/items?"
    );
}

#[tokio::test]
async fn the_documentation_routes_are_routes_too() {
    assert_eq!(
        location("/docs/").await.unwrap(),
        "http://api.test:8000/docs"
    );
    assert_eq!(
        location("/openapi.json/").await.unwrap(),
        "http://api.test:8000/openapi.json"
    );
}

#[tokio::test]
async fn a_path_with_a_route_is_never_redirected() {
    for uri in ["/", "/both", "/both/", "/items", "/items/7"] {
        let (status, location, _) = send(router(), "GET", uri, Some("h")).await;
        assert_eq!((status, location), (StatusCode::OK, None), "{uri}");
    }
    let (status, location, _) = send(router(), "PUT", "/items", Some("h")).await;
    assert_eq!((status, location), (StatusCode::METHOD_NOT_ALLOWED, None));
}

#[tokio::test]
async fn a_path_without_a_route_either_way_is_not_found() {
    for uri in ["/nope", "/nope/", "//", "//items", "/items/a/b/", "/docs/x"] {
        let (status, location, body) = send(router(), "GET", uri, Some("h")).await;
        assert_eq!((status, location), (StatusCode::NOT_FOUND, None), "{uri}");
        assert_eq!(body, r#"{"detail":"Not Found"}"#);
    }
}

#[tokio::test]
async fn an_empty_parameter_is_not_a_redirect_target() {
    // The router takes `//b/` for `/{a}/b/`; Starlette, and so the
    // redirect, does not.
    let router = FastApi::new()
        .get("/{a}/b/", || async { "found" })
        .into_router()
        .unwrap();
    let (status, ..) = send(router.clone(), "GET", "//b", Some("h")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, ..) = send(router, "GET", "/x/b", Some("h")).await;
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
}

#[tokio::test]
async fn without_a_valid_host_the_location_is_only_the_path() {
    for host in [
        None,
        Some(""),
        Some("evil.test/x?"),
        Some("a b"),
        Some("u@evil.test"),
    ] {
        let (status, location, _) = send(router(), "GET", "/items/?q=1", host).await;
        assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(location.unwrap(), "/items?q=1", "{host:?}");
    }
}

#[tokio::test]
async fn the_scheme_and_authority_of_the_uri_are_used() {
    let (_, location, _) = send(router(), "GET", "https://api.test/items/", None).await;
    assert_eq!(location.unwrap(), "https://api.test/items");
}

#[tokio::test]
async fn an_app_nested_under_a_prefix_keeps_it() {
    let nested = || Router::new().nest("/v1", router());

    let (status, location, _) = send(nested(), "GET", "/v1/items/?q=1", Some("h")).await;
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(location.unwrap(), "http://h/v1/items?q=1");

    assert_eq!(
        send(nested(), "GET", "/v1/slash", Some("h"))
            .await
            .1
            .unwrap(),
        "http://h/v1/slash/"
    );
    assert_eq!(
        send(nested(), "GET", "/v1/nope/", Some("h")).await.0,
        StatusCode::NOT_FOUND
    );
}

/// Templates with literals and parameters, some ending with a slash.
fn template() -> impl Strategy<Value = String> {
    (
        prop::collection::vec(prop_oneof!["[ab]", Just("{p}".to_owned())], 1..4),
        any::<bool>(),
    )
        .prop_map(|(segments, slash)| {
            let named: Vec<String> = segments
                .iter()
                .enumerate()
                .map(|(index, segment)| segment.replace("{p}", &format!("{{p{index}}}")))
                .collect();
            format!("/{}{}", named.join("/"), if slash { "/" } else { "" })
        })
}

/// Paths over the same alphabet, empty segments included.
fn path() -> impl Strategy<Value = String> {
    prop::collection::vec("[abc]?", 1..5).prop_map(|segments| format!("/{}", segments.join("/")))
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// An app with the templates `FastApi` takes together.
fn app(templates: &[String]) -> Router {
    let mut accepted: Vec<&String> = Vec::new();
    let build = |templates: &[&String]| {
        templates
            .iter()
            .fold(FastApi::new(), |app, template| {
                app.get(template, || async { "found" })
            })
            .into_router()
    };
    for template in templates {
        accepted.push(template);
        if build(&accepted).is_err() {
            accepted.pop();
        }
    }
    build(&accepted).unwrap()
}

proptest! {
    /// Lean: `redirect_target_has_route`, `redirect_source_has_no_route`
    /// and `redirect_never_chains` (`Redirect.lean`), against the router
    /// itself: following a redirect always reaches a handler, and a path
    /// is `404` only when neither form of it has a route, paths with an
    /// empty segment aside.
    #[test]
    fn redirect_never_chains(
        templates in prop::collection::vec(template(), 1..6),
        path in path(),
    ) {
        block_on(async {
            let app = app(&templates);
            let (status, location, _) = send(app.clone(), "GET", &path, None).await;
            match status {
                StatusCode::OK => {}
                StatusCode::TEMPORARY_REDIRECT => {
                    let target = location.unwrap();
                    let (status, ..) = send(app, "GET", &target, None).await;
                    prop_assert_eq!(status, StatusCode::OK, "{} -> {}", path, target);
                }
                StatusCode::NOT_FOUND => {
                    let toggled = match path.trim_end_matches('/') {
                        "" => return Ok(()),
                        trimmed if trimmed.len() < path.len() => trimmed.to_owned(),
                        _ => format!("{path}/"),
                    };
                    if path.contains("//") {
                        return Ok(());
                    }
                    let (status, ..) = send(app, "GET", &toggled, None).await;
                    prop_assert_ne!(status, StatusCode::OK, "{} is a route", toggled);
                }
                status => prop_assert!(false, "unexpected {}", status),
            }
            Ok(())
        })?;
    }
}
