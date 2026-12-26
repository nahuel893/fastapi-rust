//! `State`: values the app shares with its handlers.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use fastapi_rust::{Endpoint, FastApi, Json, Method, Query, RouteError, State};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

#[derive(Clone)]
struct Config {
    name: &'static str,
}

#[derive(Clone)]
struct Limit(u32);

async fn name(State(config): State<Config>) -> &'static str {
    config.name
}

async fn both(State(config): State<Config>, State(limit): State<Limit>) -> String {
    format!("{} {}", config.name, limit.0)
}

async fn get(app: FastApi, path: &str) -> (StatusCode, String) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn missing<T>(path: &str) -> RouteError {
    RouteError::MissingState {
        method: Method::Get,
        path: path.to_owned(),
        type_name: std::any::type_name::<T>(),
    }
}

#[tokio::test]
async fn a_handler_reads_the_state() {
    let app = FastApi::new().state(Config { name: "prod" }).get("/", name);

    assert_eq!(get(app, "/").await, (StatusCode::OK, "prod".to_owned()));
}

#[tokio::test]
async fn state_can_be_added_after_the_route() {
    let app = FastApi::new().get("/", name).state(Config { name: "prod" });

    assert_eq!(get(app, "/").await.1, "prod");
}

#[tokio::test]
async fn a_second_value_of_a_type_replaces_the_first() {
    let app = FastApi::new()
        .state(Config { name: "prod" })
        .state(Config { name: "test" })
        .get("/", name);

    assert_eq!(get(app, "/").await.1, "test");
}

#[tokio::test]
async fn two_types_of_state_live_together() {
    let app = FastApi::new()
        .state(Limit(3))
        .state(Config { name: "prod" })
        .get("/", both);

    assert_eq!(get(app, "/").await.1, "prod 3");
}

#[tokio::test]
async fn every_method_reads_the_state() {
    let app = || {
        FastApi::new()
            .state(Config { name: "prod" })
            .get("/", name)
            .post("/", name)
            .put("/", name)
            .patch("/", name)
            .delete("/", name)
    };

    for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        let request = Request::builder()
            .method(method)
            .uri("/")
            .body(Body::empty())
            .unwrap();
        let response = app().into_router().unwrap().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{method}");
    }
}

#[tokio::test]
async fn state_is_not_documented() {
    async fn with(Query(_): Query<Page>, State(_): State<Config>) -> Json<u32> {
        Json(1)
    }
    async fn without(Query(_): Query<Page>) -> Json<u32> {
        Json(1)
    }
    let documented = async |app: FastApi| -> Value {
        serde_json::from_str(&get(app, "/openapi.json").await.1).unwrap()
    };

    let with = documented(FastApi::new().state(Config { name: "a" }).get("/", with)).await;
    let without = documented(FastApi::new().get("/", without)).await;

    assert_eq!(with, without);
}

#[test]
fn missing_state_is_a_startup_error() {
    let error = FastApi::new().get("/", name).into_router().unwrap_err();

    assert_eq!(error.errors(), [missing::<Config>("/")]);
    assert_eq!(
        error.errors()[0].to_string(),
        format!(
            "GET `/`: needs a `{}`; add it with `FastApi::state`",
            std::any::type_name::<Config>()
        )
    );
}

#[test]
fn every_missing_type_is_reported_once_per_route() {
    async fn twice(_: State<Config>, _: State<Limit>, _: State<Config>) {}
    let error = FastApi::new()
        .get("/twice", twice)
        .get("/both", both)
        .get("/none", || async {})
        .state(Limit(1))
        .get("/name", name)
        .into_router()
        .unwrap_err();

    assert_eq!(
        error.errors(),
        [
            missing::<Config>("/twice"),
            missing::<Config>("/both"),
            missing::<Config>("/name")
        ]
    );
}

#[test]
fn missing_state_is_reported_with_the_other_errors() {
    let error = FastApi::new()
        .get("/", name)
        .get("/{", || async {})
        .into_router()
        .unwrap_err();

    assert_eq!(error.errors().len(), 2, "{error}");
    assert!(matches!(error.errors()[0], RouteError::InvalidPath { .. }));
    assert_eq!(error.errors()[1], missing::<Config>("/"));
}

#[tokio::test]
async fn outside_an_app_state_answers_500() {
    let response = Endpoint::call(name, Request::new(Body::empty())).await;

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

struct Page;

impl fastapi_rust::Params for Page {
    type Values = (u32,);

    fn fields() -> <Self::Values as fastapi_rust::ParamValues>::Fields {
        (fastapi_rust::Field::new("page"),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}
