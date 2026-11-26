//! Typed query parameters: `Query<T>`.
//!
//! `Query<T>` reads the named group of parameters `T` ([`Params`]) from the
//! query string, with the same parsers and errors as `Path`, and documents
//! each parameter in OpenAPI. A request whose parameters do not convert is
//! answered `422` with one error per problem, in declaration order.

use std::borrow::Cow;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use crate::operation::{Operation, OperationError, OperationInput, ParameterLocation, RouteInfo};
use crate::params::{self, ParamSource, Params, RawParam};
use crate::validation::ValidationError;

/// Typed query parameters: the extractor for `?q=rust&limit=25`.
///
/// `T` is a named group of parameters, a type that implements [`Params`].
/// The query string is decoded as a form (`application/x-www-form-urlencoded`,
/// as Starlette does): `+` is a space, `%XX` escapes are decoded, and bytes
/// that are not valid UTF-8 become U+FFFD. Then:
///
/// - a required parameter that is absent is a `missing` error;
/// - a parameter with a default that is absent takes the default;
/// - a parameter sent twice takes the last value, unless it is a `Vec`, which
///   takes every value in order;
/// - a parameter sent with no value (`?limit=` or `?limit`) has the empty text,
///   which is an error for a number and `""` for a `String`;
/// - parameters `T` does not declare are ignored.
///
/// Every problem is reported in one `422` answer ([`ValidationError`]), in
/// declaration order. Several `Query` arguments can share a handler as long as
/// their names do not overlap; an overlap is rejected when the route is
/// registered ([`OperationError::DuplicateParameter`]). Each argument is its
/// own `axum` extractor, and `axum` answers with the first one that rejects:
/// the errors of a later argument (another `Query`, or a `Query` after a
/// `Path`) are not in the same `422`.
///
/// # Examples
///
/// ```
/// use rastapi::{Field, Json, ParamValues, Params, Query, RastApi};
/// use serde_json::{Value, json};
///
/// struct Page {
///     skip: u32,
///     limit: u32,
/// }
///
/// impl Params for Page {
///     type Values = (u32, u32);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("skip").default(0), Field::new("limit").default(10))
///     }
///
///     fn from_values((skip, limit): Self::Values) -> Self {
///         Self { skip, limit }
///     }
/// }
///
/// async fn list_items(Query(page): Query<Page>) -> Json<Value> {
///     Json(json!({"skip": page.skip, "limit": page.limit}))
/// }
///
/// let app = RastApi::new().get("/items", list_items);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Query<T>(pub T);

/// The query string of a request, as a [`ParamSource`].
///
/// It is decoded once, when created, as a form: `+` is a space, `%XX`
/// escapes are decoded, invalid UTF-8 becomes U+FFFD. Its values are
/// therefore always [`RawParam::Text`].
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
///
/// use rastapi::{ParamSource, QuerySource, RawParam};
///
/// let source = QuerySource::new("q=red+shoes&q=caf%C3%A9");
/// let values: Vec<RawParam<'_>> = source.values("q").collect();
///
/// assert_eq!(values, [
///     RawParam::Text(Cow::Borrowed("red shoes")),
///     RawParam::Text(Cow::Borrowed("café")),
/// ]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuerySource<'q> {
    /// Every `(name, value)` pair, decoded, in request order.
    pairs: Vec<(Cow<'q, str>, Cow<'q, str>)>,
}

impl<'q> QuerySource<'q> {
    /// Decodes `query`, the query string without its leading `?`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rastapi::{ParamSource, QuerySource};
    ///
    /// assert_eq!(QuerySource::new("a=1&b").values("b").count(), 1);
    /// assert_eq!(QuerySource::new("").values("a").count(), 0);
    /// ```
    #[must_use]
    pub fn new(query: &'q str) -> Self {
        Self {
            pairs: form_urlencoded::parse(query.as_bytes()).collect(),
        }
    }
}

impl ParamSource for QuerySource<'_> {
    fn location(&self) -> ParameterLocation {
        ParameterLocation::Query
    }

    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
        self.pairs
            .iter()
            .filter(move |(key, _)| key == name)
            .map(|(_, value)| RawParam::Text(Cow::Borrowed(value)))
    }
}

impl<T: Params> OperationInput for Query<T> {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        params::describe::<T>(ParameterLocation::Query, operation)
    }
}

// `T: Send` because the future holds the result; `axum` requires every
// extractor of a handler to be `Send` anyway.
impl<S: Send + Sync, T: Params + Send> FromRequestParts<S> for Query<T> {
    type Rejection = ValidationError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        // No query string is the same as an empty one.
        let source = QuerySource::new(parts.uri.query().unwrap_or_default());
        std::future::ready(params::extract(&source).map(Query))
    }
}
