//! The notes, against a real SQLite database and without one.

#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use database_example::{Config, Db, User, app, current_user, db, open};
use fastapi_rust::HttpError;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

async fn send(
    router: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-token", "secret")
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

async fn start(max_notes: i64) -> (Router, SqlitePool) {
    let pool = open("sqlite::memory:").await.unwrap();
    let router = app(Config { max_notes }).state(pool.clone()).into_router();
    (router.unwrap(), pool)
}

async fn count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notes")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_note_is_saved_and_read_back() {
    let (router, _) = start(10).await;

    let (status, note) = send(&router, "POST", "/notes", Some(json!({"text": "milk"}))).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(note, json!({"id": 1, "text": "milk"}));
    assert_eq!(send(&router, "GET", "/notes", None).await.1, json!([note]));
}

#[tokio::test]
async fn an_error_after_the_insert_leaves_no_note() {
    let (router, pool) = start(1).await;
    send(&router, "POST", "/notes", Some(json!({"text": "one"}))).await;

    let (status, body) = send(&router, "POST", "/notes", Some(json!({"text": "two"}))).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body, json!({"detail": "You already have 1 notes"}));
    assert_eq!(count(&pool).await, 1);
}

#[tokio::test]
async fn a_failed_commit_is_a_500() {
    let (router, pool) = start(10).await;
    // A reference to nothing, checked at the commit and not at the insert.
    for statement in [
        "CREATE TABLE links (note INTEGER REFERENCES notes DEFERRABLE INITIALLY DEFERRED)",
        "CREATE TRIGGER broken AFTER INSERT ON notes BEGIN
             INSERT INTO links VALUES (-1);
         END",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }

    let (status, body) = send(&router, "POST", "/notes", Some(json!({"text": "milk"}))).await;

    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, json!({"detail": "The database failed"}));
    assert_eq!(count(&pool).await, 0);
}

#[tokio::test]
async fn a_wrong_token_is_a_documented_401() {
    let (router, _) = start(10).await;
    let request = Request::get("/notes")
        .header("x-token", "wrong")
        .body(Body::empty())
        .unwrap();

    let response = router.clone().oneshot(request).await.unwrap();
    let (_, document) = send(&router, "GET", "/openapi.json", None).await;
    let operation = &document["paths"]["/notes"]["get"];

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(operation["parameters"][0]["name"], "x-token");
    assert!(operation["responses"]["401"].is_object());
}

#[tokio::test]
async fn a_test_can_do_without_the_database() {
    let router = app(Config { max_notes: 5 })
        .override_dependency::<current_user, _>(|| async { Ok::<_, HttpError>(User { id: 1 }) })
        .override_dependency::<db, _>(|| async { Ok::<_, HttpError>(Db::default()) })
        .into_router()
        .unwrap();

    let answer = send(&router, "GET", "/me", None).await;

    assert_eq!(answer, (StatusCode::OK, json!({"id": 1, "max_notes": 5})));
}
