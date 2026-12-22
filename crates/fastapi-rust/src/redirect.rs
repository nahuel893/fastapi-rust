//! The redirect of a path with a trailing slash too many, or one too few.
//!
//! A request that no route matches is looked up again with its trailing
//! slash toggled; when that path has a route, the answer is `307` to it, as
//! Starlette does for FastAPI.
//!
//! The choice of the target is critical algorithm C10 of the design. Its
//! Lean model is `proofs/FastapiRustProofs/Redirect.lean`, which proves that a
//! target always has a route, and so is never redirected again.

use axum::extract::{OriginalUri, Request};
use axum::http::uri::Authority;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use crate::path_template::{PathTemplate, Segment};

/// The paths of the app, to look a toggled path up in.
#[derive(Debug)]
pub(crate) struct Redirects {
    templates: Vec<PathTemplate>,
}

impl Redirects {
    pub(crate) fn new(templates: Vec<PathTemplate>) -> Self {
        Self { templates }
    }

    /// The `307` for a request that matched no route, or `None` when its
    /// path has no route with the slash toggled either.
    pub(crate) fn answer(&self, request: &Request) -> Option<Response> {
        let has_route = |path: &str| {
            self.templates
                .iter()
                .any(|template| matches(template, path))
        };
        if !has_route(&toggled(request.uri().path())?) {
            return None;
        }
        // Inside `Router::nest` the request's URI has lost the prefix.
        let sent = request
            .extensions()
            .get::<OriginalUri>()
            .map_or(request.uri(), |OriginalUri(uri)| uri);
        let location = HeaderValue::try_from(location(sent, request)?).ok()?;
        Some(
            (
                StatusCode::TEMPORARY_REDIRECT,
                [(header::LOCATION, location)],
            )
                .into_response(),
        )
    }
}

/// `path` without its trailing slashes, or with one when it has none.
/// `None` for a path of slashes only, which has no other form.
fn toggled(path: &str) -> Option<String> {
    match path.trim_end_matches('/') {
        "" => None,
        trimmed if trimmed.len() < path.len() => Some(trimmed.to_owned()),
        _ => Some(format!("{path}/")),
    }
}

/// True when `path`, as sent, is a path of `template`: a literal is compared
/// as it is, and a parameter takes one segment that is not empty.
///
/// The router then has a route for it. The router alone also takes an empty
/// parameter before another segment (`//b` for `/{a}/b`); Starlette does
/// not, so nothing is redirected there.
fn matches(template: &PathTemplate, path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    let mut parts = rest.split('/');
    let all = template
        .segments()
        .iter()
        .all(|segment| match (segment, parts.next()) {
            (Segment::Literal(text), Some(part)) => text == part,
            (Segment::Param(_), Some(part)) => !part.is_empty(),
            (_, None) => false,
        });
    all && parts.next().is_none()
}

/// The absolute URL of `sent` with its slash toggled, as Starlette writes
/// it. Without a host that is only a host, the path and the query alone,
/// unless that would read as another host (`//name`, and `/\\name` for a
/// browser).
fn location(sent: &Uri, request: &Request) -> Option<String> {
    let path = toggled(sent.path())?;
    let query = sent
        .query()
        .map_or_else(String::new, |query| format!("?{query}"));
    let host = request
        .headers()
        .get(header::HOST)
        .map_or_else(
            || sent.authority().cloned(),
            |host| Authority::try_from(host.as_bytes()).ok(),
        )
        .filter(|host| !host.host().is_empty() && !host.as_str().contains('@'));
    match host {
        Some(host) => {
            let scheme = sent.scheme_str().unwrap_or("http");
            Some(format!("{scheme}://{host}{path}{query}"))
        }
        None if path.starts_with("//") || path.starts_with("/\\") => None,
        None => Some(format!("{path}{query}")),
    }
}
