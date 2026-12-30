//! Dependencies of the app, of routers and of routes: the order, the errors
//! and what they document. The answers were measured on FastAPI 0.165.

#![allow(clippy::unwrap_used, clippy::similar_names)]

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use fastapi_rust::params::{Field, ParamValues, Params};
use fastapi_rust::{
    ApiRouter, Cleanup, Depends, FastApi, Header, HttpError, Json, Outcome, Path, Query,
    RouteError, State, StatusError, dependency, get, post,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<&'static str>>>);

impl Log {
    fn add(&self, text: &'static str) {
        self.0.lock().unwrap().push(text);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

macro_rules! logged {
    ($($name:ident),*) => {$(
        #[dependency]
        async fn $name(State(log): State<Log>) -> Result<&'static str, HttpError> {
            log.add(stringify!($name));
            Ok(stringify!($name))
        }
    )*};
}

logged!(of_app, of_outer, of_inner, of_route, of_argument, twice);

macro_rules! number {
    ($name:ident, $key:literal) => {
        #[allow(dead_code)]
        struct $name(i64);

        impl Params for $name {
            type Values = (i64,);

            fn fields() -> <Self::Values as ParamValues>::Fields {
                (Field::new($key),)
            }

            fn from_values((value,): Self::Values) -> Self {
                Self(value)
            }
        }
    };
}

number!(A, "a");
number!(B, "b");
number!(C, "c");
number!(Token, "x-token");

#[dependency]
async fn needs_a(Query(a): Query<A>, State(log): State<Log>) -> Result<i64, HttpError> {
    log.add("needs_a");
    Ok(a.0)
}

#[dependency]
async fn needs_b(Query(b): Query<B>) -> Result<i64, HttpError> {
    Ok(b.0)
}

#[dependency]
async fn guard(
    Header(token): Header<Token>,
    State(log): State<Log>,
) -> Result<(), StatusError<401>> {
    log.add("guard");
    if token.0 == 1 {
        Ok(())
    } else {
        Err(StatusError::new("no"))
    }
}

#[dependency]
async fn transaction(cleanup: Cleanup, State(log): State<Log>) -> Result<(), HttpError> {
    cleanup.add(move |outcome| async move {
        log.add(match outcome {
            Outcome::Success => "commit",
            Outcome::Failure => "rollback",
        });
        Ok::<_, HttpError>(())
    });
    Ok(())
}

#[get("/x", dependencies = [of_route, twice])]
async fn x(
    Depends(_): Depends<of_argument>,
    Depends(_): Depends<twice>,
    State(log): State<Log>,
) -> &'static str {
    log.add("handler");
    "x"
}

#[post("/c", dependencies = [needs_b])]
async fn c(Query(C(_)): Query<C>, State(log): State<Log>, Json(_): Json<Vec<u8>>) -> &'static str {
    log.add("handler");
    "c"
}

#[get("/plain")]
async fn plain() -> &'static str {
    "plain"
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body).into_owned();
    (
        status,
        serde_json::from_slice(&body).unwrap_or(Value::from(text)),
    )
}

fn get_request(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

fn post_json(path: &str, token: Option<&str>, body: &'static str) -> Request<Body> {
    let mut request = Request::post(path).header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("x-token", token);
    }
    request.body(Body::from(body)).unwrap()
}

fn locations(body: &Value) -> Vec<String> {
    let details = body["detail"].as_array().unwrap();
    details.iter().map(|d| d["loc"].to_string()).collect()
}

fn nested(log: &Log) -> FastApi {
    let inner = ApiRouter::new()
        .add_route::<x>()
        .depends::<of_inner>()
        .depends::<twice>();
    let outer = ApiRouter::new()
        .prefix("/v1")
        .include_router(inner)
        .depends::<of_outer>();
    FastApi::new()
        .include_router(outer)
        .depends::<of_app>()
        .state(log.clone())
}

#[tokio::test]
async fn they_run_from_the_outside_in_and_once() {
    let log = Log::default();
    let router = nested(&log).into_router().unwrap();

    let (status, _) = send(&router, get_request("/v1/x")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        log.take(),
        [
            "of_app",
            "of_outer",
            "of_inner",
            "twice",
            "of_route",
            "of_argument",
            "handler"
        ]
    );
}

#[tokio::test]
async fn they_do_not_run_without_a_route() {
    let log = Log::default();
    let app = nested(&log).get("/slash/", || async { "" });
    let router = app.into_router().unwrap();

    for (method, path, status) in [
        ("GET", "/none", 404),
        ("POST", "/v1/x", 405),
        ("GET", "/slash", 307),
        ("GET", "/docs", 200),
        ("GET", "/openapi.json", 200),
    ] {
        let request = Request::builder().method(method).uri(path);
        let (found, _) = send(&router, request.body(Body::empty()).unwrap()).await;
        assert_eq!(found.as_u16(), status, "{path}");
    }
    assert_eq!(log.take(), [""; 0]);
}

fn rejecting(log: &Log) -> Router {
    let routes = ApiRouter::new()
        .depends::<needs_a>()
        .depends::<guard>()
        .depends::<transaction>()
        .add_route::<c>();
    FastApi::new()
        .state(log.clone())
        .include_router(routes)
        .into_router()
        .unwrap()
}

#[tokio::test]
async fn every_rejected_argument_is_in_one_422() {
    let log = Log::default();
    let router = rejecting(&log);

    let (status, body) = send(&router, post_json("/c?c=z", None, "[300]")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        locations(&body),
        [
            r#"["query","a"]"#,
            r#"["header","x-token"]"#,
            r#"["query","b"]"#,
            r#"["query","c"]"#,
            r#"["body",0]"#,
        ]
    );
    // No handler, and what was opened is undone.
    assert_eq!(log.take(), ["rollback"]);
}

#[tokio::test]
async fn a_rejection_alone_stops_the_handler() {
    let log = Log::default();
    let router = rejecting(&log);

    let (status, body) = send(&router, post_json("/c?a=1&c=1", Some("1"), "[1]")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locations(&body), [r#"["query","b"]"#]);
    assert_eq!(log.take(), ["needs_a", "guard", "rollback"]);
}

#[tokio::test]
async fn an_error_ends_the_request_and_wins_over_the_422() {
    let log = Log::default();
    let router = rejecting(&log);

    let (status, body) = send(&router, post_json("/c", Some("2"), "[300]")).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, json!({"detail": "no"}));
    assert_eq!(log.take(), ["guard"]);
}

#[tokio::test]
async fn an_error_of_the_handler_arguments_wins_too() {
    let routes = ApiRouter::new()
        .depends::<needs_a>()
        .get("/me", |Depends(()): Depends<guard>| async { "me" });
    let router = FastApi::new()
        .state(Log::default())
        .include_router(routes)
        .into_router()
        .unwrap();
    let request = Request::get("/me").header("x-token", "2");

    let (status, _) = send(&router, request.body(Body::empty()).unwrap()).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn everything_right_reaches_the_handler_and_commits() {
    let log = Log::default();
    let router = rejecting(&log);

    let (status, body) = send(&router, post_json("/c?a=1&b=1&c=1", Some("1"), "[1]")).await;

    assert_eq!((status, body), (StatusCode::OK, json!("c")));
    assert_eq!(log.take(), ["needs_a", "guard", "handler", "commit"]);
}

#[tokio::test]
async fn a_handler_without_arguments_is_guarded() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log)
        .include_router(ApiRouter::new().depends::<guard>().add_route::<plain>())
        .into_router()
        .unwrap();
    let ask = |token: &'static str| {
        let request = Request::get("/plain").header("x-token", token);
        send(&router, request.body(Body::empty()).unwrap())
    };

    assert_eq!(ask("1").await.0, StatusCode::OK);
    assert_eq!(ask("2").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(ask("z").await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn an_override_replaces_them_and_what_they_need() {
    let guarded =
        || FastApi::new().include_router(ApiRouter::new().depends::<guard>().add_route::<plain>());
    let missing = guarded().into_router().unwrap_err();
    assert!(
        matches!(missing.errors(), [RouteError::MissingState { path, .. }] if path == "/plain"),
        "{missing}"
    );

    let router = guarded()
        .override_dependency::<guard, _>(|| async { Ok::<_, HttpError>(()) })
        .into_router()
        .unwrap();
    assert_eq!(send(&router, get_request("/plain")).await.0, StatusCode::OK);
}

#[test]
fn a_cycle_made_by_an_override_is_found() {
    let app = FastApi::new()
        .state(Log::default())
        .depends::<of_app>()
        .add_route::<plain>()
        .override_dependency::<of_app, _>(|Depends(value): Depends<of_app>| async move {
            Ok::<_, HttpError>(value)
        });
    let error = app.into_router().unwrap_err();
    assert!(
        matches!(error.errors(), [RouteError::DependencyCycle { .. }]),
        "{error}"
    );
}

#[tokio::test]
async fn their_parameters_and_errors_are_documented_in_each_route() {
    let log = Log::default();
    let routes = ApiRouter::new()
        .depends::<needs_a>()
        .depends::<guard>()
        .add_route::<c>()
        .add_route::<plain>();
    let app = FastApi::new().state(log).include_router(routes);
    let (_, document) = send(&app.into_router().unwrap(), get_request("/openapi.json")).await;

    let names = |operation: &Value| -> Vec<String> {
        let parameters = operation["parameters"].as_array().unwrap();
        let name = |p: &Value| p["name"].as_str().unwrap().to_owned();
        parameters.iter().map(name).collect()
    };
    let c = &document["paths"]["/c"]["post"];
    assert_eq!(names(c), ["a", "x-token", "b", "c"]);
    let plain = &document["paths"]["/plain"]["get"];
    assert_eq!(names(plain), ["a", "x-token"]);
    for operation in [c, plain] {
        let responses = operation["responses"].as_object().unwrap();
        assert_eq!(responses.keys().collect::<Vec<_>>(), ["200", "401", "422"]);
    }
}

#[test]
fn a_clash_with_the_handler_is_a_startup_error() {
    let routes = ApiRouter::new()
        .prefix("/{id}")
        .depends::<by_text>()
        .get("", |Path(_): Path<u32>| async { "" });
    let error = FastApi::new()
        .include_router(routes)
        .into_router()
        .unwrap_err();
    assert!(
        matches!(error.errors(), [RouteError::InvalidHandler { .. }]),
        "{error}"
    );
}

#[dependency]
async fn by_text(Path(id): Path<String>) -> Result<String, HttpError> {
    Ok(id)
}
