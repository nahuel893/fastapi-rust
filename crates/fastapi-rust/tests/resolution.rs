//! The theorems of `proofs/FastapiRustProofs/Dependencies.lean` and
//! `Cleanup.lean`, as properties of the real code: random graphs of four
//! dependencies, and random lists of cleanups.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]
// `axum`'s extractor traits are async; these need no `.await`.
#![allow(clippy::unused_async_trait_impl)]

use std::future::{Ready, ready};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{FromRequestParts, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    Cleanup, Dependency, Depends, ErrorDetail, FastApi, HttpError, Loc, Operation, OperationError,
    OperationInput, Outcome, RouteInfo, ValidationError,
};
use http_body_util::BodyExt;
use proptest::prelude::*;
use serde_json::Value;
use tower::ServiceExt;

/// What an argument that is not a dependency gives.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Own {
    Value,
    Invalid,
    Other,
}

/// One function: the bits of the dependencies it asks for, its own argument,
/// and whether it returns an error. Number 0 is the handler, and each one
/// only asks for the ones after it, so there is no cycle.
#[derive(Debug, Clone, Copy)]
struct Function {
    asks: usize,
    own: Own,
    fails: bool,
}

type Graph = [Function; 5];

/// The graph of the app and the dependencies that ran, in the extensions of
/// a request.
#[derive(Clone)]
struct Plan {
    graph: Graph,
    ran: Arc<Mutex<Vec<usize>>>,
}

/// The argument of function `I` that is not a dependency.
struct Check<const I: usize>(Plan);

impl<const I: usize> OperationInput for Check<I> {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}

fn error(id: usize) -> ValidationError {
    let loc = Loc::new().key("query").key(&id.to_string());
    ValidationError::new(ErrorDetail::new("invalid", loc, "Invalid", ()))
}

fn answer(kind: &str, id: usize) -> Response {
    (StatusCode::IM_A_TEAPOT, format!("{kind} {id}")).into_response()
}

impl<const I: usize> FromRequestParts<()> for Check<I> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, (): &()) -> Result<Self, Response> {
        let plan = parts.extensions.get::<Plan>().unwrap().clone();
        match plan.graph[I].own {
            Own::Value => Ok(Self(plan)),
            Own::Invalid => Err(error(I).into_response()),
            Own::Other => Err(answer("other", I)),
        }
    }
}

/// Dependency number `I`. Every graph overrides it.
struct N<const I: usize>;

impl<const I: usize> Dependency for N<I> {
    type Value = ();

    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }

    async fn resolve(_: &mut Parts) -> Result<(), Response> {
        Err(answer("not overridden", I))
    }
}

struct Returned(usize);

impl IntoResponse for Returned {
    fn into_response(self) -> Response {
        answer("returned", self.0)
    }
}

impl fastapi_rust::OperationOutput for Returned {
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
    }
}

fn run<const I: usize>(Check(plan): Check<I>) -> Ready<Result<(), Returned>> {
    plan.ran.lock().unwrap().push(I);
    ready(if plan.graph[I].fails {
        Err(Returned(I))
    } else {
        Ok(())
    })
}

/// Registers function `$i` with a `Depends` for every bit of `$mask`: one
/// closure is compiled for each subset. The argument that is not a
/// dependency goes first, to be read last.
macro_rules! with_subset {
    ($app:expr, $mask:expr, $i:tt, [] $($j:literal)*) => {
        with_subset!(@register $app, $i, $($j)*)
    };
    ($app:expr, $mask:expr, $i:tt, [$head:literal $($tail:literal)*] $($j:literal)*) => {
        if $mask & (1 << $head) != 0 {
            with_subset!($app, $mask, $i, [$($tail)*] $($j)* $head)
        } else {
            with_subset!($app, $mask, $i, [$($tail)*] $($j)*)
        }
    };
    (@register $app:expr, 0, $($j:literal)*) => {
        $app.get("/", |_: Check<0>, $(_: Depends<N<$j>>),*| async { "handler" })
    };
    (@register $app:expr, $i:tt, $($j:literal)*) => {
        $app.override_dependency::<N<$i>, _>(|own: Check<$i>, $(_: Depends<N<$j>>),*| run(own))
    };
}

fn router(graph: &Graph) -> Router {
    let app = FastApi::new();
    let app = with_subset!(app, graph[0].asks, 0, [1 2 3 4]);
    let app = with_subset!(app, graph[1].asks, 1, [2 3 4]);
    let app = with_subset!(app, graph[2].asks, 2, [3 4]);
    let app = with_subset!(app, graph[3].asks, 3, [4]);
    let app = with_subset!(app, graph[4].asks, 4, []);
    app.into_router().unwrap()
}

/// What a request was answered with.
#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Handler,
    /// The functions whose own argument was invalid, in order.
    Invalid(Vec<usize>),
    /// The text of the answer that ended the request.
    Stop(String),
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

async fn body(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Sends a request to the app of `graph`: its answer and what ran.
fn request(graph: &Graph) -> (Answer, Vec<usize>) {
    let ran = Arc::default();
    let plan = Plan {
        graph: *graph,
        ran: Arc::clone(&ran),
    };
    let request = Request::builder()
        .uri("/")
        .extension(plan)
        .body(Body::empty())
        .unwrap();
    let answer = block_on(async {
        let response = router(graph).oneshot(request).await.unwrap();
        match response.status() {
            StatusCode::OK => Answer::Handler,
            StatusCode::UNPROCESSABLE_ENTITY => {
                let body: Value = serde_json::from_str(&body(response).await).unwrap();
                let details = body["detail"].as_array().unwrap().iter();
                Answer::Invalid(
                    details
                        .map(|detail| detail["loc"][1].as_str().unwrap().parse().unwrap())
                        .collect(),
                )
            }
            // Anything else, a `404` say, would make the properties empty.
            status => {
                assert_eq!(status, StatusCode::IM_A_TEAPOT);
                Answer::Stop(body(response).await)
            }
        }
    });
    let ran = ran.lock().unwrap().clone();
    (answer, ran)
}

/// The dependencies function `id` asks for.
fn direct(graph: &Graph, id: usize) -> impl Iterator<Item = usize> {
    let asks = graph[id].asks;
    (id + 1..5).filter(move |other| asks & (1 << other) != 0)
}

/// Lean: `errorsAll`.
fn errors(graph: &Graph, id: usize) -> Vec<usize> {
    let mut found: Vec<usize> = direct(graph, id)
        .flat_map(|other| errors(graph, other))
        .collect();
    if graph[id].own == Own::Invalid {
        found.push(id);
    }
    found
}

fn function(stops: bool) -> impl Strategy<Value = Function> {
    let own = if stops {
        prop_oneof![
            6 => Just(Own::Value),
            2 => Just(Own::Invalid),
            1 => Just(Own::Other)
        ]
        .boxed()
    } else {
        prop_oneof![2 => Just(Own::Value), 1 => Just(Own::Invalid)].boxed()
    };
    (
        0..32_usize,
        own,
        proptest::bool::weighted(if stops { 0.15 } else { 0.0 }),
    )
        .prop_map(|(asks, own, fails)| Function { asks, own, fails })
}

fn graph(stops: bool) -> impl Strategy<Value = Graph> {
    proptest::array::uniform5(function(stops))
}

proptest! {
    #[test]
    fn runs_nodup(graph in graph(true)) {
        let (_, ran) = request(&graph);
        let mut once = ran.clone();
        once.sort_unstable();
        once.dedup();
        prop_assert_eq!(once.len(), ran.len(), "{:?}", ran);
    }

    #[test]
    fn runs_after_dependencies(graph in graph(true)) {
        let (_, ran) = request(&graph);
        for (at, id) in ran.iter().enumerate() {
            for other in direct(&graph, *id) {
                prop_assert!(ran[..at].contains(&other), "{} before {} in {:?}", id, other, ran);
            }
        }
    }

    #[test]
    fn errors_in_reading_order(graph in graph(false)) {
        let expected = errors(&graph, 0);
        let expected = if expected.is_empty() {
            Answer::Handler
        } else {
            Answer::Invalid(expected)
        };
        prop_assert_eq!(request(&graph).0, expected);
    }

    #[test]
    fn stop_ignores_rest(graph in graph(true), changes in proptest::array::uniform5(0..3_usize)) {
        let before = request(&graph);
        if let Answer::Stop(_) = &before.0 {
            // What was not read yet when the request ended can be anything.
            let mut reached = Vec::new();
            reaches_stop(&graph, 0, &mut reached);
            let mut changed = graph;
            for (id, own) in changes.into_iter().enumerate() {
                if !reached.contains(&id) {
                    changed[id].own = [Own::Value, Own::Invalid, Own::Other][own];
                    changed[id].fails = !graph[id].fails;
                }
            }
            prop_assert_eq!(request(&changed), before);
        }
    }
}

/// Adds to `read` the functions whose own argument is read, until one ends
/// the request: true when one did.
fn reaches_stop(graph: &Graph, id: usize, read: &mut Vec<usize>) -> bool {
    if direct(graph, id).any(|other| reaches_stop(graph, other, read)) {
        return true;
    }
    read.push(id);
    let runs = id != 0 && errors(graph, id).is_empty();
    graph[id].own == Own::Other || (runs && graph[id].fails)
}

/// A cleanup: whether it fails after a success, and after a failure.
type Fails = (bool, bool);

/// Runs a request whose handler adds `added`: the answer, as the number of
/// the cleanup whose error it is, and what ran with which outcome.
fn clean_up(raised: bool, added: &[Fails]) -> (Option<usize>, Vec<(usize, Outcome)>) {
    let log: Arc<Mutex<Vec<(usize, Outcome)>>> = Arc::default();
    let (added, ran) = (added.to_vec(), Arc::clone(&log));
    let handler = move |cleanup: Cleanup| async move {
        for (id, (after_success, after_failure)) in added.into_iter().enumerate() {
            let ran = Arc::clone(&ran);
            cleanup.add(move |outcome| async move {
                ran.lock().unwrap().push((id, outcome));
                let fails = match outcome {
                    Outcome::Success => after_success,
                    Outcome::Failure => after_failure,
                };
                if fails {
                    Err(answer("cleanup", id))
                } else {
                    Ok(())
                }
            });
        }
        if raised {
            Err(HttpError::new(StatusCode::NOT_FOUND, "raised"))
        } else {
            Ok("handler")
        }
    };
    let router = FastApi::new().get("/", handler).into_router().unwrap();
    let text = block_on(async {
        let request = Request::builder().uri("/").body(Body::empty()).unwrap();
        body(router.oneshot(request).await.unwrap()).await
    });
    let failed = text.strip_prefix("cleanup ").map(|id| id.parse().unwrap());
    let own = if raised {
        r#"{"detail":"raised"}"#
    } else {
        "handler"
    };
    assert!(failed.is_some() || text == own, "{text}");
    let log = log.lock().unwrap().clone();
    (failed, log)
}

fn cleanups() -> impl Strategy<Value = Vec<Fails>> {
    let fails = || proptest::bool::weighted(0.25);
    proptest::collection::vec((fails(), fails()), 0..8)
}

proptest! {
    #[test]
    fn runs_each_once_in_reverse(raised: bool, added in cleanups()) {
        let ran: Vec<usize> = clean_up(raised, &added).1.iter().map(|(id, _)| *id).collect();
        prop_assert_eq!(ran, (0..added.len()).rev().collect::<Vec<_>>());
    }

    #[test]
    fn answer_response_iff(added in cleanups()) {
        prop_assert_eq!(clean_up(false, &added).0.is_none(), added.iter().all(|fails| !fails.0));
    }

    #[test]
    fn answer_first_error(added in cleanups()) {
        prop_assert_eq!(clean_up(false, &added).0, added.iter().rposition(|fails| fails.0));
    }

    #[test]
    fn raised_keeps_answer(added in cleanups()) {
        prop_assert_eq!(clean_up(true, &added).0, None);
    }

    #[test]
    fn failure_after_error(added in cleanups()) {
        let failed = added.iter().rposition(|fails| fails.0);
        for (id, outcome) in clean_up(false, &added).1 {
            let expected = if failed.is_some_and(|failed| id < failed) {
                Outcome::Failure
            } else {
                Outcome::Success
            };
            prop_assert_eq!(outcome, expected, "cleanup {}", id);
        }
    }
}

/// The properties are about something: the random graphs run dependencies,
/// join errors and stop.
#[test]
fn a_known_graph_gives_the_known_answer() {
    let plain = Function {
        asks: 0b11110,
        own: Own::Value,
        fails: false,
    };
    let invalid = Function {
        own: Own::Invalid,
        ..plain
    };
    let fails = Function {
        fails: true,
        ..plain
    };

    assert_eq!(request(&[plain; 5]), (Answer::Handler, vec![4, 3, 2, 1]));
    assert_eq!(
        request(&[invalid, plain, invalid, plain, plain]),
        (Answer::Invalid(vec![2, 2, 0]), vec![4, 3])
    );
    assert_eq!(
        request(&[invalid, plain, fails, plain, plain]),
        (Answer::Stop("returned 2".to_owned()), vec![4, 3, 2])
    );
}
