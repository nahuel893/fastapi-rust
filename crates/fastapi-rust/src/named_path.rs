//! Path parameters read by name: `NamedPath<T>`.
//!
//! [`Path`](crate::Path) reads every parameter of the route, in order, so a
//! dependency that uses it fits only the routes with those parameters.
//! `NamedPath<T>` reads the ones its fields name, as `Query` and `Header` do,
//! with the reading and the errors of [`params`].

use std::borrow::Cow;
use std::cell::RefCell;

use axum::extract::rejection::RawPathParamsRejection;
use axum::extract::{FromRequestParts, RawPathParams};
use axum::http::request::Parts;

use crate::operation::{Operation, OperationError, OperationInput, ParameterLocation, RouteInfo};
use crate::params::{self, ParamSource, Params, RawParam};
use crate::path::{PathRejection, decoded_segments};

/// Path parameters by name, for a dependency that several routes share.
///
/// `T` is a named group of parameters, a type that implements [`Params`]. The
/// route may have others: a dependency of a router on `/orgs/{org}` reads
/// `org` in `/orgs/{org}/users/{id}` too, where [`Path`](crate::Path) would
/// ask for both.
///
/// When the app is built, a name the route does not have is an error
/// ([`OperationError::UnknownPathParameter`]), and so is a field that is
/// optional, repeated or has a default
/// ([`OperationError::PathParameterNotRequired`]): a path parameter is always
/// there, once.
///
/// # Examples
///
/// ```
/// use axum::http::StatusCode;
/// use fastapi_rust::{ApiRouter, FastApi, Field, HttpError, NamedPath, ParamValues, Params, Path};
/// use fastapi_rust::dependency;
///
/// struct Org(String);
///
/// impl Params for Org {
///     type Values = (String,);
///
///     fn fields() -> <Self::Values as ParamValues>::Fields {
///         (Field::new("org"),)
///     }
///
///     fn from_values((org,): Self::Values) -> Self {
///         Self(org)
///     }
/// }
///
/// #[dependency]
/// async fn member(NamedPath(Org(org)): NamedPath<Org>) -> Result<(), HttpError> {
///     if org == "acme" {
///         Ok(())
///     } else {
///         Err(HttpError::new(StatusCode::FORBIDDEN, "Not a member"))
///     }
/// }
///
/// let orgs = ApiRouter::new()
///     .prefix("/orgs/{org}")
///     .depends::<member>()
///     .get("/users/{id}", |Path((_, id)): Path<(String, u32)>| async move { id.to_string() });
///
/// let router = FastApi::new().include_router(orgs).into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NamedPath<T>(pub T);

impl<T: Params> OperationInput for NamedPath<T> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.with_path_names(route, |operation| {
            params::describe::<T>(ParameterLocation::Path, operation)
        })
    }
}

/// The path parameters of a request.
struct PathSource<'p> {
    pairs: Vec<(&'p str, RawParam<'p>)>,
    /// A name that was asked for and is not in the route.
    absent: RefCell<Option<String>>,
}

impl ParamSource for PathSource<'_> {
    fn location(&self) -> ParameterLocation {
        ParameterLocation::Path
    }

    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>> {
        let found = self.pairs.iter().find(|(found, _)| *found == name);
        if found.is_none() {
            self.absent
                .borrow_mut()
                .get_or_insert_with(|| name.to_owned());
        }
        found.map(|(_, value)| value.clone()).into_iter()
    }
}

fn read<T: Params>(pairs: Vec<(&str, RawParam<'_>)>) -> Result<T, PathRejection> {
    let source = PathSource {
        pairs,
        absent: RefCell::new(None),
    };
    let read = params::extract(&source);
    match source.absent.into_inner() {
        Some(name) => Err(PathRejection::UnknownParameter { name }),
        None => read.map_err(PathRejection::Invalid),
    }
}

impl<S: Send + Sync, T: Params + Send> FromRequestParts<S> for NamedPath<T> {
    type Rejection = PathRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match RawPathParams::from_request_parts(parts, state).await {
            Ok(params) => read(
                params
                    .iter()
                    .map(|(name, value)| (name, RawParam::Text(Cow::Borrowed(value))))
                    .collect(),
            ),
            Err(RawPathParamsRejection::InvalidUtf8InPathParam(_)) => {
                let segments = decoded_segments(parts)?.into_iter();
                read(
                    segments
                        .map(|(name, value)| match value {
                            Ok(text) => (name, RawParam::Text(Cow::Owned(text))),
                            Err(raw) => (name, RawParam::NotUnicode(Cow::Borrowed(raw))),
                        })
                        .collect(),
                )
            }
            // No parameters at all: the handler is not behind a router.
            Err(_) => read(Vec::new()),
        }
        .map(NamedPath)
    }
}
