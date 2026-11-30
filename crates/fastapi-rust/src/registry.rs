//! The route registry: which (method, path) pairs an app has, checked for
//! clashes before any of them reaches `axum`.
//!
//! This is critical algorithm C2 of the design. Its Lean model is
//! `proofs/FastapiRustProofs/Registry.lean`, which follows the functions of this
//! file one by one; keep both in step when changing either.
//!
//! Two templates have the same *shape* when they are equal after erasing
//! parameter names: `/items/{id}` and `/items/{item_id}` do, `/items/{id}` and
//! `/items/all` do not. `axum` treats two routes of the same shape as the same
//! route, so the registry allows one set of parameter names per shape, and
//! each method at most once for it.

use std::fmt;

use crate::path_template::{PathTemplate, Segment};

/// An HTTP method that a route can be registered for.
///
/// The variants are declared in the order the OpenAPI document lists them,
/// and the derived ordering follows it.
///
/// # Examples
///
/// ```
/// use fastapi_rust::Method;
///
/// assert!(Method::Get < Method::Post);
/// assert_eq!(Method::Delete.to_string(), "DELETE");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Method {
    /// `GET`.
    Get,
    /// `PUT`.
    Put,
    /// `POST`.
    Post,
    /// `DELETE`.
    Delete,
    /// `PATCH`.
    Patch,
}

/// The routes of an app, without their handlers.
///
/// It accepts a (method, shape) pair at most once and keeps a single set of
/// parameter names per shape. Its listing is sorted by path text and then by
/// method, so a set of routes that registers without errors gives the same
/// listing whatever order it was registered in.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Method, PathTemplate, RouteRegistry};
///
/// let mut registry = RouteRegistry::new();
/// registry.register(Method::Post, PathTemplate::parse("/items")?)?;
/// registry.register(Method::Get, PathTemplate::parse("/items")?)?;
///
/// let methods: Vec<Method> = registry.routes().map(|(_, method)| method).collect();
/// assert_eq!(methods, [Method::Get, Method::Post]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct RouteRegistry {
    /// Kept sorted by path text, then by method.
    routes: Vec<Route>,
}

#[derive(Debug, Clone)]
struct Route {
    /// The template printed once, used as the sort key.
    text: String,
    template: PathTemplate,
    method: Method,
}

/// Why a route could not be registered.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Method, PathTemplate, RegistryError, RouteRegistry};
///
/// let mut registry = RouteRegistry::new();
/// registry.register(Method::Get, PathTemplate::parse("/items/{id}")?)?;
///
/// let error = registry
///     .register(Method::Delete, PathTemplate::parse("/items/{item_id}")?)
///     .unwrap_err();
///
/// assert_eq!(
///     error,
///     RegistryError::ConflictingParamNames {
///         path: "/items/{item_id}".to_owned(),
///         existing: "/items/{id}".to_owned(),
///     }
/// );
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// This method is already registered for this path.
    DuplicateRoute {
        /// The method.
        method: Method,
        /// The path text.
        path: String,
    },
    /// A path of the same shape is registered with other parameter names.
    ConflictingParamNames {
        /// The path that was rejected.
        path: String,
        /// The registered path it clashes with.
        existing: String,
    },
}

impl RouteRegistry {
    /// Creates an empty registry.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::RouteRegistry;
    ///
    /// let registry = RouteRegistry::new();
    ///
    /// assert_eq!(registry.routes().count(), 0);
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a route.
    ///
    /// # Errors
    ///
    /// - [`RegistryError::ConflictingParamNames`] when a template of the same
    ///   shape is registered, under any method, with other parameter names.
    /// - [`RegistryError::DuplicateRoute`] when `method` is already registered
    ///   for this template.
    ///
    /// On error the registry is left unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, PathTemplate, RegistryError, RouteRegistry};
    ///
    /// let mut registry = RouteRegistry::new();
    /// registry.register(Method::Get, PathTemplate::parse("/")?)?;
    ///
    /// assert_eq!(
    ///     registry.register(Method::Get, PathTemplate::parse("/")?),
    ///     Err(RegistryError::DuplicateRoute {
    ///         method: Method::Get,
    ///         path: "/".to_owned(),
    ///     })
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn register(
        &mut self,
        method: Method,
        template: PathTemplate,
    ) -> Result<(), RegistryError> {
        // Check against every registered route before changing anything.
        for route in &self.routes {
            if same_shape(&route.template, &template) {
                if route.template != template {
                    return Err(RegistryError::ConflictingParamNames {
                        path: template.to_string(),
                        existing: route.text.clone(),
                    });
                }
                if route.method == method {
                    return Err(RegistryError::DuplicateRoute {
                        method,
                        path: route.text.clone(),
                    });
                }
            }
        }

        let text = template.to_string();
        // Insert before the first route that sorts after the new one.
        let position = self
            .routes
            .iter()
            .position(|route| (text.as_str(), method) < (route.text.as_str(), route.method))
            .unwrap_or(self.routes.len());
        self.routes.insert(
            position,
            Route {
                text,
                template,
                method,
            },
        );
        Ok(())
    }

    /// The registered routes, sorted by path text and then by [`Method`]
    /// order.
    ///
    /// # Examples
    ///
    /// ```
    /// use fastapi_rust::{Method, PathTemplate, RouteRegistry};
    ///
    /// let mut registry = RouteRegistry::new();
    /// registry.register(Method::Get, PathTemplate::parse("/b")?)?;
    /// registry.register(Method::Get, PathTemplate::parse("/a")?)?;
    ///
    /// let paths: Vec<String> = registry.routes().map(|(path, _)| path.to_string()).collect();
    /// assert_eq!(paths, ["/a", "/b"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn routes(&self) -> impl Iterator<Item = (&PathTemplate, Method)> {
        self.routes
            .iter()
            .map(|route| (&route.template, route.method))
    }
}

/// True when the templates are equal after erasing parameter names.
fn same_shape(left: &PathTemplate, right: &PathTemplate) -> bool {
    let left = left.segments();
    let right = right.segments();
    if left.len() != right.len() {
        return false;
    }
    for (a, b) in left.iter().zip(right) {
        let same = match (a, b) {
            (Segment::Literal(a), Segment::Literal(b)) => a == b,
            (Segment::Param(_), Segment::Param(_)) => true,
            _ => false,
        };
        if !same {
            return false;
        }
    }
    true
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Get => "GET",
            Self::Put => "PUT",
            Self::Post => "POST",
            Self::Delete => "DELETE",
            Self::Patch => "PATCH",
        })
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateRoute { method, path } => {
                write!(f, "{method} {path} is already registered")
            }
            Self::ConflictingParamNames { path, existing } => write!(
                f,
                "{path} names its parameters differently from the registered \
                 {existing}; use the same names"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}
