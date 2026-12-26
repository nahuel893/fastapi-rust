//! `Cleanup`: what to do once the answer is ready, FastAPI's code after
//! `yield`.

use std::future::{Future, poll_fn, ready};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use tokio::runtime::Handle;

use crate::context::{RequestContext, lock};
use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::response::{Raised, internal_server_error};

/// How the request ended, for its cleanups: commit or roll back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The handler gave its answer, whatever its status: an `Ok` with a
    /// `404` response is a success, as a returned response is in FastAPI.
    Success,
    /// An error was raised: the handler or a dependency returned `Err`, an
    /// argument was rejected, something panicked, an earlier cleanup failed,
    /// or the client left before the answer was ready.
    Failure,
}

/// Runs something once the answer is ready and before it is sent: the
/// commit of a transaction, the release of a lock.
///
/// It is an argument of dependencies, and of handlers. [`add`](Cleanup::add)
/// is the code after `yield` in a FastAPI dependency.
///
/// # When they run
///
/// - After the handler, the last added first, one at a time.
/// - Before anything is sent. When one fails and the request was a success,
///   its error is the answer, so a client never gets a `200` for a commit
///   that failed. The ones after it get [`Outcome::Failure`]. (FastAPI sends
///   the answer first.)
/// - Also when the client leaves: one that started finishes.
///
/// An error that no client can receive is dropped: one after the client
/// left, on top of an error answer, or after another cleanup error. Report
/// it inside the cleanup if it matters. A body that is streamed is made
/// after the cleanups, so it cannot use what they close.
///
/// When the runtime shuts down they may not run: what they release should
/// also release itself when it is dropped.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Cleanup, FastApi, HttpError, Outcome};
///
/// async fn handler(cleanup: Cleanup) -> &'static str {
///     cleanup.add(|outcome| async move {
///         match outcome {
///             Outcome::Success => println!("commit"),
///             Outcome::Failure => println!("roll back"),
///         }
///         Ok::<_, HttpError>(())
///     });
///     "done"
/// }
///
/// let router = FastApi::new().get("/", handler).into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Cleanup {
    pending: Arc<Pending>,
}

impl Cleanup {
    /// Adds `cleanup`, to run before those already added.
    ///
    /// Its error is any response: [`HttpError`](crate::HttpError) or an
    /// error type of yours. One whose status is not a `4xx` or a `5xx`, as
    /// that of a `String`, is answered as a `500` without its content.
    ///
    /// Added after the handler ended, by a task, a stream or another cleanup
    /// that kept the `Cleanup`, it runs at once on a task of its own with
    /// [`Outcome::Failure`].
    pub fn add<F, Fut, E>(&self, cleanup: F)
    where
        F: FnOnce(Outcome) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: IntoResponse,
    {
        let task: Task = Box::new(move |outcome| {
            let running = cleanup(outcome);
            Box::pin(async move { running.await.err().map(failed) })
        });
        if let Some(late) = self.pending.add(task) {
            spawn(vec![late], Outcome::Failure);
        }
    }
}

impl OperationInput for Cleanup {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.wiring_mut().use_context();
        Ok(())
    }
}

impl FromRequestParts<()> for Cleanup {
    type Rejection = Response;

    fn from_request_parts(
        parts: &mut Parts,
        (): &(),
    ) -> impl Future<Output = Result<Self, Response>> + Send {
        ready(
            RequestContext::of(parts)
                .map(|context| Self {
                    pending: context.cleanups(),
                })
                .ok_or_else(internal_server_error),
        )
    }
}

/// The answer for the error of a cleanup. One that would not say that
/// something failed is a `500`: `axum` answers `200` to a `String`.
fn failed(error: impl IntoResponse) -> Response {
    let response = error.into_response();
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        response
    } else {
        internal_server_error()
    }
}

/// A cleanup that is running: it gives its error, if any.
type Running = Pin<Box<dyn Future<Output = Option<Response>> + Send>>;
type Task = Box<dyn FnOnce(Outcome) -> Running + Send>;

/// The cleanups of one request, in the order they were added; `None` once
/// they are taken to be run.
pub(crate) struct Pending(Mutex<Option<Vec<Task>>>);

impl Default for Pending {
    fn default() -> Self {
        Self(Mutex::new(Some(Vec::new())))
    }
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

impl Pending {
    /// Adds `task`, or gives it back when it is late.
    fn add(&self, task: Task) -> Option<Task> {
        match lock(&self.0).as_mut() {
            Some(tasks) => {
                tasks.push(task);
                None
            }
            None => Some(task),
        }
    }

    /// Takes every cleanup; those added from now on are late.
    fn close(&self) -> Vec<Task> {
        lock(&self.0).take().unwrap_or_default()
    }

    /// Runs every cleanup and gives the answer to send: `response`, or the
    /// first error of a cleanup when `response` was a success.
    pub(crate) async fn finish(&self, mut response: Response) -> Response {
        let raised = response.extensions_mut().remove::<Raised>().is_some();
        let tasks = self.close();
        if tasks.is_empty() {
            return response;
        }
        let outcome = if raised {
            Outcome::Failure
        } else {
            Outcome::Success
        };
        // On a task of their own, so that they finish even if this request
        // is dropped now.
        let error = match tokio::spawn(run(tasks, outcome)).await {
            Ok(error) => error,
            // The runtime is shutting down.
            Err(_) => Some(internal_server_error()),
        };
        match error {
            Some(error) if !raised => error,
            _ => response,
        }
    }

    /// Runs every cleanup in the background: the request was dropped.
    pub(crate) fn abandon(&self) {
        spawn(self.close(), Outcome::Failure);
    }
}

/// Runs `tasks` on a task of their own. Without a runtime there is nowhere
/// to run them: they are dropped.
fn spawn(tasks: Vec<Task>, outcome: Outcome) {
    if tasks.is_empty() {
        return;
    }
    if let Ok(runtime) = Handle::try_current() {
        runtime.spawn(run(tasks, outcome));
    }
}

/// Runs `tasks`, the last one first, and gives the first error. After an
/// error the outcome is a failure.
async fn run(tasks: Vec<Task>, mut outcome: Outcome) -> Option<Response> {
    let mut first = None;
    for task in tasks.into_iter().rev() {
        if let Some(error) = run_one(task, outcome).await {
            outcome = Outcome::Failure;
            first.get_or_insert(error);
        }
    }
    first
}

/// Runs one cleanup; a panic is a `500`, so that the others still run.
///
/// What the cleanup held is dropped after a panic and never used again, so
/// it does not matter that it may be half changed.
async fn run_one(task: Task, outcome: Outcome) -> Option<Response> {
    let Ok(mut running) = catch_unwind(AssertUnwindSafe(|| task(outcome))) else {
        return Some(internal_server_error());
    };
    poll_fn(move |context| {
        catch_unwind(AssertUnwindSafe(|| running.as_mut().poll(context)))
            .unwrap_or_else(|_| Poll::Ready(Some(internal_server_error())))
    })
    .await
}
