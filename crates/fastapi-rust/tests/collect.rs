//! One `422` for every argument that fails validation, through the public
//! API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]
// `axum`'s extractor traits are async; these extractors need no `.await`.
#![allow(clippy::unused_async_trait_impl)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    ErrorDetail, FastApi, Field, Header, Json, Loc, Operation, OperationError, OperationInput,
    ParamValues, Params, Path, Query, RouteInfo, ValidationError,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `request` to the app in-process and returns the status and body.
async fn send(app: FastApi, request: Request) -> (StatusCode, String) {
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// `POST uri` with a JSON `body` and an `x-limit` header.
fn post(uri: &str, limit: &str, body: &str) -> Request {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("x-limit", limit)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// The `loc` of every detail of a `422` body, in order.
fn locs(body: &str) -> Vec<Value> {
    let body: Value = serde_json::from_str(body).unwrap();
    body["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|detail| detail["loc"].clone())
        .collect()
}

/// A required integer read from the field named `NAME`.
struct Limit<const HEADER: bool>(u32);

impl<const HEADER: bool> Params for Limit<HEADER> {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new(if HEADER { "x-limit" } else { "limit" }),)
    }

    fn from_values((limit,): Self::Values) -> Self {
        Self(limit)
    }
}

async fn update(
    Path(id): Path<u32>,
    Query(page): Query<Limit<false>>,
    Header(limit): Header<Limit<true>>,
    Json(count): Json<u32>,
) -> Json<Value> {
    Json(json!([id, page.0, limit.0, count]))
}

fn app() -> FastApi {
    FastApi::new().post("/items/{id}", update)
}

#[tokio::test]
async fn valid_arguments_reach_the_handler() {
    let (status, body) = send(app(), post("/items/7?limit=2", "3", "4")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "[7,2,3,4]");
}

#[tokio::test]
async fn every_argument_that_fails_is_reported_in_one_422_in_argument_order() {
    let (status, body) = send(app(), post("/items/abc?limit=x", "y", "\"z\"")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        locs(&body),
        [
            json!(["path", "id"]),
            json!(["query", "limit"]),
            json!(["header", "x-limit"]),
            json!(["body"]),
        ]
    );
}

#[tokio::test]
async fn arguments_that_are_valid_add_nothing_to_the_report() {
    let (status, body) = send(app(), post("/items/7?limit=x", "3", "\"z\"")).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locs(&body), [json!(["query", "limit"]), json!(["body"])]);
}

#[tokio::test]
async fn the_merged_report_is_the_report_of_each_argument_alone_joined() {
    let (_, path) = send(app(), post("/items/abc?limit=2", "3", "4")).await;
    let (_, query) = send(app(), post("/items/7", "3", "4")).await;
    let (_, both) = send(app(), post("/items/abc", "3", "4")).await;

    let detail = |body: &str| -> Vec<Value> {
        let body: Value = serde_json::from_str(body).unwrap();
        body["detail"].as_array().unwrap().clone()
    };
    let mut joined = detail(&path);
    joined.extend(detail(&query));
    assert_eq!(detail(&both), joined);
    assert_eq!(joined.len(), 2);
}

#[tokio::test]
async fn a_rejection_that_is_not_a_validation_error_is_the_answer() {
    // No `Content-Type`: the body is refused with `415`, whatever the path
    // and the query hold.
    let request = Request::builder()
        .method("POST")
        .uri("/items/abc?limit=x")
        .header("x-limit", "3")
        .body(Body::from("4"))
        .unwrap();

    let (status, body) = send(app(), request).await;

    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(
        body,
        r#"{"detail":"Expected request with `Content-Type: application/json`"}"#
    );
}

/// Counts how many times it runs, then answers as `STATUS` says: `200` lets
/// the request through, `422` is a validation error at `["header", "x-key"]`,
/// `400` is that same error's response with another status, anything else an
/// empty response with that status.
#[derive(Clone)]
struct Probe<const STATUS: u16>;

static RUNS: AtomicUsize = AtomicUsize::new(0);

fn key_error() -> ValidationError {
    ValidationError::new(ErrorDetail::new(
        "missing",
        Loc::new().key("header").key("x-key"),
        "Field required",
        (),
    ))
}

impl<const STATUS: u16> OperationInput for Probe<STATUS> {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}

impl<S: Send + Sync, const STATUS: u16> FromRequestParts<S> for Probe<STATUS> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        if let Some(runs) = parts.extensions.get::<Arc<AtomicUsize>>() {
            runs.fetch_add(1, Ordering::SeqCst);
        } else {
            RUNS.fetch_add(1, Ordering::SeqCst);
        }
        match STATUS {
            200 => Ok(Self),
            422 => Err(key_error().into_response()),
            400 => {
                let mut response = key_error().into_response();
                *response.status_mut() = StatusCode::BAD_REQUEST;
                Err(response)
            }
            other => Err(StatusCode::from_u16(other).unwrap().into_response()),
        }
    }
}

/// `GET /?limit=x` carrying a counter the probes after the first one bump.
fn counted(runs: &Arc<AtomicUsize>) -> Request {
    let mut request = Request::builder()
        .uri("/?limit=x")
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(Arc::clone(runs));
    request
}

#[tokio::test]
async fn the_first_other_rejection_stops_the_arguments_after_it() {
    let app = FastApi::new().get(
        "/",
        |_: Query<Limit<false>>, _: Probe<401>, _: Probe<200>| async { "" },
    );
    let runs = Arc::new(AtomicUsize::new(0));

    let (status, body) = send(app, counted(&runs)).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, "");
    // Only `Probe<401>` ran.
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_arguments_after_a_validation_error_still_run() {
    let app = FastApi::new().get(
        "/",
        |_: Query<Limit<false>>, _: Probe<200>, _: Probe<200>| async { "" },
    );
    let runs = Arc::new(AtomicUsize::new(0));

    let (status, body) = send(app, counted(&runs)).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locs(&body), [json!(["query", "limit"])]);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_validation_error_of_an_extractor_of_the_user_joins_the_report() {
    let app = FastApi::new().get("/", |_: Probe<422>, _: Query<Limit<false>>| async { "" });
    let runs = Arc::new(AtomicUsize::new(0));

    let (status, body) = send(app, counted(&runs)).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        locs(&body),
        [json!(["header", "x-key"]), json!(["query", "limit"])]
    );
}

#[tokio::test]
async fn a_validation_response_with_another_status_is_not_merged() {
    let app = FastApi::new().get("/", |_: Query<Limit<false>>, _: Probe<400>| async { "" });
    let runs = Arc::new(AtomicUsize::new(0));

    let (status, body) = send(app, counted(&runs)).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(locs(&body), [json!(["header", "x-key"])]);
}

#[tokio::test]
async fn one_validation_error_alone_is_answered_as_the_extractor_answers_it() {
    /// Adds a header of its own to its `422`.
    struct Tagged;

    impl OperationInput for Tagged {
        fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
            Ok(())
        }
    }

    impl<S: Send + Sync> FromRequestParts<S> for Tagged {
        type Rejection = Response;

        async fn from_request_parts(_: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
            Err(([("x-tagged", "yes")], key_error()).into_response())
        }
    }

    let router = FastApi::new()
        .get("/", |_: Tagged, _: Query<Limit<false>>| async { "" })
        .into_router()
        .unwrap();
    let alone = Request::builder()
        .uri("/?limit=1")
        .body(Body::empty())
        .unwrap();
    let both = Request::builder().uri("/").body(Body::empty()).unwrap();

    let alone = router.clone().oneshot(alone).await.unwrap();
    let both = router.oneshot(both).await.unwrap();

    assert_eq!(alone.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(alone.headers()["x-tagged"], "yes");
    // Merged: a new response, built from the two errors.
    assert_eq!(both.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!both.headers().contains_key("x-tagged"));
}

#[test]
fn the_response_of_a_validation_error_carries_the_error() {
    let response = key_error().into_response();

    assert_eq!(
        response.extensions().get::<ValidationError>(),
        Some(&key_error())
    );
}

#[tokio::test]
async fn a_handler_that_returns_a_validation_error_is_answered_as_before() {
    let app = FastApi::new().get("/", || async { key_error() });
    let request = Request::builder().uri("/").body(Body::empty()).unwrap();

    let (status, body) = send(app, request).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(locs(&body), [json!(["header", "x-key"])]);
}

#[tokio::test]
async fn a_handler_without_arguments_does_not_hold_the_request_while_it_runs() {
    /// Tells when it is dropped.
    #[derive(Clone)]
    struct Tracker(Arc<AtomicUsize>);

    impl Drop for Tracker {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let drops = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&drops);
    let app = FastApi::new().get("/", move || async move {
        // The request, and the tracker in its extensions, are gone.
        seen.load(Ordering::SeqCst).to_string()
    });
    let mut request = Request::builder().uri("/").body(Body::empty()).unwrap();
    request.extensions_mut().insert(Tracker(Arc::clone(&drops)));

    let (status, body) = send(app, request).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "1");
}
