//! The handlers RastApi accepts: `axum` handlers whose arguments and return
//! type all describe themselves.

use std::future::Future;

use axum::handler::Handler;

use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};
use crate::response::OperationOutput;

/// A handler RastApi can register and document.
///
/// It is implemented for the same functions as `axum`'s [`Handler`] (async
/// functions and closures of up to 16 arguments), with two more
/// requirements: every argument implements [`OperationInput`], and the
/// return type implements [`OperationOutput`]. `T` is the same marker type
/// `axum` uses to tell function shapes apart; it is inferred and never
/// written by hand.
///
/// A return type that cannot document itself, such as a response type from
/// another crate, is accepted once wrapped in
/// [`Undocumented`](crate::Undocumented).
///
/// # Examples
///
/// ```
/// use axum::http::HeaderMap;
/// use rastapi::{Endpoint, RastApi};
///
/// async fn count_headers(headers: HeaderMap) -> String {
///     headers.len().to_string()
/// }
///
/// fn register<H: Endpoint<T>, T: 'static>(handler: H) -> RastApi {
///     RastApi::new().get("/headers", handler)
/// }
///
/// let app = register(count_headers);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a RastApi handler",
    label = "not a RastApi handler",
    note = "every argument of a RastApi handler must implement `OperationInput`, and its return type `OperationOutput`",
    note = "a return type that cannot document itself, such as `impl IntoResponse` or a response type of another crate, is accepted once wrapped in `rastapi::Undocumented<T>`"
)]
pub trait Endpoint<T>: Handler<T, ()> {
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
    /// use rastapi::{Endpoint, Method, Operation, OperationError, Path, PathTemplate, RouteInfo};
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
}

impl<F, Fut> Endpoint<((),)> for F
where
    F: Handler<((),), ()> + FnOnce() -> Fut,
    Fut: Future,
    Fut::Output: OperationOutput,
{
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        <Fut::Output as OperationOutput>::describe(route, operation)
    }
}

/// Implements `Endpoint` for functions of one argument per listed type, with
/// `axum`'s marker `(M, T1, .., Tn)`.
macro_rules! impl_endpoint {
    ($($ty:ident),+) => {
        impl<F, Fut, M, $($ty,)+> Endpoint<(M, $($ty,)+)> for F
        where
            F: Handler<(M, $($ty,)+), ()> + FnOnce($($ty,)+) -> Fut,
            Fut: Future,
            Fut::Output: OperationOutput,
            $($ty: OperationInput,)+
        {
            fn describe(
                route: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                $($ty::describe(route, operation)?;)+
                <Fut::Output as OperationOutput>::describe(route, operation)
            }
        }
    };
}

impl_endpoint!(T1);
impl_endpoint!(T1, T2);
impl_endpoint!(T1, T2, T3);
impl_endpoint!(T1, T2, T3, T4);
impl_endpoint!(T1, T2, T3, T4, T5);
impl_endpoint!(T1, T2, T3, T4, T5, T6);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
impl_endpoint!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
impl_endpoint!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15
);
impl_endpoint!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16
);
