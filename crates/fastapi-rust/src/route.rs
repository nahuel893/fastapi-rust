//! Routes declared on their handler with `#[get("/...")]` and the other route
//! attributes, registered with [`FastApi::add_route`].

use crate::FastApi;

/// A route declared on its handler: a method, a path and the handler, ready
/// to be registered.
///
/// The route attributes ([`get`](crate::get), [`post`](crate::post),
/// [`put`](crate::put), [`patch`](crate::patch), [`delete`](crate::delete))
/// implement it on a type named like the handler, and
/// [`FastApi::add_route`] registers it. The implementation calls the method
/// of [`FastApi`] named after the HTTP method, the same call one would write
/// by hand, so a declared route is checked, documented and served exactly
/// like a hand-registered one.
///
/// # Examples
///
/// What `#[get("/")]` on `async fn root()` generates, written by hand:
///
/// ```
/// use fastapi_rust::{FastApi, Route};
///
/// async fn root() -> &'static str {
///     "Hello World"
/// }
///
/// #[allow(non_camel_case_types)]
/// struct root {}
///
/// impl Route for root {
///     fn register(app: FastApi) -> FastApi {
///         FastApi::get(app, "/", root)
///     }
/// }
///
/// let router = FastApi::new().add_route::<root>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a declared route",
    label = "not a route declared with `#[get]`, `#[post]`, `#[put]`, `#[patch]` or `#[delete]`",
    note = "annotate the handler with a route attribute, as in `#[get(\"/items/{{id}}\")]`, then register it by its name: `app.add_route::<read_item>()`"
)]
pub trait Route {
    /// Registers the route on `app` and returns the app.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{FastApi, Route, get};
    ///
    /// #[get("/")]
    /// async fn root() -> &'static str {
    ///     "Hello World"
    /// }
    ///
    /// // What `app.add_route::<root>()` does.
    /// let app = <root as Route>::register(FastApi::new());
    /// ```
    fn register(app: FastApi) -> FastApi;
}
