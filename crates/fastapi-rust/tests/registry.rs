//! Behavior of the route registry (critical algorithm C2), through the public
//! API.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use fastapi_rust::{Method, PathTemplate, RegistryError, RouteRegistry};

fn template(text: &str) -> PathTemplate {
    PathTemplate::parse(text).unwrap()
}

/// The registry's listing as `(path text, method)` pairs.
fn listing(registry: &RouteRegistry) -> Vec<(String, Method)> {
    registry
        .routes()
        .map(|(path, method)| (path.to_string(), method))
        .collect()
}

fn pairs(expected: &[(&str, Method)]) -> Vec<(String, Method)> {
    expected
        .iter()
        .map(|(path, method)| ((*path).to_owned(), *method))
        .collect()
}

#[test]
fn a_new_registry_is_empty() {
    assert_eq!(listing(&RouteRegistry::new()), []);
    assert_eq!(listing(&RouteRegistry::default()), []);
}

#[test]
fn a_registered_route_is_listed() {
    let mut registry = RouteRegistry::new();

    let result = registry.register(Method::Get, template("/items/{id}"));

    assert_eq!(result, Ok(()));
    assert_eq!(listing(&registry), pairs(&[("/items/{id}", Method::Get)]));
}

#[test]
fn the_same_path_with_different_methods_is_allowed() {
    let mut registry = RouteRegistry::new();

    assert_eq!(registry.register(Method::Get, template("/items")), Ok(()));
    assert_eq!(registry.register(Method::Post, template("/items")), Ok(()));

    assert_eq!(
        listing(&registry),
        pairs(&[("/items", Method::Get), ("/items", Method::Post)])
    );
}

#[test]
fn the_same_method_and_path_twice_is_a_duplicate() {
    let mut registry = RouteRegistry::new();
    registry.register(Method::Get, template("/items")).unwrap();

    let result = registry.register(Method::Get, template("/items"));

    assert_eq!(
        result,
        Err(RegistryError::DuplicateRoute {
            method: Method::Get,
            path: "/items".to_owned(),
        })
    );
}

#[test]
fn the_same_parameters_twice_is_a_duplicate() {
    let mut registry = RouteRegistry::new();
    registry
        .register(Method::Put, template("/items/{id}"))
        .unwrap();

    let result = registry.register(Method::Put, template("/items/{id}"));

    assert_eq!(
        result,
        Err(RegistryError::DuplicateRoute {
            method: Method::Put,
            path: "/items/{id}".to_owned(),
        })
    );
}

#[test]
fn the_same_shape_with_other_parameter_names_conflicts_under_any_method() {
    let mut registry = RouteRegistry::new();
    registry
        .register(Method::Get, template("/items/{id}"))
        .unwrap();

    let other_method = registry.register(Method::Delete, template("/items/{item_id}"));
    let same_method = registry.register(Method::Get, template("/items/{item_id}"));

    let expected = Err(RegistryError::ConflictingParamNames {
        path: "/items/{item_id}".to_owned(),
        existing: "/items/{id}".to_owned(),
    });
    assert_eq!(other_method, expected);
    assert_eq!(same_method, expected);
}

#[test]
fn a_parameter_and_a_literal_at_the_same_place_are_different_shapes() {
    let mut registry = RouteRegistry::new();

    assert_eq!(
        registry.register(Method::Get, template("/items/{id}")),
        Ok(())
    );
    assert_eq!(
        registry.register(Method::Get, template("/items/all")),
        Ok(())
    );
}

#[test]
fn different_shapes_may_name_a_position_differently() {
    let mut registry = RouteRegistry::new();

    assert_eq!(registry.register(Method::Get, template("/{a}/x")), Ok(()));
    assert_eq!(registry.register(Method::Get, template("/{b}/y")), Ok(()));
}

#[test]
fn a_failed_register_leaves_the_registry_unchanged() {
    let mut registry = RouteRegistry::new();
    registry
        .register(Method::Get, template("/items/{id}"))
        .unwrap();
    registry.register(Method::Post, template("/items")).unwrap();
    let before = listing(&registry);

    let duplicate = registry.register(Method::Post, template("/items"));
    let conflict = registry.register(Method::Put, template("/items/{item_id}"));

    assert!(duplicate.is_err());
    assert!(conflict.is_err());
    assert_eq!(listing(&registry), before);
}

#[test]
fn routes_are_sorted_by_path_text_then_by_method() {
    let mut registry = RouteRegistry::new();
    for (method, path) in [
        (Method::Get, "/b"),
        (Method::Patch, "/a"),
        (Method::Get, "/a/{id}"),
        (Method::Delete, "/a"),
        (Method::Get, "/a/b"),
        (Method::Post, "/a"),
        (Method::Put, "/a"),
        (Method::Get, "/a"),
    ] {
        registry.register(method, template(path)).unwrap();
    }

    // Byte order: `/` sorts before letters and `{` after them.
    assert_eq!(
        listing(&registry),
        pairs(&[
            ("/a", Method::Get),
            ("/a", Method::Put),
            ("/a", Method::Post),
            ("/a", Method::Delete),
            ("/a", Method::Patch),
            ("/a/b", Method::Get),
            ("/a/{id}", Method::Get),
            ("/b", Method::Get),
        ])
    );
}

#[test]
fn methods_are_ordered_as_declared_and_print_in_upper_case() {
    let methods = [
        Method::Get,
        Method::Put,
        Method::Post,
        Method::Delete,
        Method::Patch,
    ];

    assert!(methods.is_sorted());
    let names: Vec<String> = methods.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["GET", "PUT", "POST", "DELETE", "PATCH"]);
}

#[test]
fn every_error_explains_itself() {
    let duplicate = RegistryError::DuplicateRoute {
        method: Method::Get,
        path: "/items".to_owned(),
    };
    let conflict = RegistryError::ConflictingParamNames {
        path: "/items/{item_id}".to_owned(),
        existing: "/items/{id}".to_owned(),
    };

    assert_eq!(duplicate.to_string(), "GET /items is already registered");
    assert_eq!(
        conflict.to_string(),
        "/items/{item_id} names its parameters differently from the registered \
         /items/{id}; use the same names"
    );
}

// Shared vectors: the same examples are `#guard` checks at the end of
// `proofs/FastapiRustProofs/Registry.lean`. The cases they cover are the unit
// tests above: `the_same_path_with_different_methods_is_allowed`,
// `the_same_method_and_path_twice_is_a_duplicate`,
// `the_same_shape_with_other_parameter_names_conflicts_under_any_method`,
// `a_parameter_and_a_literal_at_the_same_place_are_different_shapes` and
// `routes_are_sorted_by_path_text_then_by_method`.

// Property tests. Each one checks, on random inputs, the statement of the Lean
// theorem of the same name in `proofs/FastapiRustProofs/Registry.lean`.

mod properties {
    use fastapi_rust::{Method, PathTemplate, RouteRegistry, Segment};
    use proptest::prelude::*;

    fn method() -> impl Strategy<Value = Method> {
        prop_oneof![
            Just(Method::Get),
            Just(Method::Put),
            Just(Method::Post),
            Just(Method::Delete),
            Just(Method::Patch),
        ]
    }

    /// Templates from a small alphabet, so that equal shapes, duplicates and
    /// conflicting names are frequent.
    fn template() -> impl Strategy<Value = PathTemplate> {
        "(/(\\{[ab]\\}|[ab]?)){1,3}".prop_filter_map("not a valid template", |text| {
            PathTemplate::parse(&text).ok()
        })
    }

    fn routes() -> impl Strategy<Value = Vec<(Method, PathTemplate)>> {
        prop::collection::vec((method(), template()), 0..16)
    }

    /// The template with its parameter names erased.
    fn shape(template: &PathTemplate) -> Vec<Option<&str>> {
        template
            .segments()
            .iter()
            .map(|segment| match segment {
                Segment::Literal(text) => Some(text.as_str()),
                Segment::Param(_) => None,
            })
            .collect()
    }

    fn listing(registry: &RouteRegistry) -> Vec<(String, Method)> {
        registry
            .routes()
            .map(|(path, method)| (path.to_string(), method))
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Mirrors the Lean theorem `register_unique`: in any registry
        /// reachable from the empty one, no two entries share a method and a
        /// shape.
        #[test]
        fn register_unique(routes in routes()) {
            let mut registry = RouteRegistry::new();
            for (method, template) in routes {
                // Failed calls are part of the sequence too.
                let _ = registry.register(method, template);
            }

            let entries: Vec<_> = registry.routes().collect();
            for (index, (path, method)) in entries.iter().enumerate() {
                for (other_path, other_method) in &entries[index + 1..] {
                    prop_assert!(
                        !(method == other_method && shape(path) == shape(other_path)),
                        "{} {} and {} {}", method, path, other_method, other_path
                    );
                }
            }
        }

        /// Mirrors the Lean theorem `register_error_unchanged`: a failed
        /// `register` leaves the registry as it was.
        #[test]
        fn register_error_unchanged(routes in routes()) {
            let mut registry = RouteRegistry::new();
            for (method, template) in routes {
                let before = listing(&registry);
                if registry.register(method, template).is_err() {
                    prop_assert_eq!(listing(&registry), before);
                }
            }
        }

        /// Mirrors the Lean theorem `routes_order_independent`: if registering
        /// a list of routes one by one never fails, registering any
        /// permutation of it never fails either and gives the same listing.
        #[test]
        fn routes_order_independent(
            (accepted, shuffled) in routes()
                .prop_map(|routes| {
                    // Keep the routes a registry accepts, in order: registering
                    // exactly these one by one never fails.
                    let mut registry = RouteRegistry::new();
                    routes
                        .into_iter()
                        .filter(|(method, template)| {
                            registry.register(*method, template.clone()).is_ok()
                        })
                        .collect::<Vec<_>>()
                })
                .prop_flat_map(|accepted| {
                    (Just(accepted.clone()), Just(accepted).prop_shuffle())
                })
        ) {
            let mut original = RouteRegistry::new();
            for (method, template) in accepted {
                prop_assert_eq!(original.register(method, template), Ok(()));
            }

            let mut permuted = RouteRegistry::new();
            for (method, template) in shuffled {
                prop_assert_eq!(permuted.register(method, template), Ok(()));
            }

            prop_assert_eq!(listing(&permuted), listing(&original));
        }
    }
}
