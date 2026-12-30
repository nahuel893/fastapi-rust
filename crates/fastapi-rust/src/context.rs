//! What `State`, `Depends` and `Cleanup` find in a request: the values of the
//! app, shared by every request, and what one request has made so far.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use axum::extract::Request;
use axum::http::request::Parts;
use axum::response::Response;

use crate::cleanup::Pending;
use crate::collect::Rejections;
use crate::dependency::{Dependency, DependencyFn};
use crate::endpoint::Endpoint;
use crate::operation::{Operation, OperationError, RouteInfo};
use crate::response::raised;
use crate::router::RouteDependency;
use crate::wiring::Wiring;

/// The context of an app, filled in once by `into_router`: its routes are
/// registered before, and take what is added after them too.
pub(crate) type SharedContext = Arc<OnceLock<AppContext>>;

/// The values an app shares with its handlers and dependencies.
#[derive(Default)]
pub(crate) struct AppContext {
    /// By the type of the value.
    state: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
    /// By the type of the dependency.
    overrides: HashMap<TypeId, Override>,
}

/// The function that takes the place of a dependency.
struct Override {
    describe: Describe,
    /// The [`Resolve`] of the value of the dependency.
    resolve: Box<dyn Any + Send + Sync>,
}

type Describe =
    Box<dyn Fn(&RouteInfo<'_>, &mut Operation) -> Result<(), OperationError> + Send + Sync>;

/// Boxed, unlike the call of a dependency: `into_router` refuses the cycles
/// the compiler cannot see here.
type Resolve<V> = Box<
    dyn for<'a> Fn(&'a mut Parts) -> Pin<Box<dyn Future<Output = Result<V, Response>> + Send + 'a>>
        + Send
        + Sync,
>;

impl fmt::Debug for AppContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppContext")
            .field("state", &self.state.len())
            .field("overrides", &self.overrides.len())
            .finish()
    }
}

impl AppContext {
    pub(crate) fn insert_state<T: Send + Sync + 'static>(&mut self, value: T) {
        self.state.insert(TypeId::of::<T>(), Box::new(value));
    }

    pub(crate) fn has_state(&self, id: TypeId) -> bool {
        self.state.contains_key(&id)
    }

    pub(crate) fn insert_override<D: Dependency, T: 'static>(
        &mut self,
        replacement: impl DependencyFn<T, Value = D::Value>,
    ) {
        let described = replacement.clone();
        let resolve: Resolve<D::Value> =
            Box::new(move |parts| Box::pin(replacement.clone().call(parts)));
        let replacement = Override {
            describe: Box::new(move |route, operation| described.describe(route, operation)),
            resolve: Box::new(resolve),
        };
        self.overrides.insert(TypeId::of::<D>(), replacement);
    }

    /// What the function in place of the dependency `id` needs, if it has
    /// one.
    pub(crate) fn override_wiring(&self, id: TypeId, route: &RouteInfo<'_>) -> Option<Wiring> {
        let replacement = self.overrides.get(&id)?;
        // Not the one that is documented: overrides do not change that.
        let mut operation = Operation::undocumented();
        let described = (replacement.describe)(route, &mut operation);
        let mut wiring = operation.take_wiring();
        if let Err(error) = described {
            wiring.fail(error);
        }
        Some(wiring)
    }

    fn state<T: Clone + 'static>(&self) -> Option<T> {
        self.state.get(&TypeId::of::<T>())?.downcast_ref().cloned()
    }
}

/// What one request needs while it is answered. It travels in the
/// extensions of the request, behind an `Arc` because they are `Clone`.
pub(crate) struct RequestContext {
    app: SharedContext,
    /// The value of every dependency that ran, by the type of the
    /// dependency. A list, because a request uses a few.
    resolved: Mutex<Vec<(TypeId, Box<dyn Any + Send>)>>,
    cleanups: Arc<Pending>,
}

/// The content of `mutex`. Nothing is left half done when a holder panics,
/// so a poisoned one is as good.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RequestContext {
    /// The context of the request `parts` belong to, if any: there is none
    /// when the handler is not behind a `FastApi`, or when an extractor asks
    /// for it without describing it. The answer is then a `500`.
    pub(crate) fn of(parts: &Parts) -> Option<Arc<Self>> {
        parts.extensions.get::<Arc<Self>>().cloned()
    }

    pub(crate) fn state<T: Clone + 'static>(&self) -> Option<T> {
        self.app.get()?.state()
    }

    /// Makes the value of `D` with the function in its place, if it has one.
    pub(crate) async fn overridden<D: Dependency>(
        &self,
        parts: &mut Parts,
    ) -> Option<Result<D::Value, Response>> {
        let replacement = self.app.get()?.overrides.get(&TypeId::of::<D>())?;
        let resolve = replacement.resolve.downcast_ref::<Resolve<D::Value>>()?;
        Some(resolve(parts).await)
    }

    /// The value of `D`, if it ran already in this request.
    pub(crate) fn resolved<D: Dependency>(&self) -> Option<D::Value> {
        lock(&self.resolved)
            .iter()
            .find(|(id, _)| *id == TypeId::of::<D>())
            .and_then(|(_, value)| value.downcast_ref().cloned())
    }

    /// Keeps the value of `D` for the rest of the request.
    pub(crate) fn keep<D: Dependency>(&self, value: D::Value) {
        lock(&self.resolved).push((TypeId::of::<D>(), Box::new(value)));
    }

    pub(crate) fn cleanups(&self) -> Arc<Pending> {
        Arc::clone(&self.cleanups)
    }

    /// Drops the values of the dependencies: the cleanups come next, and may
    /// need to be the only ones holding them.
    fn forget(&self) {
        // Dropped after the lock is released: they run code of the user.
        let values = std::mem::take(&mut *lock(&self.resolved));
        drop(values);
    }
}

/// Answers `request` with `handler`, giving it a context.
pub(crate) async fn call<H: Endpoint<T>, T>(
    handler: H,
    mut request: Request,
    app: SharedContext,
    dependencies: Arc<[RouteDependency]>,
) -> Response {
    let context = Arc::new(RequestContext {
        app,
        resolved: Mutex::default(),
        cleanups: Arc::default(),
    });
    // Dropped after the future of the handler, whether it ended or not.
    let running = Running(Arc::clone(&context));
    request.extensions_mut().insert(context);
    let response = if dependencies.is_empty() {
        handler.call(request).await
    } else {
        call_after(&dependencies, handler, request).await
    };
    running.0.forget();
    running.0.cleanups.finish(response).await
}

/// Calls `handler` once the dependencies of its app, its routers and its
/// route ran, in that order. An error one of them returns is the answer, and
/// what they reject is reported with what the arguments of the handler do.
async fn call_after<H: Endpoint<T>, T>(
    dependencies: &[RouteDependency],
    handler: H,
    request: Request,
) -> Response {
    let mut rejections = Rejections::default();
    let (mut parts, body) = request.into_parts();
    for dependency in dependencies {
        if let Err(response) = (dependency.resolve)(&mut parts).await {
            if let ControlFlow::Break(response) = rejections.reject(response) {
                return raised(response);
            }
        }
    }
    let request = Request::from_parts(parts, body);
    match rejections.finish() {
        None => handler.call(request).await,
        Some(rejected) => raised(handler.call_rejected(request, rejected).await),
    }
}

/// A request being answered. If it is dropped before its cleanups were taken
/// to be run (the client left, or something panicked), they run then.
struct Running(Arc<RequestContext>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.forget();
        self.0.cleanups.abandon();
    }
}
