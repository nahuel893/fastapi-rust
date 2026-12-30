//! The handlers fastapi-rust accepts: `axum` handlers whose arguments and return
//! type all describe themselves.

use std::future::Future;
use std::ops::ControlFlow;

use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::response::{IntoResponse, Response};

use crate::collect::{Rejections, Slot};
use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::response::{OperationOutput, internal_server_error, raised};

/// A handler fastapi-rust can register and document.
///
/// It is implemented for the same functions as `axum`'s
/// [`Handler`](axum::handler::Handler) (async functions and closures of up
/// to 16 arguments, every argument an `axum` extractor, the last one free to
/// read the body), with two more requirements: every argument implements
/// [`OperationInput`], and the return type implements [`OperationOutput`].
/// `T` is the same marker type `axum` uses to tell function shapes apart; it
/// is inferred and never written by hand.
///
/// # Rejected arguments
///
/// `axum` answers with the rejection of the first argument that fails.
/// fastapi-rust reads the arguments itself, so that one `422` reports every
/// argument that failed validation. It reads the dependencies
/// ([`Depends`](crate::Depends)) first, as FastAPI does, then the others, in
/// order:
///
/// - a rejection that is not a validation error (a `401` of an extractor of
///   yours, the `415` of [`Json`](crate::Json)) is the answer, and the
///   arguments after it are not read;
/// - otherwise every argument is read, the body included, and the
///   [`ValidationError`](crate::ValidationError)s are joined in the order
///   the arguments were read. One alone is answered as its extractor answers
///   it.
///
/// A rejection is a validation error when its response is a `422` that
/// carries a `ValidationError` in its extensions, which is what
/// `ValidationError::into_response` builds; a rejection type of yours joins
/// in by answering with it. A `ValidationError` that the function of a
/// dependency returns is not a rejected argument: it is the answer, alone.
///
/// A return type that cannot document itself, such as a response type from
/// another crate, is accepted once wrapped in
/// [`Undocumented`](crate::Undocumented).
///
/// # Examples
///
/// ```
/// use axum::http::HeaderMap;
/// use fastapi_rust::{Endpoint, FastApi};
///
/// async fn count_headers(headers: HeaderMap) -> String {
///     headers.len().to_string()
/// }
///
/// fn register<H: Endpoint<T>, T: 'static>(handler: H) -> FastApi {
///     FastApi::new().get("/headers", handler)
/// }
///
/// let app = register(count_headers);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a fastapi-rust handler",
    label = "not a fastapi-rust handler",
    note = "a fastapi-rust handler is an async function or closure, `Clone + Send + Sync + 'static`, whose future is `Send`",
    note = "every argument must be an `axum` extractor (only the last one may read the body) and implement `OperationInput`; the return type must implement `IntoResponse` and `OperationOutput`",
    note = "a return type that cannot document itself, such as `impl IntoResponse` or a response type of another crate, is accepted once wrapped in `fastapi_rust::Undocumented<T>`"
)]
pub trait Endpoint<T>: Clone + Send + Sync + Sized + 'static {
    /// Asks every argument, in order, to describe itself to `operation`,
    /// then the return type.
    ///
    /// # Errors
    ///
    /// Returns the first [`OperationError`] an argument or the return type
    /// reports.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Endpoint, Method, Operation, OperationError, Path, PathTemplate, RouteInfo};
    ///
    /// fn describe_with<H: Endpoint<T>, T>(
    ///     _handler: &H,
    ///     route: &RouteInfo<'_>,
    ///     operation: &mut Operation,
    /// ) -> Result<(), OperationError> {
    ///     H::describe(route, operation)
    /// }
    ///
    /// let template = PathTemplate::parse("/items/{id}").unwrap();
    /// let route = RouteInfo::new(Method::Get, &template);
    /// let mut operation = Operation::default();
    /// describe_with(&|Path(id): Path<u32>| async move { id.to_string() }, &route, &mut operation)?;
    ///
    /// assert_eq!(operation.to_value()["parameters"][0]["schema"]["type"], "integer");
    /// assert_eq!(
    ///     operation.to_value()["responses"]["200"]["content"]["text/plain; charset=utf-8"]["schema"]["type"],
    ///     "string",
    /// );
    /// # Ok::<(), OperationError>(())
    /// ```
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;

    /// Reads the arguments from `request` and answers it: with the handler's
    /// response, or with the answer for the
    /// [rejected arguments](Endpoint#rejected-arguments).
    ///
    /// # Examples
    ///
    /// ```
    /// use axum::body::Body;
    /// use axum::extract::Request;
    /// use fastapi_rust::{Endpoint, Path};
    ///
    /// # async fn run() {
    /// let handler = |Path(id): Path<u32>| async move { id.to_string() };
    ///
    /// // No router matched a path parameter: `Path` rejects the request.
    /// let response = handler.call(Request::new(Body::empty())).await;
    ///
    /// assert_eq!(response.status(), 500);
    /// # }
    /// ```
    fn call(self, request: Request) -> impl Future<Output = Response> + Send;

    /// Answers a request that `rejected`, a `422` for the arguments of the
    /// dependencies of its router, refuses already: the arguments are read,
    /// to report theirs too, and the handler does not run.
    #[doc(hidden)]
    fn call_rejected(
        self,
        request: Request,
        rejected: Response,
    ) -> impl Future<Output = Response> + Send {
        drop(request);
        std::future::ready(rejected)
    }
}

/// The response of what a handler gave.
fn answer(output: impl OperationOutput + IntoResponse) -> Response {
    if output.is_raised() {
        raised(output.into_response())
    } else {
        output.into_response()
    }
}

impl<F, Fut> Endpoint<((),)> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future + Send,
    Fut::Output: OperationOutput + IntoResponse,
{
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        <Fut::Output as OperationOutput>::describe(route, operation)
    }

    fn call(self, request: Request) -> impl Future<Output = Response> + Send {
        // Dropped before the handler runs, as `axum` does: the future does
        // not hold the request.
        drop(request);
        async move { answer(self().await) }
    }
}

/// Implements `Endpoint` for functions of one argument per listed type, with
/// `axum`'s marker `(M, T1, .., Tn)`: the types before the `;` are read from
/// the request's parts, the last one from the whole request.
macro_rules! impl_endpoint {
    ($($ty:ident),*; $last:ident) => {
        #[allow(non_snake_case)]
        impl<F, Fut, M, $($ty,)* $last> Endpoint<(M, $($ty,)* $last,)> for F
        where
            F: FnOnce($($ty,)* $last) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future + Send,
            Fut::Output: OperationOutput + IntoResponse,
            $($ty: FromRequestParts<()> + OperationInput + Send,)*
            $last: FromRequest<(), M> + OperationInput + Send,
        {
            fn describe(
                route: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                $($ty::describe(route, operation)?;)*
                $last::describe(route, operation)?;
                <Fut::Output as OperationOutput>::describe(route, operation)
            }

            async fn call(self, request: Request) -> Response {
                let mut rejections = Rejections::default();
                // `$ty` names both the type and the variable holding what
                // the argument gave.
                let (mut parts, body) = request.into_parts();
                $(let mut $ty = keep!(rejections, first $ty, &mut parts, raised);)*
                let mut $last = keep!(rejections, first $last, &mut parts, raised);
                $(keep!(rejections, $ty = $ty::from_request_parts(&mut parts, &()), raised);)*
                let request = Request::from_parts(parts, body);
                keep!(rejections, $last = $last::from_request(request, &()), raised);
                // An argument has no value only after its error was kept, so
                // there is an answer; the `500` is never sent.
                let ($(Slot::Value($ty),)* Slot::Value($last),) = ($($ty,)* $last,) else {
                    return raised(rejections.finish().unwrap_or_else(internal_server_error));
                };
                // Not held by the future while the handler runs.
                drop(rejections);
                answer(self($($ty,)* $last).await)
            }

            // The same reading, in the same order.
            async fn call_rejected(self, request: Request, rejected: Response) -> Response {
                let mut rejections = Rejections::default();
                if let ControlFlow::Break(response) = rejections.reject(rejected) {
                    return raised(response);
                }
                let (mut parts, body) = request.into_parts();
                $(let $ty = keep!(rejections, first $ty, &mut parts, raised);)*
                let $last = keep!(rejections, first $last, &mut parts, raised);
                $(keep!(rejections, drop $ty = $ty::from_request_parts(&mut parts, &()), raised);)*
                let request = Request::from_parts(parts, body);
                keep!(rejections, drop $last = $last::from_request(request, &()), raised);
                raised(rejections.finish().unwrap_or_else(internal_server_error))
            }
        }
    };
}

impl_endpoint!(; T1);
impl_endpoint!(T1; T2);
impl_endpoint!(T1, T2; T3);
impl_endpoint!(T1, T2, T3; T4);
impl_endpoint!(T1, T2, T3, T4; T5);
impl_endpoint!(T1, T2, T3, T4, T5; T6);
impl_endpoint!(T1, T2, T3, T4, T5, T6; T7);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7; T8);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8; T9);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9; T10);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10; T11);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11; T12);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12; T13);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13; T14);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14; T15);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15; T16);
