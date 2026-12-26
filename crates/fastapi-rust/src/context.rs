//! What `State`, `Depends` and `Cleanup` find in a request: the values of the
//! app, shared by every request, and what one request has made so far.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use axum::extract::Request;
use axum::http::request::Parts;
use axum::response::Response;

use crate::endpoint::Endpoint;

/// The context of an app, filled in once by `into_router`: its routes are
/// registered before, and take what is added after them too.
pub(crate) type SharedContext = Arc<OnceLock<AppContext>>;

/// The values an app shares with its handlers and dependencies.
#[derive(Default)]
pub(crate) struct AppContext {
    /// By the type of the value.
    state: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl fmt::Debug for AppContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppContext")
            .field("state", &self.state.len())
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

    fn state<T: Clone + 'static>(&self) -> Option<T> {
        self.state.get(&TypeId::of::<T>())?.downcast_ref().cloned()
    }
}

/// What one request needs while it is answered. It travels in the
/// extensions of the request, behind an `Arc` because they are `Clone`.
pub(crate) struct RequestContext {
    app: SharedContext,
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
}

/// Answers `request` with `handler`, giving it a context.
pub(crate) async fn call<H: Endpoint<T>, T>(
    handler: H,
    mut request: Request,
    app: SharedContext,
) -> Response {
    let context = Arc::new(RequestContext { app });
    request.extensions_mut().insert(context);
    handler.call(request).await
}
