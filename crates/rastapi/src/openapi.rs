//! The OpenAPI document of an app, built once from its route registry.

use serde_json::{Map, Value, json};

use crate::registry::{Method, RouteRegistry};

/// Where the document is served. Users cannot register a route here.
pub(crate) const OPENAPI_PATH: &str = "/openapi.json";

/// Builds the OpenAPI 3.1 document for the routes in `registry`.
///
/// Keys keep their insertion order (`serde_json`'s `preserve_order`), and the
/// registry lists routes sorted by path text and then by method, so the same
/// set of routes always gives the same bytes.
pub(crate) fn document(title: &str, version: &str, registry: &RouteRegistry) -> Value {
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": title,
            "version": version,
        },
        "paths": paths(registry),
    })
}

/// One entry per path text, holding one operation per method.
fn paths(registry: &RouteRegistry) -> Map<String, Value> {
    // The routes arrive sorted, so the routes of one path are consecutive.
    let mut grouped: Vec<(String, Map<String, Value>)> = Vec::new();
    for (template, method) in registry.routes() {
        let text = template.to_string();
        let key = operation_key(method).to_owned();
        match grouped.last_mut() {
            Some((last, operations)) if *last == text => {
                operations.insert(key, operation());
            }
            _ => {
                let mut operations = Map::new();
                operations.insert(key, operation());
                grouped.push((text, operations));
            }
        }
    }
    grouped
        .into_iter()
        .map(|(text, operations)| (text, Value::Object(operations)))
        .collect()
}

/// The key of an operation inside a path item: the method in lowercase.
fn operation_key(method: Method) -> &'static str {
    match method {
        Method::Get => "get",
        Method::Put => "put",
        Method::Post => "post",
        Method::Delete => "delete",
        Method::Patch => "patch",
    }
}

/// What every operation says until handlers describe themselves (step 4 on).
fn operation() -> Value {
    json!({
        "responses": {
            "200": {
                "description": "Successful Response",
            },
        },
    })
}
