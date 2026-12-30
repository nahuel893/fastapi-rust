//! Routes grouped under a prefix, tags and dependencies: FastAPI's
//! `APIRouter`.
//!
//! An [`ApiRouter`] is a tree of routes that wait. What a route is, its whole
//! path and what it inherits, is known once the tree is complete, so the app
//! flattens it when it becomes a router ([`ApiRouter::flatten`]) and only
//! then describes and mounts each route. That step is critical algorithm C14
//! of the design; its Lean model is `proofs/FastapiRustProofs/Routers.lean`.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::{FromRequestParts, Request};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::response::Response;
use axum::routing::{self, MethodRouter};

use crate::context::{self, SharedContext};
use crate::dependency::{Dependency, Depends};
use crate::endpoint::Endpoint;
use crate::error::{PrefixError, RouteError};
use crate::operation::{Documentation, Operation, OperationError, OperationInput, RouteInfo};
use crate::path_template::{PathTemplate, PathTemplateError};
use crate::registry::Method;
use crate::route::Route;

/// How the operation of a route is described.
pub(crate) type Describe = fn(&RouteInfo<'_>, &mut Operation) -> Result<(), OperationError>;

/// A dependency that runs for its effect: its value is dropped.
#[derive(Clone, Copy)]
pub(crate) struct RouteDependency {
    pub(crate) describe: Describe,
    pub(crate) resolve: Resolve,
}

type Resolve =
    for<'a> fn(&'a mut Parts) -> Pin<Box<dyn Future<Output = Result<(), Response>> + Send + 'a>>;

impl RouteDependency {
    fn of<D: Dependency>() -> Self {
        Self {
            describe: <Depends<D> as OperationInput>::describe,
            resolve: |parts| {
                Box::pin(async move {
                    let read = Depends::<D>::from_request_parts(parts, &()).await;
                    read.map(|_| ())
                })
            },
        }
    }
}

impl fmt::Debug for RouteDependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RouteDependency")
    }
}

/// What a route gets from the app when it is mounted.
pub(crate) struct Mount {
    pub(crate) method: Method,
    /// The state and the overrides, for a route that uses them.
    pub(crate) context: Option<SharedContext>,
    pub(crate) dependencies: Arc<[RouteDependency]>,
}

type Mounted = Box<dyn FnOnce(Mount) -> MethodRouter + Send + Sync>;

/// The `axum` route of `handler`. One that needs nothing from the app pays
/// nothing for it.
fn mount<H: Endpoint<T>, T: 'static>(handler: H, mount: Mount) -> MethodRouter {
    let Mount {
        method,
        context,
        dependencies,
    } = mount;
    match context {
        Some(app) => on(method, move |request: Request| {
            context::call(handler, request, app, dependencies)
        }),
        None => on(method, move |request: Request| handler.call(request)),
    }
}

/// `routing::get` and the others, by `method`.
fn on<H, T>(method: Method, handler: H) -> MethodRouter
where
    H: Handler<T, ()>,
    T: 'static,
{
    match method {
        Method::Get => routing::get(handler),
        Method::Post => routing::post(handler),
        Method::Put => routing::put(handler),
        Method::Patch => routing::patch(handler),
        Method::Delete => routing::delete(handler),
    }
}

/// What a route says about itself beside its path and its handler: the
/// arguments of FastAPI's decorators.
///
/// The route attributes write it from their options
/// (`#[get("/items", tags = ["items"])]`); by hand, it goes to
/// [`ApiRouter::route`].
///
/// # Examples
///
/// ```
/// use fastapi_rust::{ApiRouter, Method, RouteOptions};
///
/// let options = RouteOptions::named("list_items").tag("items").deprecated(true);
///
/// let router = ApiRouter::new().route(Method::Get, "/items", options, || async { "" });
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "options do nothing until they are given to a route"]
pub struct RouteOptions {
    name: Option<String>,
    tags: Vec<String>,
    summary: Option<String>,
    description: Option<String>,
    operation_id: Option<String>,
    deprecated: bool,
    hidden: bool,
    dependencies: Vec<RouteDependency>,
}

/// `text`, unless it is empty: FastAPI takes an empty text for none.
fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl RouteOptions {
    /// No options.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// No options, for a handler called `name`. The summary and the
    /// `operationId` of the route come from the name, unless they are given:
    /// `list_items` on `GET /items` is "List Items" and
    /// `list_items_items_get`, as in FastAPI.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::named("list_items");
    /// ```
    pub fn named(name: &str) -> Self {
        Self {
            name: non_empty(name),
            ..Self::default()
        }
    }

    /// Adds a tag, which groups routes in `/docs`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().tag("items").tag("public");
    /// ```
    pub fn tag(mut self, tag: &str) -> Self {
        self.tags.push(tag.to_owned());
        self
    }

    /// The title of the route in `/docs`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().summary("Every item");
    /// ```
    pub fn summary(mut self, summary: &str) -> Self {
        self.summary = non_empty(summary);
        self
    }

    /// The text of the route in `/docs`, in Markdown.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().description("The *newest* first.");
    /// ```
    pub fn description(mut self, description: &str) -> Self {
        self.description = non_empty(description);
        self
    }

    /// The `operationId`, which names the route in generated clients. It must
    /// be the only one in the app:
    /// [`RouteError::DuplicateOperationId`](crate::RouteError::DuplicateOperationId).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().operation_id("listItems");
    /// ```
    pub fn operation_id(mut self, operation_id: &str) -> Self {
        self.operation_id = non_empty(operation_id);
        self
    }

    /// Whether the document marks the route as deprecated.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().deprecated(true);
    /// ```
    pub fn deprecated(mut self, deprecated: bool) -> Self {
        self.deprecated = deprecated;
        self
    }

    /// Whether the route is in the document. One that is not works as any
    /// other.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteOptions;
    ///
    /// let options = RouteOptions::new().include_in_schema(false);
    /// ```
    pub fn include_in_schema(mut self, include: bool) -> Self {
        self.hidden = !include;
        self
    }

    /// Adds a dependency that runs before the handler, for its effect: see
    /// [`ApiRouter::depends`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{HttpError, RouteOptions, dependency};
    ///
    /// #[dependency]
    /// async fn admin() -> Result<(), HttpError> {
    ///     Ok(())
    /// }
    ///
    /// let options = RouteOptions::new().depends::<admin>();
    /// ```
    pub fn depends<D: Dependency>(mut self) -> Self {
        self.dependencies.push(RouteDependency::of::<D>());
        self
    }
}

/// A group of routes that share a prefix, tags and dependencies: FastAPI's
/// `APIRouter`.
///
/// It goes into the app, or into another router, with `include_router`. What
/// it sets applies to every route in it, whether the route was added before
/// or after, and to the routers in it.
///
/// - **Prefix:** put before the path of each route. It is empty, or a path
///   that starts with `/` and does not end with it; it may have parameters.
/// - **Tags:** put before those of each route.
/// - **Dependencies:** run before the handler of each route, from the outside
///   in: the app's, those of each router, those of the route, and then the
///   handler's own. Each still runs once per request.
///
/// A router made by a function can go in two places: call it twice. FastAPI's
/// `include_router(users, prefix="/v1", tags=["v1"])` is
/// `ApiRouter::new().prefix("/v1").tag("v1").include_router(users())`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{ApiRouter, FastApi, HttpError, Path, dependency, get};
///
/// #[dependency]
/// async fn signed_in() -> Result<(), HttpError> {
///     Ok(())
/// }
///
/// /// Lists the users.
/// #[get("")]
/// async fn list_users() -> &'static str {
///     "everybody"
/// }
///
/// #[get("/{id}", summary = "One user")]
/// async fn read_user(Path(id): Path<u32>) -> String {
///     format!("user {id}")
/// }
///
/// fn users() -> ApiRouter {
///     ApiRouter::new()
///         .prefix("/users")
///         .tag("users")
///         .depends::<signed_in>()
///         .add_route::<list_users>()
///         .add_route::<read_user>()
/// }
///
/// // GET /v1/users and GET /v1/users/{id}
/// let router = FastApi::new()
///     .include_router(ApiRouter::new().prefix("/v1").include_router(users()))
///     .into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[derive(Debug, Default)]
#[must_use = "a router does nothing until it is included in an app"]
pub struct ApiRouter {
    prefix: String,
    shared: Shared,
    /// In the order they were added.
    items: Vec<Item>,
}

/// What a router gives to its routes, beside the prefix.
#[derive(Debug, Clone, Default)]
struct Shared {
    tags: Vec<String>,
    dependencies: Vec<RouteDependency>,
    deprecated: bool,
    hidden: bool,
}

impl Shared {
    /// What is shared by this router and then by one inside it.
    fn within(&self, inner: Shared) -> Shared {
        let mut both = self.clone();
        both.tags.extend(inner.tags);
        both.dependencies.extend(inner.dependencies);
        both.deprecated |= inner.deprecated;
        both.hidden |= inner.hidden;
        both
    }
}

#[derive(Debug)]
enum Item {
    Route(Box<Pending>),
    Router(ApiRouter),
}

/// A route as it was added.
struct Pending {
    method: Method,
    path: String,
    options: RouteOptions,
    describe: Describe,
    mounted: Mounted,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

/// A route with its whole path and everything it inherits.
pub(crate) struct FlatRoute {
    pub(crate) method: Method,
    pub(crate) path: String,
    /// The route's own path is neither empty nor starts with `/`: `path` is
    /// that text, since it cannot follow a prefix.
    pub(crate) detached: bool,
    pub(crate) documentation: Documentation,
    /// The `operationId` was given, not derived.
    pub(crate) explicit_id: bool,
    pub(crate) hidden: bool,
    pub(crate) dependencies: Vec<RouteDependency>,
    pub(crate) describe: Describe,
    pub(crate) mounted: Mounted,
}

/// What comes out of a router: its routes, and the prefixes that are refused,
/// in the order they were added.
pub(crate) type Flat = Result<FlatRoute, RouteError>;

impl ApiRouter {
    /// Creates a router with no prefix and no routes.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts `prefix` before the path of every route of this router. A second
    /// call replaces the first.
    ///
    /// A prefix that is not valid is reported when the app is built, as
    /// [`RouteError::InvalidPrefix`](crate::RouteError::InvalidPrefix).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ApiRouter, Path};
    ///
    /// // GET /orgs/{org}/users
    /// let router = ApiRouter::new()
    ///     .prefix("/orgs/{org}")
    ///     .get("/users", |Path(org): Path<String>| async move { org });
    /// ```
    pub fn prefix(mut self, prefix: &str) -> Self {
        prefix.clone_into(&mut self.prefix);
        self
    }

    /// Adds a tag to every route of this router, before the tags of the
    /// route.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().tag("users");
    /// ```
    pub fn tag(mut self, tag: &str) -> Self {
        self.shared.tags.push(tag.to_owned());
        self
    }

    /// Runs the dependency `D` before the handler of every route of this
    /// router, after those of the routers around it.
    ///
    /// Its value is dropped; a handler that needs it asks for it with
    /// [`Depends`](crate::Depends), and it does not run again. An error it
    /// returns ends the request, and arguments it cannot read are reported
    /// in one `422` with those of the handler, which then does not run.
    ///
    /// Its parameters and errors are documented in every route.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::{ApiRouter, HttpError, dependency};
    ///
    /// #[dependency]
    /// async fn signed_in() -> Result<(), HttpError> {
    ///     Err(HttpError::new(StatusCode::UNAUTHORIZED, "Not authenticated"))
    /// }
    ///
    /// let router = ApiRouter::new().depends::<signed_in>();
    /// ```
    pub fn depends<D: Dependency>(mut self) -> Self {
        self.shared.dependencies.push(RouteDependency::of::<D>());
        self
    }

    /// Whether every route of this router is marked as deprecated. One that
    /// is deprecated by itself, or by another router, stays so.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().prefix("/v1").deprecated(true);
    /// ```
    pub fn deprecated(mut self, deprecated: bool) -> Self {
        self.shared.deprecated = deprecated;
        self
    }

    /// Whether the routes of this router are in the document. One that is
    /// left out by itself, or by another router, stays out.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().prefix("/internal").include_in_schema(false);
    /// ```
    pub fn include_in_schema(mut self, include: bool) -> Self {
        self.shared.hidden = !include;
        self
    }

    /// Adds the routes of `router` to this one, under its prefix, its tags
    /// and its dependencies.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let users = ApiRouter::new().prefix("/users");
    /// let v1 = ApiRouter::new().prefix("/v1").include_router(users);
    /// ```
    pub fn include_router(mut self, router: ApiRouter) -> Self {
        self.items.push(Item::Router(router));
        self
    }

    /// Adds a route declared on its handler with a route attribute; see
    /// [`FastApi::add_route`](crate::FastApi::add_route).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ApiRouter, get};
    ///
    /// #[get("/me")]
    /// async fn me() -> &'static str {
    ///     "me"
    /// }
    ///
    /// let router = ApiRouter::new().prefix("/users").add_route::<me>();
    /// ```
    pub fn add_route<R: Route>(self) -> Self {
        R::register(self)
    }

    /// Adds a handler for `method` requests to `path`, with `options`. The
    /// route attributes call it.
    ///
    /// `path` may be empty: the route is then the prefix itself.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ApiRouter, Method, RouteOptions};
    ///
    /// let router = ApiRouter::new().prefix("/users").route(
    ///     Method::Get,
    ///     "",
    ///     RouteOptions::new().summary("Every user"),
    ///     || async { "everybody" },
    /// );
    /// ```
    pub fn route<H, T>(
        mut self,
        method: Method,
        path: &str,
        options: RouteOptions,
        handler: H,
    ) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.items.push(Item::Route(Box::new(Pending {
            method,
            path: path.to_owned(),
            options,
            describe: H::describe,
            mounted: Box::new(move |parts| mount(handler, parts)),
        })));
        self
    }

    /// Adds a handler for `GET` requests to `path`; see
    /// [`FastApi::get`](crate::FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().get("/users", || async { "everybody" });
    /// ```
    pub fn get<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.route(Method::Get, path, RouteOptions::new(), handler)
    }

    /// Adds a handler for `POST` requests to `path`; see
    /// [`FastApi::get`](crate::FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().post("/users", || async { "created" });
    /// ```
    pub fn post<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.route(Method::Post, path, RouteOptions::new(), handler)
    }

    /// Adds a handler for `PUT` requests to `path`; see
    /// [`FastApi::get`](crate::FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().put("/users/{id}", || async { "replaced" });
    /// ```
    pub fn put<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.route(Method::Put, path, RouteOptions::new(), handler)
    }

    /// Adds a handler for `PATCH` requests to `path`; see
    /// [`FastApi::get`](crate::FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().patch("/users/{id}", || async { "updated" });
    /// ```
    pub fn patch<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.route(Method::Patch, path, RouteOptions::new(), handler)
    }

    /// Adds a handler for `DELETE` requests to `path`; see
    /// [`FastApi::get`](crate::FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::ApiRouter;
    ///
    /// let router = ApiRouter::new().delete("/users/{id}", || async { "deleted" });
    /// ```
    pub fn delete<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.route(Method::Delete, path, RouteOptions::new(), handler)
    }

    /// Every route of this router and of those in it, in the order they were
    /// added, with the whole path and all it inherits. A router whose prefix
    /// is refused gives that error instead of its routes.
    pub(crate) fn flatten(self) -> Vec<Flat> {
        let mut flat = Vec::new();
        self.flatten_into(Some(String::new()), &Shared::default(), &mut flat);
        flat
    }

    /// `around` is the prefix of the routers around this one, or `None` when
    /// one of them is refused: then only the prefixes are looked at.
    fn flatten_into(self, around: Option<String>, outer: &Shared, flat: &mut Vec<Flat>) {
        let prefix = match check_prefix(&self.prefix) {
            Ok(()) => around.map(|around| around + &self.prefix),
            Err(error) => {
                flat.push(Err(RouteError::InvalidPrefix {
                    prefix: self.prefix,
                    error,
                }));
                None
            }
        };
        let shared = outer.within(self.shared);
        for item in self.items {
            match (item, &prefix) {
                (Item::Router(router), prefix) => {
                    router.flatten_into(prefix.clone(), &shared, flat);
                }
                (Item::Route(route), Some(prefix)) => flat.push(Ok(route.under(prefix, &shared))),
                (Item::Route(_), None) => {}
            }
        }
    }
}

/// Whether `prefix` can go before a path.
fn check_prefix(prefix: &str) -> Result<(), PrefixError> {
    if prefix.is_empty() {
        return Ok(());
    }
    PathTemplate::parse(prefix).map_err(PrefixError::Path)?;
    if prefix.ends_with('/') {
        return Err(PrefixError::TrailingSlash);
    }
    Ok(())
}

/// The template of a flat route.
pub(crate) fn template_of(route: &FlatRoute) -> Result<PathTemplate, PathTemplateError> {
    if route.detached {
        return Err(PathTemplateError::MissingLeadingSlash);
    }
    PathTemplate::parse(&route.path)
}

impl Pending {
    fn under(self, prefix: &str, shared: &Shared) -> FlatRoute {
        let Self {
            method,
            path,
            options,
            describe,
            mounted,
        } = self;
        let detached = !path.is_empty() && !path.starts_with('/');
        let path = if detached {
            path
        } else {
            format!("{prefix}{path}")
        };
        let all = shared.within(Shared {
            tags: options.tags,
            dependencies: options.dependencies,
            deprecated: options.deprecated,
            hidden: options.hidden,
        });
        let name = options.name.as_deref();
        let explicit_id = options.operation_id.is_some();
        let documentation = Documentation {
            tags: all.tags,
            summary: options.summary.or_else(|| name.map(title)),
            description: options.description,
            operation_id: options
                .operation_id
                .or_else(|| name.map(|name| operation_id(name, &path, method))),
            deprecated: all.deprecated,
        };
        FlatRoute {
            method,
            path,
            detached,
            documentation,
            explicit_id,
            hidden: all.hidden,
            dependencies: all.dependencies,
            describe,
            mounted,
        }
    }
}

/// The summary FastAPI gives a function: Python's
/// `name.replace("_", " ").title()`.
fn title(name: &str) -> String {
    let mut title = String::with_capacity(name.len());
    let mut inside_word = false;
    for character in name.chars() {
        if character == '_' {
            title.push(' ');
            inside_word = false;
        } else {
            if inside_word {
                title.extend(character.to_lowercase());
            } else {
                title.extend(character.to_uppercase());
            }
            inside_word = character.is_alphabetic();
        }
    }
    title
}

/// The `operationId` FastAPI gives a route: the name of the function and the
/// path, with every character that no name can have turned into `_`, and then
/// the method.
fn operation_id(name: &str, path: &str, method: Method) -> String {
    let word = |character: char| {
        if character.is_alphanumeric() {
            character
        } else {
            '_'
        }
    };
    let mut id: String = name.chars().chain(path.chars()).map(word).collect();
    id.push('_');
    id.push_str(&method.to_string().to_lowercase());
    id
}

/// The mirrored property tests of the theorems of
/// `proofs/FastapiRustProofs/Routers.lean`, under their names.
#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::operation::{Parameter, ParameterLocation};
    use crate::path_template::Segment;
    use crate::schema::JsonSchema;

    #[derive(Debug, Clone)]
    struct Settings {
        prefix: String,
        tags: Vec<String>,
        /// Dependencies, by the parameter each one reads.
        dependencies: Vec<bool>,
        deprecated: bool,
        hidden: bool,
    }

    #[derive(Debug, Clone)]
    enum Node {
        Route(Settings),
        Router(Settings, Vec<Node>),
    }

    fn dependency(second: bool) -> RouteDependency {
        fn add(name: &str, operation: &mut Operation) -> Result<(), OperationError> {
            operation.add_parameter(Parameter::new(
                ParameterLocation::Query,
                name,
                true,
                JsonSchema::String,
            ))
        }
        RouteDependency {
            describe: if second {
                |_, operation| add("second", operation)
            } else {
                |_, operation| add("first", operation)
            },
            resolve: |_| Box::pin(std::future::ready(Ok(()))),
        }
    }

    /// Which `dependency` it is.
    fn is_second(dependency: &RouteDependency) -> bool {
        let template = PathTemplate::parse("/").unwrap();
        let mut operation = Operation::default();
        (dependency.describe)(&RouteInfo::new(Method::Get, &template), &mut operation).unwrap();
        operation.to_value()["parameters"][0]["name"] == "second"
    }

    fn settings(prefix: impl Strategy<Value = String>) -> impl Strategy<Value = Settings> {
        let tags = prop::collection::vec("[xyz]", 0..3);
        let dependencies = prop::collection::vec(any::<bool>(), 0..3);
        let flag = || prop::bool::weighted(0.2);
        (prefix, tags, dependencies, flag(), flag()).prop_map(
            |(prefix, tags, dependencies, deprecated, hidden)| Settings {
                prefix,
                tags,
                dependencies,
                deprecated,
                hidden,
            },
        )
    }

    fn nodes() -> impl Strategy<Value = Vec<Node>> {
        let path = prop::sample::select(vec!["", "/", "/r", "/{id}"]).prop_map(str::to_owned);
        // The last three are refused.
        let prefix = prop::sample::select(vec!["", "", "/a", "/b", "/{org}", "c", "/d/", "/{"])
            .prop_map(str::to_owned);
        let route = settings(path).prop_map(Node::Route).boxed();
        let prefix = prefix.boxed();
        let node = route.prop_recursive(3, 24, 4, move |inner| {
            (settings(prefix.clone()), prop::collection::vec(inner, 0..4))
                .prop_map(|(settings, items)| Node::Router(settings, items))
        });
        prop::collection::vec(node, 0..4)
    }

    /// `router` with `settings`, given after its routes.
    fn with(mut router: ApiRouter, settings: &Settings) -> ApiRouter {
        for tag in &settings.tags {
            router = router.tag(tag);
        }
        let dependencies = settings.dependencies.iter().copied().map(dependency);
        router.shared.dependencies.extend(dependencies);
        router
            .prefix(&settings.prefix)
            .deprecated(settings.deprecated)
            .include_in_schema(!settings.hidden)
    }

    fn build(nodes: &[Node]) -> ApiRouter {
        nodes
            .iter()
            .fold(ApiRouter::new(), |router, node| match node {
                Node::Router(settings, items) => {
                    router.include_router(with(build(items), settings))
                }
                Node::Route(own) => {
                    let mut options = RouteOptions::new()
                        .deprecated(own.deprecated)
                        .include_in_schema(!own.hidden);
                    options.tags.clone_from(&own.tags);
                    options.dependencies =
                        own.dependencies.iter().copied().map(dependency).collect();
                    router.route(Method::Get, &own.prefix, options, || async { "" })
                }
            })
    }

    /// What is seen of a flat route or an error.
    type Seen = Result<(String, Vec<String>, Vec<bool>, bool, bool), String>;

    /// Lean: `(met around router).filterMap (outcome ok)`.
    fn expected<'n>(nodes: &'n [Node], around: &mut Vec<&'n Settings>, out: &mut Vec<Seen>) {
        let valid = |settings: &Settings| !["c", "/d/", "/{"].contains(&&*settings.prefix);
        for node in nodes {
            match node {
                Node::Router(settings, items) => {
                    if !valid(settings) {
                        out.push(Err(settings.prefix.clone()));
                    }
                    around.push(settings);
                    expected(items, around, out);
                    around.pop();
                }
                Node::Route(own) => {
                    if around.iter().all(|settings| valid(settings)) {
                        let all = || around.iter().copied().chain([own]);
                        out.push(Ok((
                            all().map(|s| s.prefix.as_str()).collect(),
                            all().flat_map(|s| s.tags.clone()).collect(),
                            all().flat_map(|s| s.dependencies.clone()).collect(),
                            all().any(|s| s.deprecated),
                            all().any(|s| s.hidden),
                        )));
                    }
                }
            }
        }
    }

    fn template() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec!["", "a", "b.c", "{x}", "{y}", "{z}", "{x_1}"]),
            1..5,
        )
        .prop_map(|segments| format!("/{}", segments.join("/")))
    }

    fn names(template: &PathTemplate) -> Vec<String> {
        template.param_names().map(str::to_owned).collect()
    }

    proptest! {
        #[test]
        fn flatten_eq(nodes in nodes()) {
            let found: Vec<Seen> = build(&nodes)
                .flatten()
                .into_iter()
                .map(|flat| match flat {
                    Ok(route) => Ok((
                        route.path,
                        route.documentation.tags,
                        route.dependencies.iter().map(is_second).collect(),
                        route.documentation.deprecated,
                        route.hidden,
                    )),
                    Err(RouteError::InvalidPrefix { prefix, .. }) => Err(prefix),
                    Err(other) => Err(other.to_string()),
                })
                .collect();

            let mut out = Vec::new();
            expected(&nodes, &mut Vec::new(), &mut out);
            prop_assert_eq!(found, out);
        }

        #[test]
        fn join_parse(prefix in template(), path in template()) {
            let (Ok(first), Ok(second)) =
                (PathTemplate::parse(&prefix), PathTemplate::parse(&path))
            else {
                return Ok(());
            };
            let repeated = names(&first).iter().any(|name| names(&second).contains(name));

            match PathTemplate::parse(&format!("{prefix}{path}")) {
                Ok(whole) => {
                    let both = first.segments().iter().chain(second.segments());
                    prop_assert!(!repeated);
                    prop_assert_eq!(
                        whole.segments().iter().collect::<Vec<&Segment>>(),
                        both.collect::<Vec<_>>()
                    );
                }
                Err(error) => {
                    prop_assert!(repeated);
                    let twice = matches!(error, PathTemplateError::DuplicateParamName { .. });
                    prop_assert!(twice);
                }
            }
        }
    }

    #[test]
    fn join_parse_counts_the_parameters_of_both() {
        let many = |from: usize, count: usize| {
            let segments = (from..from + count).map(|n| format!("/{{p{n}}}"));
            segments.collect::<Vec<_>>().concat()
        };
        let max = PathTemplate::MAX_PARAMS;
        let fits = many(0, 13) + &many(13, max - 13);
        assert!(PathTemplate::parse(&fits).is_ok());
        let over = many(0, 13) + &many(13, max - 12);
        assert!(PathTemplate::parse(&over).is_err());
    }
}
