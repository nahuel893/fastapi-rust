//! `override_dependency`: other functions in place of the dependencies of an
//! app, and the check of what the routes need.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]
#![allow(non_camel_case_types)]

use std::any::type_name;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use fastapi_rust::{
    Cleanup, Dependency, DependencyFn, DependencyResult, Depends, FastApi, Field, HttpError, Json,
    Method, Operation, OperationError, ParamValues, Params, Path, Query, RouteError, RouteInfo,
    State,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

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

/// A pool no test has.
#[derive(Clone)]
struct Pool;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<&'static str>>>);

type Outcome<T> = Result<T, HttpError>;

async fn db(_: State<Pool>) -> Outcome<u32> {
    Ok(7)
}
dependency!(db -> Outcome<u32>);

async fn user(Depends(db): Depends<db>) -> Outcome<u32> {
    Ok(db + 1)
}
dependency!(user -> Outcome<u32>);

struct Q(u32);

impl Params for Q {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("q"),)
    }

    fn from_values((q,): Self::Values) -> Self {
        Self(q)
    }
}

async fn both(Depends(user): Depends<user>, Depends(db): Depends<db>) -> Json<Vec<u32>> {
    Json(vec![user, db])
}

fn ok<T>(value: T) -> std::future::Ready<Outcome<T>> {
    std::future::ready(Ok(value))
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

fn errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

fn missing<T>(path: &str) -> RouteError {
    RouteError::MissingState {
        method: Method::Get,
        path: path.to_owned(),
        type_name: type_name::<T>(),
    }
}

fn cycle(dependencies: Vec<&'static str>) -> RouteError {
    RouteError::DependencyCycle {
        method: Method::Get,
        path: "/".to_owned(),
        dependencies,
    }
}

#[tokio::test]
async fn a_closure_replaces_a_dependency_everywhere_without_its_state() {
    let router = FastApi::new()
        .get("/", both)
        .override_dependency::<db, _>(|| ok(10))
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await, (StatusCode::OK, json!([11, 10])));
}

#[tokio::test]
async fn it_can_be_added_before_the_routes_and_the_last_one_wins() {
    let router = FastApi::new()
        .override_dependency::<db, _>(|| ok(10))
        .override_dependency::<db, _>(|| ok(20))
        .get("/", both)
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await.1, json!([21, 20]));
}

#[tokio::test]
async fn a_replacement_reads_its_own_arguments_and_runs_once() {
    async fn fake(State(log): State<Log>, Query(Q(q)): Query<Q>, cleanup: Cleanup) -> Outcome<u32> {
        log.0.lock().unwrap().push("fake");
        cleanup.add(move |_| async move {
            log.0.lock().unwrap().push("cleanup");
            Ok::<_, HttpError>(())
        });
        Ok(q)
    }
    let log = Log::default();
    let router = FastApi::new()
        .state(log.clone())
        .get("/", both)
        .override_dependency::<db, _>(fake)
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/?q=3").await.1, json!([4, 3]));
    assert_eq!(*log.0.lock().unwrap(), ["fake", "cleanup"]);
    let (status, body) = get(&router, "/?q=x").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["detail"][0]["loc"], json!(["query", "q"]));
}

#[tokio::test]
async fn a_replacement_can_use_other_dependencies() {
    async fn fake(Depends(db): Depends<db>) -> Outcome<u32> {
        Ok(db * 100)
    }
    let router = FastApi::new()
        .state(Pool)
        .get("/", both)
        .override_dependency::<user, _>(fake)
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await.1, json!([700, 7]));
}

#[tokio::test]
async fn the_error_of_a_replacement_is_the_answer() {
    let router = FastApi::new()
        .get("/", both)
        .override_dependency::<user, _>(|| async {
            Err(HttpError::new(StatusCode::UNAUTHORIZED, "no"))
        })
        .state(Pool)
        .into_router()
        .unwrap();

    assert_eq!(
        get(&router, "/").await,
        (StatusCode::UNAUTHORIZED, json!({"detail": "no"}))
    );
}

#[tokio::test]
async fn the_document_does_not_change() {
    async fn fake(_: Query<Q>) -> Outcome<u32> {
        Ok(1)
    }
    let app = || FastApi::new().state(Pool).get("/", both);
    let plain = app().into_router().unwrap();
    let overridden = app()
        .override_dependency::<db, _>(fake)
        .into_router()
        .unwrap();

    assert_eq!(
        get(&plain, "/openapi.json").await,
        get(&overridden, "/openapi.json").await
    );
}

#[test]
fn state_that_something_else_uses_is_still_needed() {
    let app = FastApi::new()
        .get("/user", |_: Depends<user>| async {})
        .get("/both", both)
        .get("/pool", |_: State<Pool>, _: Depends<user>| async {})
        .override_dependency::<user, _>(|| ok(1));

    assert_eq!(
        errors(app),
        [missing::<Pool>("/both"), missing::<Pool>("/pool")]
    );
}

#[test]
fn the_state_of_a_replacement_is_needed() {
    let app = FastApi::new()
        .get("/", both)
        .override_dependency::<db, _>(|_: State<Log>| ok(1));

    assert_eq!(errors(app), [missing::<Log>("/")]);
}

#[test]
fn a_replacement_that_asks_for_what_it_replaces_is_a_cycle() {
    let app = FastApi::new()
        .state(Pool)
        .get("/", both)
        .override_dependency::<db, _>(|Depends(db): Depends<db>| ok(db));

    let errors = errors(app);

    assert_eq!(errors, [cycle(vec![type_name::<db>()])]);
    let name = type_name::<db>();
    assert_eq!(
        errors[0].to_string(),
        format!("GET `/`: these dependencies need each other: `{name}` -> `{name}`")
    );
}

#[test]
fn a_longer_cycle_names_its_dependencies_in_order() {
    let app = FastApi::new()
        .state(Pool)
        .get("/", |_: Depends<user>| async {})
        .get("/other", |_: State<Pool>| async {})
        .override_dependency::<db, _>(|Depends(user): Depends<user>| ok(user));

    assert_eq!(
        errors(app),
        [cycle(vec![type_name::<user>(), type_name::<db>()])]
    );
}

#[test]
fn two_replacements_can_close_a_cycle() {
    let app = FastApi::new()
        .get("/", |_: Depends<db>| async {})
        .override_dependency::<db, _>(|Depends(user): Depends<user>| ok(user))
        .override_dependency::<user, _>(|Depends(db): Depends<db>| ok(db));

    assert_eq!(
        errors(app),
        [cycle(vec![type_name::<db>(), type_name::<user>()])]
    );
}

#[test]
fn a_replacement_with_the_wrong_path_is_a_startup_error() {
    let app = FastApi::new()
        .get("/{id}", |_: Depends<db>, _: Path<u32>| async {})
        .get("/plain", |_: State<Log>| async {})
        .override_dependency::<db, _>(|_: Path<(u32, u32)>| ok(1))
        .state(Log::default());

    assert_eq!(
        errors(app),
        [RouteError::InvalidHandler {
            method: Method::Get,
            path: "/{id}".to_owned(),
            error: OperationError::PathParameterCount {
                declared: 2,
                template: 1,
            },
        }]
    );
}

#[tokio::test]
async fn an_unused_override_is_ignored() {
    let router = FastApi::new()
        .get("/", || async { Json(1_u32) })
        .override_dependency::<db, _>(|_: State<Pool>| ok(1))
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/").await.1, 1);
}

async fn simple() -> Outcome<u32> {
    Ok(1)
}
dependency!(simple -> Outcome<u32>);

async fn pathy(Path((a, b)): Path<(u32, u32)>) -> Outcome<u32> {
    Ok(a + b)
}
dependency!(pathy -> Outcome<u32>);

async fn use_simple(Depends(simple): Depends<simple>) -> Json<u32> {
    Json(simple)
}

#[tokio::test]
async fn what_a_replaced_dependency_reads_is_not_checked() {
    let router = FastApi::new()
        .get("/{id}", use_simple)
        .override_dependency::<simple, _>(|Depends(pathy): Depends<pathy>| ok(pathy))
        .override_dependency::<pathy, _>(|| ok(5))
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/1").await, (StatusCode::OK, json!(5)));
}

#[test]
fn what_a_replacement_reaches_is_checked() {
    let app = FastApi::new()
        .get("/{id}", use_simple)
        .override_dependency::<simple, _>(|Depends(pathy): Depends<pathy>| ok(pathy));

    let error = OperationError::PathParameterCount {
        declared: 2,
        template: 1,
    };
    let expected = RouteError::InvalidHandler {
        method: Method::Get,
        path: "/{id}".to_owned(),
        error,
    };
    assert_eq!(errors(app), [expected]);
}

/// Documents the `401` in its own way.
struct Refused;

impl axum::response::IntoResponse for Refused {
    fn into_response(self) -> axum::response::Response {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

impl fastapi_rust::OperationOutput for Refused {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_response(401, fastapi_rust::ResponseDoc::empty())
    }
}

async fn token() -> Result<u32, fastapi_rust::StatusError<401>> {
    Ok(3)
}
dependency!(token -> Result<u32, fastapi_rust::StatusError<401>>);

async fn text_q(Query(q): Query<TextQ>) -> Outcome<u32> {
    Ok(u32::try_from(q.0.len()).unwrap())
}
dependency!(text_q -> Outcome<u32>);

struct TextQ(String);

impl Params for TextQ {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("q"),)
    }

    fn from_values((q,): Self::Values) -> Self {
        Self(q)
    }
}

#[tokio::test]
async fn a_replacement_is_not_documented_so_its_document_cannot_clash() {
    let router = FastApi::new()
        .get("/", use_simple)
        .override_dependency::<simple, _>(
            |Depends(token): Depends<token>,
             Depends(text): Depends<text_q>,
             Query(Q(q)): Query<Q>| async move {
                if q == 0 {
                    Err(Refused)
                } else {
                    Ok(token + text + q)
                }
            },
        )
        .into_router()
        .unwrap();

    assert_eq!(get(&router, "/?q=10").await, (StatusCode::OK, json!(15)));
}
