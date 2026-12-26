//! `Depends`: how dependencies are resolved, what they answer when they
//! fail, and what they document.
//!
//! The dependencies are written by hand, as `#[dependency]` writes them.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]
#![allow(non_camel_case_types)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{Method as HttpMethod, StatusCode};
use fastapi_rust::{
    Dependency, DependencyFn, DependencyResult, Depends, ErrorDetail, FastApi, Field, Header,
    HttpError, Json, Loc, Method, Operation, OperationError, ParamValues, ParameterLocation,
    Params, Path, Query, RouteError, RouteInfo, Schema, State, StatusError, ValidationError,
};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Implements `Dependency` for a type named like the function, as
/// `#[dependency]` does.
macro_rules! dependency {
    ($name:ident -> $output:ty) => {
        struct $name {}

        impl Dependency for $name {
            type Value = <$output as DependencyResult>::Value;

            fn describe(
                route: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                DependencyFn::describe(&$name, route, operation)
            }

            async fn resolve(
                parts: &mut axum::http::request::Parts,
            ) -> Result<Self::Value, axum::response::Response> {
                DependencyFn::call($name, parts).await
            }
        }
    };
}

/// One parameter called `$field`.
macro_rules! param {
    ($name:ident, $field:literal, $ty:ty) => {
        #[allow(dead_code)]
        struct $name($ty);

        impl Params for $name {
            type Values = ($ty,);

            fn fields() -> <Self::Values as ParamValues>::Fields {
                (Field::new($field),)
            }

            fn from_values((value,): Self::Values) -> Self {
                Self(value)
            }
        }
    };
}

param!(Q, "q", u32);
param!(TextQ, "q", String);
param!(Eq, "eq", u32);
param!(Dq, "dq", u32);
param!(H, "h", u32);
param!(Dh, "dh", u32);

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<&'static str>>>);

impl Log {
    fn add(&self, entry: &'static str) {
        self.0.lock().unwrap().push(entry);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

type Outcome<T> = Result<T, HttpError>;

async fn send(router: &Router, method: HttpMethod, uri: &str, body: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("h", "x")
        .header("dh", "x")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, value)
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    send(router, HttpMethod::GET, uri, "").await
}

/// The locations of the errors of a `422`, as `query.q`.
fn locations(body: &Value) -> Vec<String> {
    body["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            let parts = error["loc"].as_array().unwrap().iter();
            let parts: Vec<_> = parts.map(|part| part.as_str().unwrap_or("#")).collect();
            parts.join(".")
        })
        .collect()
}

async fn document(router: &Router) -> Value {
    get(router, "/openapi.json").await.1
}

fn parameters(operation: &Value) -> Vec<String> {
    operation["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|parameter| parameter["name"].as_str().unwrap().to_owned())
        .collect()
}

fn invalid_handler(app: FastApi) -> OperationError {
    let error = app.into_router().unwrap_err();
    let [RouteError::InvalidHandler { error, .. }] = error.errors() else {
        unreachable!("{error}")
    };
    error.clone()
}

// The dependencies of the tests.

async fn db(State(log): State<Log>) -> Outcome<u32> {
    log.add("db");
    Ok(7)
}
dependency!(db -> Outcome<u32>);

async fn user(State(log): State<Log>, Depends(db): Depends<db>) -> Outcome<String> {
    log.add("user");
    Ok(format!("user {db}"))
}
dependency!(user -> Outcome<String>);

async fn q(State(log): State<Log>, Query(Q(q)): Query<Q>) -> Outcome<u32> {
    log.add("q");
    Ok(q)
}
dependency!(q -> Outcome<u32>);

async fn a(State(log): State<Log>, Depends(q): Depends<q>) -> Outcome<u32> {
    log.add("a");
    Ok(q)
}
dependency!(a -> Outcome<u32>);

async fn b(State(log): State<Log>, Depends(q): Depends<q>) -> Outcome<u32> {
    log.add("b");
    Ok(q + 1)
}
dependency!(b -> Outcome<u32>);

async fn auth(State(log): State<Log>) -> Result<u32, StatusError<401>> {
    log.add("auth");
    Err(StatusError::new("no token"))
}
dependency!(auth -> Result<u32, StatusError<401>>);

async fn refused(State(log): State<Log>) -> Result<u32, ValidationError> {
    log.add("refused");
    Err(ValidationError::new(ErrorDetail::new(
        "taken",
        Loc::new().key("query").key("name"),
        "Name taken",
        (),
    )))
}
dependency!(refused -> Result<u32, ValidationError>);

// Values.

#[tokio::test]
async fn a_handler_receives_the_value() {
    let router = FastApi::new()
        .state(Log::default())
        .get("/", |Depends(db): Depends<db>| async move { Json(db) })
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await, (StatusCode::OK, json!(7)));
}

#[tokio::test]
async fn sub_dependencies_run_first() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", |Depends(user): Depends<user>| async move { user })
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await.1, "user 7");
    assert_eq!(log.take(), ["db", "user"]);
}

#[tokio::test]
async fn a_shared_dependency_runs_once() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get(
            "/",
            |x: Depends<a>, y: Depends<b>, z: Depends<q>| async move { Json(vec![x.0, y.0, z.0]) },
        )
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/?q=1").await.1, json!([1, 2, 1]));
    assert_eq!(log.take(), ["q", "a", "b"]);
    assert_eq!(get(&router, "/?q=5").await.1, json!([5, 6, 5]));
}

#[tokio::test]
async fn two_dependencies_of_one_type_run_once_each() {
    async fn other(State(log): State<Log>) -> Outcome<u32> {
        log.add("other");
        Ok(8)
    }
    dependency!(other -> Outcome<u32>);
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", |x: Depends<db>, y: Depends<other>| async move {
            Json(vec![x.0, y.0])
        })
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await.1, json!([7, 8]));
    assert_eq!(log.take(), ["db", "other"]);
}

#[tokio::test]
async fn concurrent_requests_do_not_share_values() {
    async fn next(State(counter): State<Arc<AtomicU32>>) -> Outcome<u32> {
        let value = counter.fetch_add(1, Ordering::SeqCst);
        tokio::task::yield_now().await;
        Ok(value)
    }
    dependency!(next -> Outcome<u32>);
    let router = FastApi::new()
        .state(Arc::new(AtomicU32::new(0)))
        .get("/", |x: Depends<next>, y: Depends<next>| async move {
            Json(vec![x.0, y.0])
        })
        .into_router()
        .unwrap();

    let tasks: Vec<_> = (0..20)
        .map(|_| {
            let router = router.clone();
            tokio::spawn(async move { get(&router, "/").await.1 })
        })
        .collect();
    let mut seen = Vec::new();
    for task in tasks {
        let value = task.await.unwrap();
        assert_eq!(value[0], value[1]);
        seen.push(value[0].as_u64().unwrap());
    }
    seen.sort_unstable();

    assert_eq!(seen, (0..20).collect::<Vec<_>>());
}

#[tokio::test]
async fn sixteen_arguments_are_accepted() {
    type S = State<Log>;
    #[allow(clippy::too_many_arguments)]
    async fn many(
        Depends(db): Depends<db>,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        _: S,
        Query(Q(q)): Query<Q>,
    ) -> Outcome<u32> {
        Ok(db + q)
    }
    dependency!(many -> Outcome<u32>);
    let router = FastApi::new()
        .state(Log::default())
        .get("/", |Depends(n): Depends<many>| async move { Json(n) })
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/?q=3").await.1, 10);
}

// Errors.

#[derive(Deserialize, Schema)]
struct Item {
    a: u32,
}

#[tokio::test]
async fn dependency_errors_come_before_the_handlers() {
    async fn d1(_: Query<Dq>, _: Header<Dh>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(d1 -> Outcome<u32>);
    async fn d2(_: Query<Eq>, _: Depends<d1>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(d2 -> Outcome<u32>);
    async fn handler(
        _: Path<u32>,
        _: Query<Q>,
        _: Header<H>,
        _: Depends<d2>,
        Json(item): Json<Item>,
    ) -> Json<u32> {
        Json(item.a)
    }
    let router = FastApi::new().post("/{p}", handler).into_router().unwrap();

    let (status, body) = send(
        &router,
        HttpMethod::POST,
        "/x?q=x&dq=x&eq=x",
        r#"{"a":"x"}"#,
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // The order FastAPI 0.165 answers for the same app.
    assert_eq!(
        locations(&body),
        [
            "query.dq",
            "header.dh",
            "query.eq",
            "path.p",
            "query.q",
            "header.h",
            "body.a"
        ]
    );
}

#[tokio::test]
async fn a_dependency_in_last_place_is_read_first_too() {
    let router = FastApi::new()
        .state(Log::default())
        .get("/", |_: Query<Eq>, _: Depends<q>| async {})
        .into_router()
        .unwrap();

    let (_, body) = get(&router, "/?q=x&eq=x").await;

    assert_eq!(locations(&body), ["query.q", "query.eq"]);
}

#[tokio::test]
async fn a_dependency_with_a_rejected_argument_does_not_run() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", |_: Depends<a>, _: Depends<db>| async {})
        .into_router()
        .unwrap();

    let (status, body) = get(&router, "/?q=x").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locations(&body), ["query.q"]);
    // The one after it still ran.
    assert_eq!(log.take(), ["db"]);
}

#[tokio::test]
async fn a_returned_error_wins_over_validation_errors() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get(
            "/",
            |_: Depends<q>, _: Depends<auth>, _: Depends<db>| async {},
        )
        .into_router()
        .unwrap();

    let answer = get(&router, "/?q=x").await;

    assert_eq!(
        answer,
        (StatusCode::UNAUTHORIZED, json!({"detail": "no token"}))
    );
    assert_eq!(log.take(), ["auth"]);
}

#[tokio::test]
async fn a_returned_validation_error_ends_the_request() {
    async fn uses(_: Depends<refused>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(uses -> Outcome<u32>);
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", |_: Depends<uses>, _: Depends<db>, _: Query<Q>| async {
        })
        .into_router()
        .unwrap();

    let (status, body) = get(&router, "/?q=x").await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locations(&body), ["query.name"]);
    assert_eq!(log.take(), ["refused"]);
}

#[tokio::test]
async fn a_parameter_read_twice_reports_twice() {
    let router = FastApi::new()
        .state(Log::default())
        .get("/", |_: Query<Q>, _: Depends<q>| async {})
        .into_router()
        .unwrap();

    let (_, body) = get(&router, "/?q=x").await;

    assert_eq!(locations(&body), ["query.q", "query.q"]);
}

#[tokio::test]
async fn a_shared_dependency_with_rejected_arguments_reports_twice() {
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", |_: Depends<a>, _: Depends<b>| async {})
        .into_router()
        .unwrap();

    let (_, body) = get(&router, "/?q=x").await;

    assert_eq!(locations(&body), ["query.q", "query.q"]);
    assert_eq!(log.take(), [""; 0]);
}

#[tokio::test]
async fn outside_an_app_a_dependency_answers_500() {
    let handler = |_: Depends<db>| async {};
    let response = fastapi_rust::Endpoint::call(handler, Request::new(Body::empty())).await;

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

// The document.

#[tokio::test]
async fn parameters_are_listed_at_the_first_use() {
    async fn needs(_: Query<Dq>, _: Depends<q>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(needs -> Outcome<u32>);
    let router = FastApi::new()
        .state(Log::default())
        .get(
            "/",
            |_: Query<Eq>, _: Depends<needs>, _: Header<H>, _: Depends<a>| async {},
        )
        .into_router()
        .unwrap();

    let document = document(&router).await;
    let operation = &document["paths"]["/"]["get"];

    assert_eq!(parameters(operation), ["eq", "dq", "q", "h"]);
    assert!(operation["responses"]["422"].is_object());
}

#[tokio::test]
async fn a_shared_parameter_is_listed_once() {
    let router = FastApi::new()
        .state(Log::default())
        .get("/before", |_: Query<Q>, _: Depends<q>| async {})
        .get("/after", |_: Depends<q>, _: Query<Q>| async {})
        .into_router()
        .unwrap();

    let document = document(&router).await;

    for path in ["/before", "/after"] {
        assert_eq!(parameters(&document["paths"][path]["get"]), ["q"], "{path}");
    }
}

#[tokio::test]
async fn a_typed_error_is_documented_beside_the_answer() {
    let router = FastApi::new()
        .state(Log::default())
        .get("/json", |_: Depends<auth>| async { Json(1_u32) })
        .get("/raw", |_: Depends<auth>| async {
            axum::response::Response::new(Body::empty())
        })
        .get("/same", |_: Depends<auth>| async {
            Err::<Json<u32>, _>(StatusError::<401>::new("no"))
        })
        .get("/validation", |_: Depends<refused>| async {
            axum::response::Response::new(Body::empty())
        })
        .into_router()
        .unwrap();

    let document = document(&router).await;
    let statuses = |path: &str| -> Vec<String> {
        let responses = &document["paths"][path]["get"]["responses"];
        responses.as_object().unwrap().keys().cloned().collect()
    };

    assert_eq!(statuses("/json"), ["200", "401"]);
    assert_eq!(statuses("/raw"), ["200", "401"]);
    assert_eq!(statuses("/same"), ["200", "401"]);
    assert_eq!(statuses("/validation"), ["200", "422"]);
}

#[test]
fn an_error_documented_in_two_ways_is_a_startup_error() {
    #[derive(serde::Serialize, Schema)]
    struct Custom {
        reason: String,
    }
    let app = FastApi::new()
        .state(Log::default())
        .get("/", |_: Depends<auth>| async {
            fastapi_rust::Status::<401, _>(Json(Custom {
                reason: String::new(),
            }))
        });

    assert_eq!(
        invalid_handler(app),
        OperationError::ConflictingResponse { status: 401 }
    );
}

#[test]
fn parameters_that_differ_are_a_startup_error() {
    let app = FastApi::new()
        .state(Log::default())
        .get("/", |_: Query<TextQ>, _: Depends<q>| async {});

    let error = invalid_handler(app);

    assert_eq!(
        error,
        OperationError::ConflictingParameter {
            location: ParameterLocation::Query,
            name: "q".to_owned(),
        }
    );
    assert_eq!(
        error.to_string(),
        "the query parameter `q` is declared in two different ways, by the handler and its dependencies"
    );
}

#[tokio::test]
async fn one_path_is_shared_and_a_different_one_is_an_error() {
    async fn item(Path(id): Path<u32>) -> Outcome<u32> {
        Ok(id * 2)
    }
    dependency!(item -> Outcome<u32>);
    let router = FastApi::new()
        .get(
            "/{id}",
            |Path(id): Path<u32>, Depends(item): Depends<item>| async move { Json(vec![id, item]) },
        )
        .into_router()
        .unwrap();
    assert_eq!(get(&router, "/4").await.1, json!([4, 8]));
    let document = document(&router).await;
    assert_eq!(parameters(&document["paths"]["/{id}"]["get"]), ["id"]);

    let app = FastApi::new().get("/{id}", |_: Path<String>, _: Depends<item>| async {});
    assert_eq!(
        invalid_handler(app),
        OperationError::ConflictingPathParameters
    );
}

#[test]
fn the_same_parameter_twice_in_one_function_is_still_an_error() {
    async fn twice(_: Query<Q>, _: Query<Q>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(twice -> Outcome<u32>);
    async fn item(_: Path<u32>) -> Outcome<u32> {
        Ok(1)
    }
    dependency!(item -> Outcome<u32>);
    let duplicate = OperationError::DuplicateParameter {
        location: ParameterLocation::Query,
        name: "q".to_owned(),
    };

    assert_eq!(
        invalid_handler(FastApi::new().get("/", |_: Depends<twice>| async {})),
        duplicate
    );
    assert_eq!(
        invalid_handler(
            FastApi::new()
                .state(Log::default())
                .get("/", |_: Depends<q>, _: Query<Q>, _: Query<Q>| async {})
        ),
        duplicate
    );
    assert_eq!(
        invalid_handler(FastApi::new().get(
            "/{id}",
            |_: Depends<item>, _: Path<u32>, _: Path<u32>| async {}
        )),
        OperationError::DuplicatePathExtractor
    );
}

// Wiring.

#[test]
fn state_missing_in_a_sub_dependency_is_reported() {
    let error = FastApi::new()
        .get("/", |_: Depends<user>, _: Depends<a>| async {})
        .into_router()
        .unwrap_err();

    assert_eq!(
        error.errors(),
        [RouteError::MissingState {
            method: Method::Get,
            path: "/".to_owned(),
            type_name: std::any::type_name::<Log>(),
        }]
    );
}
