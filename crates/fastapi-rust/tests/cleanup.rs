//! `Cleanup`: what runs once the answer is ready, before it is sent.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]
#![allow(non_camel_case_types)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    Cleanup, Dependency, DependencyFn, DependencyResult, Depends, FastApi, HttpError, Json,
    Operation, OperationError, Path, RouteInfo, State, Status, StatusError, Undocumented,
};
use http_body_util::BodyExt;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;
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
            ) -> Result<Self::Value, Response> {
                DependencyFn::call($name, parts).await
            }
        }
    };
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn add(&self, entry: impl Into<String>) {
        self.0.lock().unwrap().push(entry.into());
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }

    /// Waits until `count` entries are there and takes them.
    async fn wait(&self, count: usize) -> Vec<String> {
        for _ in 0..400 {
            if self.0.lock().unwrap().len() >= count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.take()
    }
}

fn unavailable() -> HttpError {
    HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "commit failed")
}

/// Adds a cleanup that logs `name` and its outcome and gives `result`.
fn log_cleanup(cleanup: &Cleanup, log: &Log, name: &'static str, result: Result<(), HttpError>) {
    let log = log.clone();
    cleanup.add(move |outcome| async move {
        log.add(format!("{name} {outcome:?}"));
        result
    });
}

async fn db(State(log): State<Log>, cleanup: Cleanup) -> Result<u32, HttpError> {
    log_cleanup(&cleanup, &log, "db", Ok(()));
    Ok(7)
}
dependency!(db -> Result<u32, HttpError>);

async fn user(State(log): State<Log>, _: Depends<db>, cleanup: Cleanup) -> Result<u32, HttpError> {
    log_cleanup(&cleanup, &log, "user", Ok(()));
    Ok(1)
}
dependency!(user -> Result<u32, HttpError>);

fn app(log: &Log) -> FastApi {
    FastApi::new().state(log.clone())
}

async fn send(router: &Router, method: &str, uri: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn cleanups_run_in_reverse_order_before_the_answer() {
    let log = Log::default();
    let router = app(&log)
        .get("/", |State(log): State<Log>, _: Depends<user>| async move {
            log.add("handler");
            "ok"
        })
        .into_router()
        .unwrap();

    assert_eq!(
        send(&router, "GET", "/").await,
        (StatusCode::OK, "ok".to_owned())
    );
    // No waiting: they ran before the answer arrived.
    assert_eq!(log.take(), ["handler", "user Success", "db Success"]);
}

#[tokio::test]
async fn returning_is_a_success_and_raising_a_failure() {
    #[derive(Clone, Copy, PartialEq)]
    struct Unserializable;
    impl serde::Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("no"))
        }
    }
    impl fastapi_rust::Schema for Unserializable {
        fn schema() -> fastapi_rust::JsonSchema {
            u32::schema()
        }
    }
    async fn raise(Path(code): Path<u16>, _: Depends<db>) -> Result<(), HttpError> {
        Err(HttpError::new(StatusCode::from_u16(code).unwrap(), "no"))
    }
    async fn give(Path(code): Path<u16>, _: Depends<db>) -> Response {
        StatusCode::from_u16(code).unwrap().into_response()
    }
    async fn give_ok(Path(code): Path<u16>, _: Depends<db>) -> Result<Response, HttpError> {
        Ok(StatusCode::from_u16(code).unwrap().into_response())
    }
    async fn undocumented(Path(code): Path<u16>, _: Depends<db>) -> Undocumented<Response> {
        Undocumented(StatusCode::from_u16(code).unwrap().into_response())
    }
    let log = Log::default();
    let router = app(&log)
        .get("/give/{code}", give)
        .get("/ok/{code}", give_ok)
        .get("/raise/{code}", raise)
        .get("/undocumented/{code}", undocumented)
        .get("/typed", |_: Depends<db>| async {
            Err::<(), _>(StatusError::<404>::new("no"))
        })
        .get("/alone", |_: Depends<db>| async {
            StatusError::<404>::new("no")
        })
        .get("/status", |_: Depends<db>| async {
            Status::<202, _>(StatusError::<404>::new("no"))
        })
        .get("/json", |_: Depends<db>| async { Json(Unserializable) })
        .into_router()
        .unwrap();

    for (path, status, outcome) in [
        ("/give/200", 200, "db Success"),
        ("/give/302", 302, "db Success"),
        ("/give/404", 404, "db Success"),
        ("/ok/404", 404, "db Success"),
        ("/raise/307", 307, "db Failure"),
        ("/raise/404", 404, "db Failure"),
        ("/raise/500", 500, "db Failure"),
        ("/undocumented/200", 200, "db Success"),
        ("/undocumented/404", 404, "db Failure"),
        ("/typed", 404, "db Failure"),
        ("/alone", 404, "db Failure"),
        ("/status", 202, "db Failure"),
        ("/json", 500, "db Failure"),
        // The dependency ran, then the handler's own argument was rejected.
        ("/give/x", 422, "db Failure"),
    ] {
        let (answered, _) = send(&router, "GET", path).await;
        assert_eq!(answered.as_u16(), status, "{path}");
        assert_eq!(log.take(), [outcome], "{path}");
    }
}

#[tokio::test]
async fn a_dependency_that_fails_after_adding_its_cleanup_gets_failure() {
    async fn fails(State(log): State<Log>, cleanup: Cleanup) -> Result<u32, StatusError<401>> {
        log_cleanup(&cleanup, &log, "fails", Ok(()));
        Err(StatusError::new("no"))
    }
    dependency!(fails -> Result<u32, StatusError<401>>);
    let log = Log::default();
    let router = app(&log)
        .get("/", |_: Depends<db>, _: Depends<fails>| async {})
        .into_router()
        .unwrap();

    assert_eq!(send(&router, "GET", "/").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(log.take(), ["fails Failure", "db Failure"]);
}

/// A handler that adds three cleanups; the last added, the first to run,
/// gives `result`.
fn failing(log: &Log, answer: Result<&'static str, HttpError>) -> Router {
    let handler = move |State(log): State<Log>, cleanup: Cleanup| {
        let answer = answer.clone();
        async move {
            log_cleanup(&cleanup, &log, "third", Ok(()));
            log_cleanup(
                &cleanup,
                &log,
                "second",
                Err(HttpError::new(StatusCode::BAD_GATEWAY, "later")),
            );
            log_cleanup(&cleanup, &log, "first", Err(unavailable()));
            answer
        }
    };
    app(log).get("/", handler).into_router().unwrap()
}

#[tokio::test]
async fn the_first_cleanup_error_is_answered_and_the_rest_see_failure() {
    let log = Log::default();
    let router = failing(&log, Ok("ok"));

    let (status, body) = send(&router, "GET", "/").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, r#"{"detail":"commit failed"}"#);
    assert_eq!(
        log.take(),
        ["first Success", "second Failure", "third Failure"]
    );
}

#[tokio::test]
async fn a_failed_cleanup_keeps_an_error_answer() {
    let log = Log::default();
    let router = failing(&log, Err(HttpError::new(StatusCode::NOT_FOUND, "no")));

    let (status, body) = send(&router, "GET", "/").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, r#"{"detail":"no"}"#);
    assert_eq!(
        log.take(),
        ["first Failure", "second Failure", "third Failure"]
    );
}

#[tokio::test]
async fn a_panic_in_a_cleanup_is_a_500_and_the_rest_run() {
    async fn handler(State(log): State<Log>, cleanup: Cleanup, Path(when): Path<String>) {
        log_cleanup(&cleanup, &log, "last", Ok(()));
        if when == "call" {
            cleanup.add(|_| -> std::future::Ready<Result<(), HttpError>> { panic!("at once") });
        } else {
            cleanup.add(|_| async {
                tokio::task::yield_now().await;
                panic!("later");
                #[allow(unreachable_code)]
                Ok::<_, HttpError>(())
            });
        }
    }
    let log = Log::default();
    let router = app(&log).get("/{when}", handler).into_router().unwrap();

    for path in ["/call", "/poll"] {
        let (status, _) = send(&router, "GET", path).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert_eq!(log.take(), ["last Failure"], "{path}");
    }
}

#[tokio::test]
async fn a_cleanup_error_can_be_any_response() {
    let router = FastApi::new()
        .get("/", |cleanup: Cleanup| async move {
            cleanup.add(|_| async { Err::<(), _>(StatusCode::IM_A_TEAPOT) });
        })
        .into_router()
        .unwrap();

    assert_eq!(send(&router, "GET", "/").await.0, StatusCode::IM_A_TEAPOT);
}

/// Starts a request and drops it after 20 ms, as `hyper` does when the
/// client leaves.
async fn leave(router: &Router) {
    let request = Request::builder().uri("/").body(Body::empty()).unwrap();
    let answer =
        tokio::time::timeout(Duration::from_millis(20), router.clone().oneshot(request)).await;
    assert!(answer.is_err(), "answered before the client left");
}

#[tokio::test]
async fn a_client_that_leaves_during_the_handler_gives_failure() {
    let log = Log::default();
    let router = app(&log)
        .get("/", |_: Depends<user>| {
            std::future::pending::<&'static str>()
        })
        .into_router()
        .unwrap();

    leave(&router).await;

    assert_eq!(log.wait(2).await, ["user Failure", "db Failure"]);
}

#[tokio::test]
async fn a_client_that_leaves_during_a_dependency_gives_failure() {
    async fn stuck(_: Depends<db>) -> Result<u32, HttpError> {
        std::future::pending().await
    }
    dependency!(stuck -> Result<u32, HttpError>);
    let log = Log::default();
    let router = app(&log)
        .get("/", |_: Depends<stuck>| async {})
        .into_router()
        .unwrap();

    leave(&router).await;

    assert_eq!(log.wait(1).await, ["db Failure"]);
}

#[tokio::test]
async fn a_client_that_leaves_during_a_cleanup_lets_it_finish() {
    let log = Log::default();
    let router = app(&log)
        .get(
            "/",
            |State(log): State<Log>, _: Depends<db>, cleanup: Cleanup| async move {
                cleanup.add(move |outcome| async move {
                    log.add("commit starts");
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    log.add(format!("commit ends {outcome:?}"));
                    Ok::<_, HttpError>(())
                });
            },
        )
        .into_router()
        .unwrap();

    leave(&router).await;

    assert_eq!(
        log.wait(3).await,
        ["commit starts", "commit ends Success", "db Success"]
    );
}

#[tokio::test]
async fn a_closed_connection_gives_failure() {
    let log = Log::default();
    let started = Arc::new(Notify::new());
    let router = app(&log)
        .state(started.clone())
        .get(
            "/",
            |State(started): State<Arc<Notify>>, _: Depends<db>| async move {
                started.notify_one();
                std::future::pending::<&'static str>().await
            },
        )
        .into_router()
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    started.notified().await;
    assert_eq!(log.take(), [""; 0]);
    drop(client);

    assert_eq!(log.wait(1).await, ["db Failure"]);
    server.abort();
}

#[tokio::test]
async fn a_panic_in_the_handler_gives_failure() {
    async fn handler(_: Depends<db>) {
        panic!("in the handler");
    }
    let log = Log::default();
    let router = app(&log).get("/", handler).into_router().unwrap();

    let task = tokio::spawn(async move { send(&router, "GET", "/").await });

    assert!(task.await.unwrap_err().is_panic());
    assert_eq!(log.wait(1).await, ["db Failure"]);
}

#[tokio::test]
async fn a_late_cleanup_runs_at_once_with_failure() {
    let kept: Arc<Mutex<Option<Cleanup>>> = Arc::default();
    let log = Log::default();
    let router = app(&log)
        .state(kept.clone())
        .get(
            "/",
            |State(kept): State<Arc<Mutex<Option<Cleanup>>>>, cleanup: Cleanup| async move {
                *kept.lock().unwrap() = Some(cleanup);
            },
        )
        .into_router()
        .unwrap();
    send(&router, "GET", "/").await;
    let cleanup = kept.lock().unwrap().take().unwrap();

    log_cleanup(&cleanup, &log, "late", Ok(()));

    assert_eq!(log.wait(1).await, ["late Failure"]);
}

#[tokio::test]
async fn cached_values_are_dropped_before_the_cleanups() {
    async fn shared(cleanup: Cleanup, State(log): State<Log>) -> Result<Arc<u32>, HttpError> {
        let value = Arc::new(1);
        let weak = Arc::downgrade(&value);
        cleanup.add(move |_| async move {
            log.add(format!("users {}", weak.strong_count()));
            Ok::<_, HttpError>(())
        });
        Ok(value)
    }
    dependency!(shared -> Result<Arc<u32>, HttpError>);
    let log = Log::default();
    let router = app(&log)
        .get("/", |_: Depends<shared>| async {})
        .into_router()
        .unwrap();

    send(&router, "GET", "/").await;

    assert_eq!(log.take(), ["users 0"]);
}

#[tokio::test]
async fn head_requests_and_nested_routers_clean_up() {
    let log = Log::default();
    let inner = app(&log)
        .get("/", |_: Depends<db>| async { "ok" })
        .into_router()
        .unwrap();
    let router = Router::new().nest("/api", inner);

    for method in ["GET", "HEAD"] {
        assert_eq!(send(&router, method, "/api").await.0, StatusCode::OK);
        assert_eq!(log.take(), ["db Success"], "{method}");
    }
}

#[tokio::test]
async fn concurrent_requests_do_not_share_cleanups() {
    async fn handler(
        Path(n): Path<u32>,
        State(log): State<Log>,
        cleanup: Cleanup,
    ) -> Result<(), HttpError> {
        cleanup.add(move |outcome| async move {
            log.add(format!("{n} {outcome:?}"));
            Ok::<_, HttpError>(())
        });
        tokio::task::yield_now().await;
        if n % 2 == 0 {
            Ok(())
        } else {
            Err(unavailable())
        }
    }
    let log = Log::default();
    let router = app(&log).get("/{n}", handler).into_router().unwrap();

    let tasks: Vec<_> = (0..20)
        .map(|n| {
            let router = router.clone();
            tokio::spawn(async move { send(&router, "GET", &format!("/{n}")).await })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }

    let mut entries = log.take();
    entries.sort();
    let mut expected: Vec<_> = (0..20)
        .map(|n| format!("{n} {}", if n % 2 == 0 { "Success" } else { "Failure" }))
        .collect();
    expected.sort();
    assert_eq!(entries, expected);
}

#[tokio::test]
async fn a_cleanup_is_not_documented() {
    let router = FastApi::new()
        .get("/", |_: Cleanup| async {})
        .into_router()
        .unwrap();

    let (_, document) = send(&router, "GET", "/openapi.json").await;
    let document: serde_json::Value = serde_json::from_str(&document).unwrap();

    assert_eq!(
        document["paths"]["/"]["get"],
        serde_json::json!({"responses": {"200": {"description": "Successful Response"}}})
    );
}

#[tokio::test]
async fn a_cleanup_error_that_answers_a_success_is_a_500() {
    fn router<E: IntoResponse + Send + 'static>(error: fn() -> E) -> Router {
        let handler = move |cleanup: Cleanup| async move {
            cleanup.add(move |_| async move { Err::<(), _>(error()) });
            "saved"
        };
        FastApi::new().get("/", handler).into_router().unwrap()
    }
    // The framework's own `500`, with nothing of what failed.
    let expected = (StatusCode::INTERNAL_SERVER_ERROR, String::new());

    // `axum` answers `200` to all of these, and `307` to the last.
    let routers = [
        router(|| "commit failed"),
        router(|| "commit failed".to_owned()),
        router(|| ()),
        router(|| StatusCode::TEMPORARY_REDIRECT),
    ];

    for router in routers {
        assert_eq!(send(&router, "GET", "/").await, expected);
    }
}
