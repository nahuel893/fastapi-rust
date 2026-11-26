//! The handlers RastApi accepts: `axum` handlers whose arguments all
//! describe themselves.

use std::future::Future;

use axum::handler::Handler;

use crate::operation::{Operation, OperationError, OperationInput, RouteInfo};

/// A handler RastApi can register and document.
///
/// It is implemented for the same functions as `axum`'s [`Handler`] (async
/// functions and closures of up to 16 arguments), with one more requirement:
/// every argument implements [`OperationInput`]. `T` is the same marker type
/// `axum` uses to tell function shapes apart; it is inferred and never
/// written by hand.
///
/// The return type is not constrained beyond `axum`'s `IntoResponse`.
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
pub trait Endpoint<T>: Handler<T, ()> {
    /// Asks every argument, in order, to describe itself to `operation`.
    ///
    /// # Errors
    ///
    /// Returns the first [`OperationError`] an argument reports.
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
    /// # Ok::<(), OperationError>(())
    /// ```
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
}

impl<F, Fut> Endpoint<((),)> for F
where
    F: Handler<((),), ()> + FnOnce() -> Fut,
{
    fn describe(_: &RouteInfo<'_>, _: &mut Operation) -> Result<(), OperationError> {
        Ok(())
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
            $($ty: OperationInput,)+
        {
            fn describe(
                route: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                $($ty::describe(route, operation)?;)+
                Ok(())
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
