//! Dependencies: what a handler asks for with [`Depends`], FastAPI's
//! `Depends`.

use std::future::Future;
use std::ops::ControlFlow;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use crate::collect::{Rejections, Slot};
use crate::context::RequestContext;
use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::response::{OperationOutput, internal_server_error};
use crate::validation::ValidationError;

/// Something handlers and other dependencies ask for with [`Depends`]: a
/// database transaction, the authenticated user.
///
/// `#[dependency]` writes this from an `async fn`, by handing both methods to
/// [`DependencyFn`]; write it by hand to do the same without the macro.
///
/// # Examples
///
/// ```
/// use axum::http::request::Parts;
/// use axum::response::Response;
/// use fastapi_rust::{
///     Dependency, DependencyFn, Depends, FastApi, HttpError, Json, Operation, OperationError,
///     RouteInfo,
/// };
///
/// async fn answer() -> Result<u32, HttpError> {
///     Ok(42)
/// }
///
/// struct Answer;
///
/// impl Dependency for Answer {
///     type Value = u32;
///
///     fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
///         DependencyFn::describe(&answer, route, operation)
///     }
///
///     async fn resolve(parts: &mut Parts) -> Result<u32, Response> {
///         DependencyFn::call(answer, parts).await
///     }
/// }
///
/// let router = FastApi::new()
///     .get("/", |Depends(answer): Depends<Answer>| async move { Json(answer) })
///     .into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a dependency",
    label = "not declared with `#[dependency]`",
    note = "`Depends` takes the name of a function annotated with `#[dependency]`, as in `Depends(db): Depends<db>`, not the type it returns"
)]
pub trait Dependency: 'static {
    /// What the dependency gives. Every argument that asks for it gets a
    /// clone, so a value that must be shared goes behind an `Arc`.
    type Value: Clone + Send + 'static;

    /// Asks every argument to describe itself, then the error, as
    /// [`DependencyFn::describe`] does.
    ///
    /// # Errors
    ///
    /// The [`OperationError`] of the argument or of the error that could not
    /// be described; the route is then rejected.
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;

    /// Makes the value, or gives the answer to send instead.
    ///
    /// An answer that carries a [`ValidationError`] in its extensions says
    /// that arguments were rejected: it is joined with the other ones of the
    /// request in one `422`. Any other ends the request. It runs at most
    /// once per request, unless its arguments were rejected.
    fn resolve(parts: &mut Parts) -> impl Future<Output = Result<Self::Value, Response>> + Send;
}

/// What a dependency returns: a `Result` with its value, or with the error
/// to answer.
///
/// The error is any response that documents itself, as in a handler:
/// [`HttpError`](crate::HttpError), [`StatusError`](crate::StatusError) or
/// one of your own.
#[diagnostic::on_unimplemented(
    message = "a dependency must return a `Result`, not `{Self}`",
    label = "not a `Result`",
    note = "wrap the value in `Ok`, as in `async fn page() -> Result<Page, HttpError> {{ Ok(Page) }}`"
)]
pub trait DependencyResult {
    /// The value of the dependency.
    type Value: Clone + Send + 'static;
    /// The error it answers when it cannot make one.
    type Error: IntoResponse + OperationOutput;

    /// The `Result` itself.
    ///
    /// # Errors
    ///
    /// The error of the dependency.
    fn into_result(self) -> Result<Self::Value, Self::Error>;
}

impl<V, E> DependencyResult for Result<V, E>
where
    V: Clone + Send + 'static,
    E: IntoResponse + OperationOutput,
{
    type Value = V;
    type Error = E;

    fn into_result(self) -> Result<V, E> {
        self
    }
}

/// An async function or closure that can be a dependency: up to 16
/// arguments, each one an extractor that does not read the body, and a
/// `Result`.
///
/// It is to [`Dependency`] what [`Endpoint`](crate::Endpoint) is to a route.
/// `T` tells function shapes apart; it is inferred.
///
/// The arguments are read as a handler's are: its own dependencies first,
/// then the others, in order. When any is rejected the function does not run.
///
/// Reading the body does not compile:
///
/// ```compile_fail
/// use fastapi_rust::{DependencyFn, HttpError, Json};
///
/// fn check<T>(_: impl DependencyFn<T>) {}
///
/// check(|Json(n): Json<u32>| async move { Ok::<_, HttpError>(n) });
/// ```
///
/// The same function with a query parameter does:
///
/// ```
/// use fastapi_rust::{DependencyFn, HttpError, Path};
///
/// fn check<T>(_: impl DependencyFn<T>) {}
///
/// check(|Path(n): Path<u32>| async move { Ok::<_, HttpError>(n) });
/// ```
///
/// Nor does a value that is not in a `Result`:
///
/// ```compile_fail
/// use fastapi_rust::{DependencyFn, HttpError};
///
/// fn check<T>(_: impl DependencyFn<T>) {}
///
/// check(|| async { 1 });
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a dependency",
    label = "not a dependency function",
    note = "a dependency is an async function or closure, `Clone + Send + Sync + 'static`, that returns a `Result` whose value is `Clone + Send + 'static`",
    note = "every argument must implement `OperationInput` and be an extractor that does not read the body: `Json` is not one"
)]
pub trait DependencyFn<T>: Clone + Send + Sync + Sized + 'static {
    /// The value it gives.
    type Value: Clone + Send + 'static;

    /// Asks every argument, in order, to describe itself to `operation`,
    /// then the error.
    ///
    /// # Errors
    ///
    /// The first [`OperationError`] an argument or the error reports.
    fn describe(
        &self,
        route: &RouteInfo<'_>,
        operation: &mut Operation,
    ) -> Result<(), OperationError>;

    /// Reads the arguments from `parts` and calls the function.
    ///
    /// The error side is the answer [`Dependency::resolve`] describes.
    fn call(self, parts: &mut Parts) -> impl Future<Output = Result<Self::Value, Response>> + Send;
}

/// The answer for an error the function returned. It ends the request, even
/// when it is a `ValidationError`: only rejected arguments are joined.
fn returned(error: impl IntoResponse) -> Response {
    let mut response = error.into_response();
    response.extensions_mut().remove::<ValidationError>();
    response
}

/// Implements `DependencyFn` for functions of the arguments listed.
macro_rules! impl_dependency_fn {
    ($($ty:ident),*) => {
        #[allow(non_snake_case)]
        impl<F, Fut, $($ty,)*> DependencyFn<($($ty,)*)> for F
        where
            F: FnOnce($($ty,)*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future + Send,
            Fut::Output: DependencyResult,
            $($ty: FromRequestParts<()> + OperationInput + Send,)*
        {
            type Value = <Fut::Output as DependencyResult>::Value;

            #[allow(unused_variables)]
            fn describe(
                &self,
                route: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                $($ty::describe(route, operation)?;)*
                operation.describe_dependency_error(|operation| {
                    <<Fut::Output as DependencyResult>::Error as OperationOutput>::describe(
                        route, operation,
                    )
                })
            }

            // Without arguments there is nothing to read or to reject.
            #[allow(unused_mut, unused_variables, unreachable_patterns, irrefutable_let_patterns)]
            async fn call(self, parts: &mut Parts) -> Result<Self::Value, Response> {
                let mut rejections = Rejections::default();
                $(let mut $ty = keep!(rejections, first $ty, parts, Err);)*
                $(keep!(rejections, $ty = $ty::from_request_parts(parts, &()), Err);)*
                let ($(Slot::Value($ty),)*) = ($($ty,)*) else {
                    return Err(rejections.finish().unwrap_or_else(internal_server_error));
                };
                drop(rejections);
                self($($ty,)*).await.into_result().map_err(returned)
            }
        }
    };
}

impl_dependency_fn!();
impl_dependency_fn!(T1);
impl_dependency_fn!(T1, T2);
impl_dependency_fn!(T1, T2, T3);
impl_dependency_fn!(T1, T2, T3, T4);
impl_dependency_fn!(T1, T2, T3, T4, T5);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
impl_dependency_fn!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
impl_dependency_fn!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15
);
impl_dependency_fn!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16
);

/// Asks for the value of a [`Dependency`], in a handler or in another
/// dependency: FastAPI's `Depends`.
///
/// `D` is the name of a function annotated with `#[dependency]`, as in
/// `Depends(db): Depends<db>`.
///
/// # When it runs
///
/// - The dependencies of a function are resolved first, in order, each one
///   after its own; then the other arguments are read.
/// - A dependency runs once per request. Every argument that asks for it,
///   in the handler or in other dependencies, gets a clone of its value.
/// - When one of its arguments is rejected it does not run, and the errors
///   join those of the other arguments in one `422`.
/// - When it returns an error, that error is the answer: nothing after it is
///   read.
///
/// # What it documents
///
/// The parameters of the dependency, and of the ones it uses, are parameters
/// of the route, and so are its typed errors. A parameter that two of them
/// read is listed once; if they describe it differently, the route is
/// rejected with
/// [`OperationError::ConflictingParameter`].
///
/// # Cycles
///
/// Two dependencies that need each other do not compile:
///
/// ```compile_fail
/// use fastapi_rust::{Depends, HttpError, dependency};
///
/// #[dependency]
/// async fn first(_: Depends<second>) -> Result<u32, HttpError> {
///     Ok(1)
/// }
///
/// #[dependency]
/// async fn second(_: Depends<first>) -> Result<u32, HttpError> {
///     Ok(2)
/// }
/// ```
///
/// # Examples
///
/// A user found by a header, and a route that needs one:
///
/// ```
/// use fastapi_rust::{
///     Depends, FastApi, Field, Header, HttpError, ParamValues, Params, State, StatusError,
///     dependency, get,
/// };
///
/// struct Token(String);
///
/// impl Params for Token {
///     type Values = (String,);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("x-token"),)
///     }
///
///     fn from_values((token,): Self::Values) -> Self {
///         Self(token)
///     }
/// }
///
/// #[derive(Clone)]
/// struct Secret(&'static str);
///
/// #[dependency]
/// async fn current_user(
///     Header(token): Header<Token>,
///     State(secret): State<Secret>,
/// ) -> Result<String, StatusError<401>> {
///     if token.0 == secret.0 {
///         Ok("ada".to_owned())
///     } else {
///         Err(StatusError::new("Invalid token"))
///     }
/// }
///
/// #[get("/me")]
/// async fn me(Depends(user): Depends<current_user>) -> String {
///     user
/// }
///
/// let app = FastApi::new().state(Secret("s3cret")).add_route::<me>();
///
/// // In a test, without a token or a secret:
/// let router = FastApi::new()
///     .add_route::<me>()
///     .override_dependency::<current_user, _>(|| async {
///         Ok::<_, HttpError>("test".to_owned())
///     })
///     .into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
pub struct Depends<D: Dependency>(pub D::Value);

impl<D: Dependency> OperationInput for Depends<D> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        if operation.wiring_mut().enter::<D>() {
            D::describe(route, operation)?;
            operation.wiring_mut().leave();
        }
        Ok(())
    }

    async fn resolve_first(parts: &mut Parts) -> Option<Result<Self, Response>> {
        Some(Self::from_request_parts(parts, &()).await)
    }
}

impl<D: Dependency> FromRequestParts<()> for Depends<D> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, (): &()) -> Result<Self, Response> {
        let Some(context) = RequestContext::of(parts) else {
            return Err(internal_server_error());
        };
        if let Some(value) = context.resolved::<D>() {
            return Ok(Self(value));
        }
        // Not boxed: that is why a cycle of dependencies does not compile.
        let value = match context.overridden::<D>(parts).await {
            Some(value) => value?,
            None => D::resolve(parts).await?,
        };
        context.keep::<D>(value.clone());
        Ok(Self(value))
    }
}
