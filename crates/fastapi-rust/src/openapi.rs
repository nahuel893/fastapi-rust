//! The OpenAPI document of an app, built once from its route registry.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::operation::Operation;
use crate::registry::{Method, RouteRegistry};
use crate::schema::JsonSchema;

/// Where the document is served. Users cannot register a route here.
pub(crate) const OPENAPI_PATH: &str = "/openapi.json";

/// Builds the OpenAPI 3.1 document for the routes in `registry`, each
/// rendered from its entry in `operations` (keyed by path text and method).
///
/// Keys keep their insertion order (`serde_json`'s `preserve_order`), and the
/// registry lists routes sorted by path text and then by method, so the same
/// set of routes always gives the same bytes.
///
/// `schemas`, the named schemas sorted by name, become
/// `components.schemas`, after `paths`; the key is left out when there are
/// none.
pub(crate) fn document(
    title: &str,
    version: &str,
    registry: &RouteRegistry,
    operations: &HashMap<(String, Method), Operation>,
    schemas: &[(String, JsonSchema)],
) -> Value {
    let mut document = json!({
        "openapi": "3.1.0",
        "info": {
            "title": title,
            "version": version,
        },
        "paths": paths(registry, operations),
    });
    if !schemas.is_empty() {
        let schemas: Map<String, Value> = schemas
            .iter()
            .map(|(name, schema)| (name.clone(), schema.to_value()))
            .collect();
        document["components"] = json!({ "schemas": schemas });
    }
    document
}

/// One entry per path text, holding one operation per method.
fn paths(
    registry: &RouteRegistry,
    operations: &HashMap<(String, Method), Operation>,
) -> Map<String, Value> {
    // The routes arrive sorted, so the routes of one path are consecutive.
    let mut grouped: Vec<(String, Map<String, Value>)> = Vec::new();
    for (template, method) in registry.routes() {
        let text = template.to_string();
        let key = operation_key(method).to_owned();
        // Every accepted route has an operation; the default is only a
        // fallback that keeps the document valid.
        let operation = operations
            .get(&(text.clone(), method))
            .map_or_else(|| Operation::default().to_value(), Operation::to_value);
        match grouped.last_mut() {
            Some((last, items)) if *last == text => {
                items.insert(key, operation);
            }
            _ => {
                let mut items = Map::new();
                items.insert(key, operation);
                grouped.push((text, items));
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
