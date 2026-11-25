//! The application type: where routes are registered and served.

use axum::Router;
use axum::handler::Handler;
use axum::routing::{self, MethodRouter};
use tokio::net::{TcpListener, ToSocketAddrs};

/// A RastApi application: a set of routes that can be served over HTTP.
///
/// Build one with [`RastApi::new`], add routes with the method named after the
/// HTTP method ([`get`](RastApi::get), [`post`](RastApi::post), ...), then
/// start it with [`serve`](RastApi::serve).
///
/// # Examples
///
/// ```
/// use rastapi::RastApi;
///
/// let app = RastApi::new()
///     .get("/", || async { "Hello World" })
///     .post("/items", || async { "created" });
/// ```
#[derive(Debug, Default)]
#[must_use = "an app does nothing until it is served or turned into a router"]
pub struct RastApi {
    router: Router,
}

impl RastApi {
    /// Creates an app with no routes.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let app = RastApi::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a handler for `GET` requests to `path`.
    ///
    /// A path parameter is a whole segment written in braces, as in FastAPI:
    /// `/items/{id}`.
    ///
    /// The route also answers `HEAD` requests: the handler runs and the
    /// response is sent without its body.
    ///
    /// # Panics
    ///
    /// Panics if `axum` rejects the route. That happens when:
    ///
    /// - `path` does not start with `/`;
    /// - this method is already registered for `path`;
    /// - `path` has the same shape as a registered path but names a parameter
    ///   differently (`/items/{id}` and `/items/{item_id}`);
    /// - a segment holds more than a single parameter (`/items/{a}-{b}`);
    /// - a segment starts with `:` or `*`.
    ///
    /// All of these are mistakes in the program, caught when the app is built,
    /// before it serves any request.
    ///
    /// A path is matched literally against the request path, so a `?` or `#`
    /// in it never matches, and FastAPI's converters (`{name:path}`) are not
    /// supported: the text between the braces is taken whole as the name.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{Json, RastApi};
    ///
    /// async fn root() -> Json<&'static str> {
    ///     Json("Hello World")
    /// }
    ///
    /// let app = RastApi::new().get("/", root);
    /// ```
    pub fn get<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.route(path, routing::get(handler))
    }

    /// Registers a handler for `POST` requests to `path`.
    ///
    /// # Panics
    ///
    /// Same conditions as [`get`](RastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let app = RastApi::new().post("/items", || async { "created" });
    /// ```
    pub fn post<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.route(path, routing::post(handler))
    }

    /// Registers a handler for `PUT` requests to `path`.
    ///
    /// # Panics
    ///
    /// Same conditions as [`get`](RastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let app = RastApi::new().put("/items/{id}", || async { "replaced" });
    /// ```
    pub fn put<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.route(path, routing::put(handler))
    }

    /// Registers a handler for `PATCH` requests to `path`.
    ///
    /// # Panics
    ///
    /// Same conditions as [`get`](RastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let app = RastApi::new().patch("/items/{id}", || async { "updated" });
    /// ```
    pub fn patch<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.route(path, routing::patch(handler))
    }

    /// Registers a handler for `DELETE` requests to `path`.
    ///
    /// # Panics
    ///
    /// Same conditions as [`get`](RastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let app = RastApi::new().delete("/items/{id}", || async { "deleted" });
    /// ```
    pub fn delete<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.route(path, routing::delete(handler))
    }

    /// Converts the app into the `axum` router it is built on.
    ///
    /// Use it to send requests to the app in tests without opening a socket,
    /// or to mount the app inside a larger `axum` application.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::RastApi;
    ///
    /// let router: axum::Router = RastApi::new()
    ///     .get("/", || async { "Hello World" })
    ///     .into_router();
    /// ```
    pub fn into_router(self) -> Router {
        self.router
    }

    /// Listens on `addr` and serves requests until the process stops.
    ///
    /// # Errors
    ///
    /// Returns an error if `addr` cannot be bound (for example, when the port
    /// is already in use) or if the server stops because of an I/O failure.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use rastapi::RastApi;
    ///
    /// #[tokio::main]
    /// async fn main() -> std::io::Result<()> {
    ///     RastApi::new()
    ///         .get("/", || async { "Hello World" })
    ///         .serve("127.0.0.1:8000")
    ///         .await
    /// }
    /// ```
    pub async fn serve(self, addr: impl ToSocketAddrs) -> std::io::Result<()> {
        let listener = TcpListener::bind(addr).await?;
        axum::serve(listener, self.router).await
    }

    fn route(mut self, path: &str, method_router: MethodRouter) -> Self {
        self.router = self.router.route(path, method_router);
        self
    }
}
