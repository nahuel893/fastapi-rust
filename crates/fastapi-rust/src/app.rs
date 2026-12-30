//! The application type: where routes are registered and served.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing;
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::context::{AppContext, SharedContext};
use crate::definitions::{self, Definitions};
use crate::dependency::{Dependency, DependencyFn};
use crate::docs::{self, DOCS_PATH};
use crate::endpoint::Endpoint;
use crate::error::{BuildError, RouteError, ServeError};
use crate::openapi::{self, OPENAPI_PATH};
use crate::operation::{Operation, RouteInfo};
use crate::path_template::PathTemplate;
use crate::redirect::Redirects;
use crate::registry::{Method, RegistryError, RouteRegistry};
use crate::route::Route;
use crate::router::{self, ApiRouter, FlatRoute, Mount};
use crate::wiring::Wiring;

/// A fastapi-rust application: a set of routes that can be served over HTTP.
///
/// Build one with [`FastApi::new`], add routes with the method named after the
/// HTTP method ([`get`](FastApi::get), [`post`](FastApi::post), ...), then
/// start it with [`serve`](FastApi::serve).
///
/// The app also serves its OpenAPI document at `/openapi.json` and a Swagger
/// UI page drawn from it at `/docs`.
///
/// # Invalid routes
///
/// The route methods never panic and never fail. A route whose path is
/// invalid, that clashes with a route registered before it, or whose
/// handler's arguments do not describe a consistent operation
/// ([`RouteError::InvalidHandler`], such as two `Path` arguments, or a
/// `Path<T>` with another number of values than the path has parameters), is
/// left out and its [`RouteError`] is recorded. [`into_router`](FastApi::into_router) and
/// [`serve`](FastApi::serve) then report every recorded error at once, so one
/// run shows all the mistakes. See [`PathTemplate`] for the path grammar.
///
/// # Examples
///
/// ```
/// use fastapi_rust::FastApi;
///
/// let app = FastApi::new()
///     .get("/", || async { "Hello World" })
///     .post("/items", || async { "created" });
/// ```
#[derive(Debug)]
#[must_use = "an app does nothing until it is served or turned into a router"]
pub struct FastApi {
    /// The routes, and what the app gives to all of them.
    root: ApiRouter,
    title: String,
    version: String,
    /// The state and the overrides.
    context: AppContext,
}

impl Default for FastApi {
    fn default() -> Self {
        Self {
            root: ApiRouter::new(),
            title: "fastapi-rust".to_owned(),
            version: "0.1.0".to_owned(),
            context: AppContext::default(),
        }
    }
}

impl FastApi {
    /// Creates an app with no routes, titled `fastapi-rust`, version `0.1.0`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the title shown in the OpenAPI document and the `/docs` page. The
    /// default is `fastapi-rust`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().title("Items API");
    /// ```
    pub fn title(mut self, title: &str) -> Self {
        title.clone_into(&mut self.title);
        self
    }

    /// Sets the API version shown in the OpenAPI document. The default is
    /// `0.1.0`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().version("2.1.0");
    /// ```
    pub fn version(mut self, version: &str) -> Self {
        version.clone_into(&mut self.version);
        self
    }

    /// Shares `value` with every handler that has a
    /// [`State<T>`](crate::State) argument: a connection pool, the
    /// configuration.
    ///
    /// The app keeps one value per type: a second one of the same type
    /// replaces the first. The routes that use it may be added before or
    /// after.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{FastApi, State};
    ///
    /// #[derive(Clone)]
    /// struct PageSize(u32);
    ///
    /// let router = FastApi::new()
    ///     .state(PageSize(20))
    ///     .get("/", |State(size): State<PageSize>| async move { size.0.to_string() })
    ///     .into_router()?;
    /// # Ok::<(), fastapi_rust::BuildError>(())
    /// ```
    pub fn state<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.context.insert_state(value);
        self
    }

    /// Puts `replacement` in the place of the dependency `D`, for every route
    /// and every dependency that uses it: FastAPI's `dependency_overrides`,
    /// for tests.
    ///
    /// `replacement` is any function that could be a dependency and gives the
    /// same type of value; `_` stands for the types of its arguments. The
    /// last one given for `D` is used, and the routes may be added before or
    /// after.
    ///
    /// `D` does not run, so the app does not need the
    /// [`State`](crate::State) it asks for. The OpenAPI document does not
    /// change. A replacement that needs `D` itself, or a dependency that
    /// needs `D`, is a startup error,
    /// [`RouteError::DependencyCycle`](crate::RouteError::DependencyCycle).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Depends, FastApi, HttpError, State, dependency};
    ///
    /// #[derive(Clone)]
    /// struct Database;
    ///
    /// #[dependency]
    /// async fn user(_: State<Database>) -> Result<String, HttpError> {
    ///     Ok("from the database".to_owned())
    /// }
    ///
    /// let app = FastApi::new().get("/me", |Depends(user): Depends<user>| async move { user });
    ///
    /// // In a test, without a database:
    /// let router = app
    ///     .override_dependency::<user, _>(|| async { Ok::<_, HttpError>("ada".to_owned()) })
    ///     .into_router()?;
    /// # Ok::<(), fastapi_rust::BuildError>(())
    /// ```
    pub fn override_dependency<D: Dependency, T: 'static>(
        mut self,
        replacement: impl DependencyFn<T, Value = D::Value>,
    ) -> Self {
        self.context.insert_override::<D, T>(replacement);
        self
    }

    /// Registers a handler for `GET` requests to `path`.
    ///
    /// A path parameter is a whole segment written in braces, as in FastAPI:
    /// `/items/{id}`. See [`PathTemplate`] for the full grammar.
    ///
    /// The route also answers `HEAD` requests: the handler runs and the
    /// response is sent without its body.
    ///
    /// An invalid or clashing route is recorded as an error instead of being
    /// registered; see [Invalid routes](fastapi-rust#invalid-routes).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{FastApi, Json};
    ///
    /// async fn root() -> Json<&'static str> {
    ///     Json("Hello World")
    /// }
    ///
    /// let app = FastApi::new().get("/", root);
    /// ```
    pub fn get<H, T>(mut self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.root = self.root.get(path, handler);
        self
    }

    /// Registers a handler for `POST` requests to `path`.
    ///
    /// Same path rules as [`get`](FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().post("/items", || async { "created" });
    /// ```
    pub fn post<H, T>(mut self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.root = self.root.post(path, handler);
        self
    }

    /// Registers a handler for `PUT` requests to `path`.
    ///
    /// Same path rules as [`get`](FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().put("/items/{id}", || async { "replaced" });
    /// ```
    pub fn put<H, T>(mut self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.root = self.root.put(path, handler);
        self
    }

    /// Registers a handler for `PATCH` requests to `path`.
    ///
    /// Same path rules as [`get`](FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().patch("/items/{id}", || async { "updated" });
    /// ```
    pub fn patch<H, T>(mut self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.root = self.root.patch(path, handler);
        self
    }

    /// Registers a handler for `DELETE` requests to `path`.
    ///
    /// Same path rules as [`get`](FastApi::get).
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let app = FastApi::new().delete("/items/{id}", || async { "deleted" });
    /// ```
    pub fn delete<H, T>(mut self, path: &str, handler: H) -> Self
    where
        H: Endpoint<T>,
        T: 'static,
    {
        self.root = self.root.delete(path, handler);
        self
    }

    /// Registers a route declared on its handler with a route attribute:
    /// [`get`](crate::get), [`post`](crate::post), [`put`](crate::put),
    /// [`patch`](crate::patch) or [`delete`](crate::delete).
    ///
    /// Name the route by its handler's name. It answers as the call written by
    /// hand does (`get("/items/{id}", read_item)`), under the same rules and
    /// with the same errors. It also documents what a closure cannot say: a
    /// summary and an operation id from the function's name, its doc comment
    /// as the description, and the options of the attribute; see [`Route`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{FastApi, Path, get};
    ///
    /// #[get("/items/{id}")]
    /// async fn read_item(Path(id): Path<u32>) -> String {
    ///     format!("item {id}")
    /// }
    ///
    /// let app = FastApi::new().add_route::<read_item>();
    /// ```
    pub fn add_route<R: Route>(mut self) -> Self {
        self.root = self.root.add_route::<R>();
        self
    }

    /// Adds the routes of `router`, with its prefix, its tags and its
    /// dependencies; see [`ApiRouter`].
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{ApiRouter, FastApi};
    ///
    /// let users = ApiRouter::new()
    ///     .prefix("/users")
    ///     .get("", || async { "everybody" });
    ///
    /// let app = FastApi::new().include_router(users);
    /// ```
    pub fn include_router(mut self, router: ApiRouter) -> Self {
        self.root = self.root.include_router(router);
        self
    }

    /// Runs the dependency `D` before the handler of every route of the app,
    /// before any other; see [`ApiRouter::depends`]. It does not run for
    /// `/docs`, `/openapi.json` or a request no route answers.
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::http::StatusCode;
    /// use fastapi_rust::{FastApi, HttpError, dependency};
    ///
    /// #[dependency]
    /// async fn signed_in() -> Result<(), HttpError> {
    ///     Err(HttpError::new(StatusCode::UNAUTHORIZED, "Not authenticated"))
    /// }
    ///
    /// let app = FastApi::new().depends::<signed_in>();
    /// ```
    pub fn depends<D: Dependency>(mut self) -> Self {
        self.root = self.root.depends::<D>();
        self
    }

    /// Converts the app into the `axum` router it is built on, with
    /// `/openapi.json` and `/docs` added.
    ///
    /// The OpenAPI document and the `/docs` page are built and serialized
    /// here, once; every request to them gets the same cached bytes.
    ///
    /// Use it to send requests to the app in tests without opening a socket,
    /// or to mount the app inside a larger `axum` application. The `/docs` page
    /// asks for `/openapi.json` at the root, so it only works when the app is
    /// mounted at the root, not nested under a prefix.
    ///
    /// Mount it at the root or under a prefix without parameters
    /// (`nest("/api", router)`). Under a prefix that has parameters of its
    /// own (`nest("/tenants/{tenant}", router)`), `axum` hands them to the
    /// inner routes too, and every route that reads [`Path`](crate::Path)
    /// answers `500`; see [Nesting](crate::Path#nesting).
    ///
    /// # Errors
    ///
    /// Returns a [`BuildError`] holding every [`RouteError`] recorded while
    /// routes were registered, then those of the state and the dependencies
    /// the accepted routes need.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::FastApi;
    ///
    /// let router: axum::Router = FastApi::new()
    ///     .get("/", || async { "Hello World" })
    ///     .into_router()?;
    /// # Ok::<(), fastapi_rust::BuildError>(())
    /// ```
    pub fn into_router(self) -> Result<Router, BuildError> {
        let mut assembly = Assembly::default();
        for flat in self.root.flatten() {
            match flat {
                Ok(route) => assembly.add(route),
                Err(error) => assembly.errors.push(error),
            }
        }
        assembly.check_operation_ids();
        assembly.check_wirings(&self.context);
        if !assembly.errors.is_empty() {
            return Err(BuildError::new(assembly.errors));
        }
        // Set once: nothing else has it before the app is a router.
        let _ = assembly.shared.set(self.context);
        let document = openapi::document(
            &self.title,
            &self.version,
            &assembly.registry,
            &assembly.operations,
            &assembly.published.schemas(),
        );
        let body = Bytes::from(document.to_string());
        let serve_document = move || {
            let body = body.clone();
            async move {
                (
                    [(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("application/json"),
                    )],
                    body,
                )
            }
        };
        let templates = assembly
            .registry
            .routes()
            .map(|(template, _)| template.clone());
        let own = [OPENAPI_PATH, DOCS_PATH].map(PathTemplate::parse);
        let redirects = Arc::new(Redirects::new(
            templates.chain(own.into_iter().flatten()).collect(),
        ));
        let page = Bytes::from(docs::page(&self.title));
        let serve_page = move || {
            let page = page.clone();
            async move {
                (
                    [(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("text/html; charset=utf-8"),
                    )],
                    page,
                )
            }
        };
        Ok(assembly
            .router
            .route(OPENAPI_PATH, routing::get(serve_document))
            .route(DOCS_PATH, routing::get(serve_page))
            .fallback(move |request: Request| {
                let redirect = redirects.answer(&request);
                async move {
                    redirect.unwrap_or_else(|| {
                        detail_only(StatusCode::NOT_FOUND, NOT_FOUND_BODY).into_response()
                    })
                }
            })
            .method_not_allowed_fallback(|| async {
                detail_only(StatusCode::METHOD_NOT_ALLOWED, METHOD_NOT_ALLOWED_BODY)
            }))
    }

    /// Listens on `addr` and serves requests until the process stops.
    ///
    /// # Errors
    ///
    /// - [`ServeError::Build`] if the app has invalid routes. This is checked
    ///   first, so nothing is bound.
    /// - [`ServeError::Io`] if `addr` cannot be bound (for example, when the
    ///   port is already in use) or if the server stops because of an I/O
    ///   failure.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use fastapi_rust::{FastApi, ServeError};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), ServeError> {
    ///     FastApi::new()
    ///         .get("/", || async { "Hello World" })
    ///         .serve("127.0.0.1:8000")
    ///         .await
    /// }
    /// ```
    pub async fn serve(self, addr: impl ToSocketAddrs) -> Result<(), ServeError> {
        let router = self.into_router()?;
        let listener = TcpListener::bind(addr).await?;
        axum::serve(listener, router).await?;
        Ok(())
    }
}

/// An app being put together: what the routes accepted so far amount to.
#[derive(Default)]
struct Assembly {
    /// Holds only the routes the registry accepted, so `axum` never sees a
    /// route it would panic on.
    router: Router,
    registry: RouteRegistry,
    /// The operation of every documented route, keyed by path text and method.
    operations: HashMap<(String, Method), Operation>,
    errors: Vec<RouteError>,
    /// The named schemas of every accepted route, merged.
    definitions: Definitions,
    /// The same for the documented ones.
    published: Definitions,
    /// What every accepted route needs from the app, in the order they were
    /// added.
    wirings: Vec<(Method, PathTemplate, Wiring)>,
    /// The `operationId` of every documented route that has one, and whether
    /// it was given.
    ids: Vec<(Method, String, String, bool)>,
    /// The state and the overrides once the app is a router, for the routes
    /// that use them.
    shared: SharedContext,
}

impl Assembly {
    /// Forwards the route to `axum` if fastapi-rust accepts it, otherwise
    /// records why not.
    fn add(&mut self, route: FlatRoute) {
        match self.accept(&route) {
            Ok((template, wiring)) => {
                let context = wiring.uses_context().then(|| Arc::clone(&self.shared));
                let method = route.method;
                let method_router = (route.mounted)(Mount {
                    method,
                    context,
                    dependencies: route.dependencies.into(),
                });
                self.router = std::mem::take(&mut self.router).route(&route.path, method_router);
                self.wirings.push((method, template, wiring));
            }
            Err(errors) => self.errors.extend(errors),
        }
    }

    /// Refuses an `operation_id` that is also the id of another documented
    /// route. Two derived ids that coincide are let be, as FastAPI does.
    fn check_operation_ids(&mut self) {
        let mut seen: HashMap<String, bool> = HashMap::new();
        for (method, path, operation_id, explicit) in std::mem::take(&mut self.ids) {
            match seen.get_mut(&operation_id) {
                Some(given) if *given || explicit => {
                    self.errors.push(RouteError::DuplicateOperationId {
                        method,
                        path,
                        operation_id,
                    });
                }
                Some(_) => {}
                None => {
                    seen.insert(operation_id, explicit);
                }
            }
        }
    }

    /// What is wrong with what the accepted routes need, once the overrides
    /// are in place.
    fn check_wirings(&mut self, context: &AppContext) {
        let errors = &mut self.errors;
        for (method, template, wiring) in std::mem::take(&mut self.wirings) {
            let route = RouteInfo::new(method, &template);
            let path = template.to_string();
            let needs = wiring.needs(|id| context.override_wiring(id, &route));
            if let Some(error) = needs.error {
                errors.push(RouteError::InvalidHandler {
                    method,
                    path,
                    error,
                });
                continue;
            }
            if let Some(dependencies) = needs.cycle {
                errors.push(RouteError::DependencyCycle {
                    method,
                    path: path.clone(),
                    dependencies,
                });
            }
            let missing = needs.states.into_iter();
            let missing = missing.filter(|state| !context.has_state(state.id));
            errors.extend(missing.map(|state| RouteError::MissingState {
                method,
                path: path.clone(),
                type_name: state.name,
            }));
        }
    }

    /// Parses `path`, describes the handler's operation and adds the route to
    /// the registry, giving what the route needs, or says why it cannot be.
    ///
    /// The handler is described and its named schemas checked (alone and
    /// against those of the routes accepted before) before the route is
    /// registered, so a rejected route leaves the registry and the merged
    /// schemas unchanged. A route has several errors only when its schemas
    /// have several problems.
    fn accept(&mut self, flat: &FlatRoute) -> Result<(PathTemplate, Wiring), Vec<RouteError>> {
        self.accept_route(flat).map_err(|error| vec![error])?
    }

    /// `accept`, with every error but the schema problems as `Err`; those
    /// are the inner `Result`.
    #[allow(clippy::type_complexity)]
    fn accept_route(
        &mut self,
        flat: &FlatRoute,
    ) -> Result<Result<(PathTemplate, Wiring), Vec<RouteError>>, RouteError> {
        let (method, path) = (flat.method, flat.path.as_str());
        let template = router::template_of(flat).map_err(|error| RouteError::InvalidPath {
            method,
            path: path.to_owned(),
            error,
        })?;
        if path == OPENAPI_PATH || path == DOCS_PATH {
            return Err(RouteError::ReservedPath {
                method,
                path: path.to_owned(),
            });
        }
        let route = RouteInfo::new(method, &template);
        let mut operation = Operation::default();
        let inherited = flat.dependencies.iter();
        inherited
            .map(|dependency| dependency.describe)
            .chain([flat.describe])
            .try_for_each(|describe| describe(&route, &mut operation))
            .and_then(|()| operation.check_responses())
            .map_err(|error| RouteError::InvalidHandler {
                method,
                path: path.to_owned(),
                error,
            })?;
        let mut referred = Vec::new();
        definitions::references_in(&operation.to_value(), &mut referred);
        let mut problems = operation.definitions().problems_with(referred);
        // A name can clash inside the route and with an earlier route too:
        // one error for it.
        for conflict in self.definitions.conflicts_with(operation.definitions()) {
            if !problems.contains(&conflict) {
                problems.push(conflict);
            }
        }
        if !problems.is_empty() {
            return Ok(Err(problems
                .into_iter()
                .map(|error| RouteError::InvalidSchema {
                    method,
                    path: path.to_owned(),
                    error,
                })
                .collect()));
        }
        operation.complete(&route);
        let text = template.to_string();
        let accepted = template.clone();
        self.registry
            .register(method, template)
            .map_err(|error| match error {
                RegistryError::DuplicateRoute { .. } => RouteError::DuplicateRoute {
                    method,
                    path: path.to_owned(),
                },
                RegistryError::ConflictingParamNames { existing, .. } => {
                    RouteError::ConflictingParamNames {
                        method,
                        path: path.to_owned(),
                        existing,
                    }
                }
            })?;
        let definitions = operation.take_definitions();
        let wiring = operation.take_wiring();
        if !flat.hidden {
            self.published.absorb(definitions.clone());
            operation.document(flat.documentation.clone());
            if let Some(id) = &flat.documentation.operation_id {
                self.ids
                    .push((method, text.clone(), id.clone(), flat.explicit_id));
            }
            self.operations.insert((text, method), operation);
        }
        self.definitions.absorb(definitions);
        Ok(Ok((accepted, wiring)))
    }
}

/// The body FastAPI answers an unknown path with.
const NOT_FOUND_BODY: &str = r#"{"detail":"Not Found"}"#;
/// The body FastAPI answers a method the path does not have with.
const METHOD_NOT_ALLOWED_BODY: &str = r#"{"detail":"Method Not Allowed"}"#;

/// An error answer the router gives by itself, in the `{"detail": ...}` form
/// of every other error, so a client parses one format. `axum` adds the
/// `Allow` header of a `405` afterwards.
fn detail_only(status: StatusCode, body: &'static str) -> impl IntoResponse {
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        body,
    )
}
