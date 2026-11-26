//! Named schemas (`components.schemas`), through the public API: how a type
//! registers the schemas it refers to, and how the collection is checked.

use rastapi::{Definitions, JsonSchema, ObjectSchema, Schema, SchemaError};

/// The plan's example: a struct schema written by hand.
struct Item;

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .required("price", definitions.schema_of::<f64>())
                    .optional("tags", definitions.schema_of::<Vec<String>>()),
            )
        });
    }
}

/// `struct Node { children: Vec<Node> }`: a type that refers to itself.
struct Node;

impl Schema for Node {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Node")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Node", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().required("children", definitions.schema_of::<Vec<Node>>()),
            )
        });
    }
}

/// `A { b: Option<B> }` and `B { a: Vec<A> }`: two types that refer to each
/// other.
struct A;
struct B;

impl Schema for A {
    fn schema() -> JsonSchema {
        JsonSchema::reference("A")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("A", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().optional("b", definitions.schema_of::<Option<B>>()),
            )
        });
    }
}

impl Schema for B {
    fn schema() -> JsonSchema {
        JsonSchema::reference("B")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("B", |definitions| {
            JsonSchema::Object(ObjectSchema::new().required("a", definitions.schema_of::<Vec<A>>()))
        });
    }
}

/// Another type that claims the name `Item`.
struct OtherItem;

impl Schema for OtherItem {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |_| JsonSchema::String);
    }
}

/// Renders a finished collection as `[(name, schema JSON)]`.
fn rendered(definitions: Definitions) -> Result<Vec<(String, String)>, Vec<SchemaError>> {
    definitions.finish().map(|entries| {
        entries
            .into_iter()
            .map(|(name, schema)| (name, schema.to_value().to_string()))
            .collect()
    })
}

const ITEM: &str = r#"{"type":"object","properties":{"name":{"type":"string"},"price":{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308},"tags":{"type":"array","items":{"type":"string"}}},"required":["name","price"]}"#;

#[test]
fn a_type_without_definitions_registers_nothing() {
    let mut definitions = Definitions::new();

    assert_eq!(definitions.schema_of::<Vec<u32>>(), <Vec<u32>>::schema());
    assert_eq!(rendered(definitions), Ok(Vec::new()));
}

#[test]
fn a_struct_schema_is_a_reference_to_its_definition() {
    let mut definitions = Definitions::new();

    assert_eq!(
        definitions.schema_of::<Item>(),
        JsonSchema::reference("Item")
    );
    assert_eq!(
        rendered(definitions),
        Ok(vec![("Item".to_owned(), ITEM.to_owned())])
    );
}

#[test]
fn option_and_vec_register_the_definitions_of_their_item() {
    let mut definitions = Definitions::new();

    let schema = definitions.schema_of::<Option<Vec<Item>>>();

    assert_eq!(
        schema.to_value().to_string(),
        r##"{"anyOf":[{"type":"array","items":{"$ref":"#/components/schemas/Item"}},{"type":"null"}]}"##
    );
    assert_eq!(
        rendered(definitions),
        Ok(vec![("Item".to_owned(), ITEM.to_owned())])
    );
}

#[test]
fn a_recursive_type_terminates_and_refers_to_itself() {
    let mut definitions = Definitions::new();

    definitions.schema_of::<Node>();

    assert_eq!(
        rendered(definitions),
        Ok(vec![(
            "Node".to_owned(),
            r##"{"type":"object","properties":{"children":{"type":"array","items":{"$ref":"#/components/schemas/Node"}}},"required":["children"]}"##.to_owned()
        )])
    );
}

#[test]
fn mutually_recursive_types_terminate_and_are_both_defined() {
    let mut definitions = Definitions::new();

    definitions.schema_of::<A>();

    assert_eq!(
        rendered(definitions),
        Ok(vec![
            (
                "A".to_owned(),
                r##"{"type":"object","properties":{"b":{"anyOf":[{"$ref":"#/components/schemas/B"},{"type":"null"}]}}}"##.to_owned()
            ),
            (
                "B".to_owned(),
                r##"{"type":"object","properties":{"a":{"type":"array","items":{"$ref":"#/components/schemas/A"}}},"required":["a"]}"##.to_owned()
            ),
        ])
    );
}

#[test]
fn the_same_type_asked_for_twice_is_one_definition() {
    let mut definitions = Definitions::new();

    definitions.schema_of::<Item>();
    definitions.schema_of::<Vec<Item>>();

    assert_eq!(
        rendered(definitions),
        Ok(vec![("Item".to_owned(), ITEM.to_owned())])
    );
}

#[test]
fn the_build_of_a_name_already_defined_is_not_run_again() {
    let mut definitions = Definitions::new();
    let mut runs = 0;

    definitions.define::<Item>("Item", |_| {
        runs += 1;
        JsonSchema::String
    });
    definitions.define::<Item>("Item", |_| {
        runs += 1;
        JsonSchema::Boolean
    });

    assert_eq!(runs, 1);
    assert_eq!(
        rendered(definitions),
        Ok(vec![("Item".to_owned(), r#"{"type":"string"}"#.to_owned())])
    );
}

#[test]
fn two_types_under_one_name_are_a_conflict_reported_once() {
    let mut definitions = Definitions::new();

    definitions.schema_of::<Item>();
    definitions.schema_of::<OtherItem>();
    definitions.schema_of::<OtherItem>();

    assert_eq!(
        definitions.finish(),
        Err(vec![SchemaError::NameConflict {
            name: "Item".to_owned()
        }])
    );
}

#[test]
fn the_build_of_a_conflicting_type_is_not_run() {
    let mut definitions = Definitions::new();
    let mut ran = false;

    definitions.schema_of::<Item>();
    definitions.define::<OtherItem>("Item", |_| {
        ran = true;
        JsonSchema::String
    });

    assert!(!ran);
}

#[test]
fn names_outside_letters_digits_dot_underscore_and_dash_are_invalid() {
    let mut definitions = Definitions::new();
    definitions.define::<u8>("a.b_c-1", |_| JsonSchema::String);
    definitions.define::<u16>("", |_| JsonSchema::String);
    definitions.define::<u32>("has space", |_| JsonSchema::String);
    definitions.define::<u64>("a/b", |_| JsonSchema::String);
    definitions.define::<i8>("ñ", |_| JsonSchema::String);

    assert_eq!(
        definitions.finish(),
        Err(vec![
            SchemaError::InvalidName {
                name: String::new()
            },
            SchemaError::InvalidName {
                name: "a/b".to_owned()
            },
            SchemaError::InvalidName {
                name: "has space".to_owned()
            },
            SchemaError::InvalidName {
                name: "ñ".to_owned()
            },
        ])
    );
}

#[test]
fn a_reference_that_nothing_defines_is_dangling_and_reported_once() {
    let mut definitions = Definitions::new();

    definitions.define::<Item>("Item", |_| {
        JsonSchema::Object(
            ObjectSchema::new()
                .required("a", JsonSchema::reference("Missing"))
                .required("b", JsonSchema::reference("Missing")),
        )
    });

    assert_eq!(
        definitions.finish(),
        Err(vec![SchemaError::DanglingReference {
            name: "Missing".to_owned()
        }])
    );
}

#[test]
fn references_are_found_inside_arrays_nullables_and_objects() {
    let mut definitions = Definitions::new();

    definitions.define::<Item>("Item", |_| JsonSchema::Array {
        items: Box::new(JsonSchema::nullable(JsonSchema::Object(
            ObjectSchema::new().required("x", JsonSchema::reference("Deep")),
        ))),
    });

    assert_eq!(
        definitions.finish(),
        Err(vec![SchemaError::DanglingReference {
            name: "Deep".to_owned()
        }])
    );
}

#[test]
fn every_problem_is_reported_conflicts_then_invalid_names_then_dangling_references() {
    let mut definitions = Definitions::new();
    definitions.define::<u8>("bad name", |_| JsonSchema::reference("Zed"));
    definitions.define::<u16>("Item", |_| JsonSchema::reference("Alpha"));
    definitions.define::<u32>("Item", |_| JsonSchema::String);

    assert_eq!(
        definitions.finish(),
        Err(vec![
            SchemaError::NameConflict {
                name: "Item".to_owned()
            },
            SchemaError::InvalidName {
                name: "bad name".to_owned()
            },
            SchemaError::DanglingReference {
                name: "Alpha".to_owned()
            },
            SchemaError::DanglingReference {
                name: "Zed".to_owned()
            },
        ])
    );
}

#[test]
fn definitions_come_out_sorted_by_name() {
    let mut definitions = Definitions::new();
    definitions.define::<u8>("b", |_| JsonSchema::String);
    definitions.define::<u16>("a", |_| JsonSchema::String);
    definitions.define::<u32>("C", |_| JsonSchema::String);

    let names: Vec<String> = definitions
        .finish()
        .unwrap_or_default()
        .into_iter()
        .map(|(name, _)| name)
        .collect();

    assert_eq!(names, ["C", "a", "b"]);
}

#[test]
fn schema_errors_say_what_is_wrong() {
    let name = |name: &str| name.to_owned();

    assert_eq!(
        SchemaError::NameConflict { name: name("Item") }.to_string(),
        "two different types define the schema `Item`"
    );
    assert_eq!(
        SchemaError::InvalidName { name: name("a b") }.to_string(),
        "the schema name `a b` is not valid: use only ASCII letters, digits, `.`, `_` and `-`"
    );
    assert_eq!(
        SchemaError::DanglingReference { name: name("Gone") }.to_string(),
        "a schema refers to `Gone`, which no type defines"
    );
}

/// The mirrored property tests of `proofs/RastapiProofs/SchemaComponents.lean`
/// that speak about the checked result. Types are generated as a random
/// graph: node `i` is the marker type `N<i>`, which defines a name drawn
/// from a small pool (so that names clash), refers to other nodes (cycles
/// included) and possibly to names nothing defines.
mod properties {
    use proptest::prelude::*;
    use rastapi::{Definitions, JsonSchema, ObjectSchema, SchemaError};

    /// A marker type per node: `TypeId::of::<N<I>>()` tells them apart.
    struct N<const I: usize>;

    /// How many nodes have a marker type; indexes at and past it are types
    /// without definitions (as `String`).
    const NODES: usize = 6;
    const NAMES: [&str; 3] = ["A", "B", "C"];

    #[derive(Debug, Clone)]
    struct GraphNode {
        name: &'static str,
        children: Vec<usize>,
        extra: Vec<&'static str>,
    }

    fn graph(with_extra: bool) -> impl Strategy<Value = Vec<GraphNode>> {
        let extra = if with_extra {
            prop::collection::vec(prop::sample::select(vec!["A", "B", "C", "Z"]), 0..2).boxed()
        } else {
            Just(Vec::new()).boxed()
        };
        prop::collection::vec(
            (
                prop::sample::select(NAMES.to_vec()),
                prop::collection::vec(0..NODES + 2, 0..4),
                extra,
            )
                .prop_map(|(name, children, extra)| GraphNode {
                    name,
                    children,
                    extra,
                }),
            NODES,
        )
    }

    fn roots() -> impl Strategy<Value = Vec<usize>> {
        prop::collection::vec(0..NODES + 2, 0..4)
    }

    /// `definitions.schema_of::<N<i>>()`, for a runtime `i`.
    fn schema_of(definitions: &mut Definitions, graph: &[GraphNode], i: usize) -> JsonSchema {
        let Some(node) = graph.get(i) else {
            return definitions.schema_of::<String>();
        };
        let build = |definitions: &mut Definitions| {
            let mut object = ObjectSchema::new();
            for (position, &child) in node.children.iter().enumerate() {
                object = object.required(
                    &format!("c{position}"),
                    schema_of(definitions, graph, child),
                );
            }
            for (position, name) in node.extra.iter().enumerate() {
                object = object.required(&format!("e{position}"), JsonSchema::reference(name));
            }
            JsonSchema::Object(object)
        };
        match i {
            0 => definitions.define::<N<0>>(node.name, build),
            1 => definitions.define::<N<1>>(node.name, build),
            2 => definitions.define::<N<2>>(node.name, build),
            3 => definitions.define::<N<3>>(node.name, build),
            4 => definitions.define::<N<4>>(node.name, build),
            _ => definitions.define::<N<5>>(node.name, build),
        }
        JsonSchema::reference(node.name)
    }

    fn collect(graph: &[GraphNode], roots: &[usize]) -> Definitions {
        let mut definitions = Definitions::new();
        for &root in roots {
            schema_of(&mut definitions, graph, root);
        }
        definitions
    }

    /// Every name a schema refers to.
    fn references(schema: &JsonSchema, out: &mut Vec<String>) {
        match schema {
            JsonSchema::Ref(name) => out.push(name.clone()),
            JsonSchema::Array { items } => references(items, out),
            JsonSchema::Nullable(inner) => references(inner, out),
            JsonSchema::Object(_) => {
                let value = schema.to_value();
                for property in value["properties"].as_object().into_iter().flatten() {
                    if let Some(name) = property.1["$ref"].as_str() {
                        out.push(name.trim_start_matches("#/components/schemas/").to_owned());
                    }
                }
            }
            _ => {}
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        /// Lean: `finish_refs_defined`. A collection that finishes without
        /// errors defines every name its schemas refer to.
        #[test]
        fn finish_refs_defined(graph in graph(true), roots in roots()) {
            if let Ok(entries) = collect(&graph, &roots).finish() {
                let names: Vec<&String> = entries.iter().map(|(name, _)| name).collect();
                for (_, schema) in &entries {
                    let mut found = Vec::new();
                    references(schema, &mut found);
                    for name in found {
                        prop_assert!(names.contains(&&name), "{name} is not defined");
                    }
                }
            }
        }

        /// Lean: `collect_closed`. When every type refers to named schemas
        /// only through `schema_of`, the collection itself defines every
        /// name it refers to: no reference is dangling, cycles included.
        #[test]
        fn collect_closed(graph in graph(false), roots in roots()) {
            let errors = collect(&graph, &roots).finish().err().unwrap_or_default();
            prop_assert!(
                !errors.iter().any(|error| matches!(error, SchemaError::DanglingReference { .. })),
                "{errors:?}"
            );
        }
    }
}

/// Named schemas in the app: `Operation::schema_of`, `components.schemas` in
/// `/openapi.json`, and the route errors.
mod app {
    // A failed `unwrap` in the helpers below is a failed test.
    #![allow(clippy::unwrap_used)]
    // Extractors written as `async fn`, as users write them.
    #![allow(clippy::unused_async_trait_impl)]

    use std::convert::Infallible;
    use std::marker::PhantomData;

    use axum::body::Body;
    use axum::extract::FromRequestParts;
    use axum::http::Request;
    use axum::http::request::Parts;
    use http_body_util::BodyExt;
    use rastapi::{
        Definitions, JsonSchema, Method, ObjectSchema, Operation, OperationError, OperationInput,
        RastApi, RequestBody, RouteError, RouteInfo, Schema, SchemaError,
    };
    use tower::ServiceExt;

    use super::{A, Item, Node, OtherItem};

    /// An argument that documents a JSON body of type `T` and reads nothing.
    struct Body_<T>(PhantomData<T>);

    impl<T: Schema> OperationInput for Body_<T> {
        fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
            let schema = operation.schema_of::<T>();
            operation.set_request_body(RequestBody::new("application/json", true, schema))
        }
    }

    impl<S: Send + Sync, T> FromRequestParts<S> for Body_<T> {
        type Rejection = Infallible;

        async fn from_request_parts(_: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
            Ok(Body_(PhantomData))
        }
    }

    async fn handler<T>(_: Body_<T>) -> &'static str {
        ""
    }

    async fn document(app: RastApi) -> String {
        let request = Request::get("/openapi.json").body(Body::empty()).unwrap();
        let response = app.into_router().unwrap().oneshot(request).await.unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// Bad: refers to a name nothing defines.
    struct Dangling;

    impl Schema for Dangling {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Nowhere")
        }
    }

    /// Bad: a name OpenAPI does not allow.
    struct BadName;

    impl Schema for BadName {
        fn schema() -> JsonSchema {
            JsonSchema::reference("Bad Name")
        }

        fn definitions(definitions: &mut Definitions) {
            definitions.define::<Self>("Bad Name", |_| JsonSchema::String);
        }
    }

    #[test]
    fn operation_schema_of_returns_the_schema_of_the_type() {
        let mut operation = Operation::default();

        assert_eq!(operation.schema_of::<Vec<Item>>(), <Vec<Item>>::schema());
        assert_eq!(operation.schema_of::<u8>(), u8::schema());
    }

    #[tokio::test]
    async fn definitions_are_published_under_components_after_paths() {
        let body = document(RastApi::new().post("/items", handler::<Item>)).await;

        assert_eq!(
            body,
            format!(
                r##"{{"openapi":"3.1.0","info":{{"title":"RastApi","version":"0.1.0"}},"paths":{{"/items":{{"post":{{"requestBody":{{"content":{{"application/json":{{"schema":{{"$ref":"#/components/schemas/Item"}}}}}},"required":true}},"responses":{{"200":{{"description":"Successful Response"}}}}}}}}}},"components":{{"schemas":{{"Item":{}}}}}}}"##,
                super::ITEM
            )
        );
    }

    #[tokio::test]
    async fn a_document_without_definitions_has_no_components() {
        let body = document(RastApi::new().post("/numbers", handler::<Vec<u32>>)).await;

        assert!(!body.contains("components"), "{body}");
    }

    #[tokio::test]
    async fn components_are_sorted_by_name_and_shared_across_routes() {
        let app = RastApi::new()
            .post("/nodes", handler::<Node>)
            .post("/a", handler::<A>)
            .post("/items", handler::<Item>)
            .put("/items", handler::<Vec<Item>>);

        let body = document(app).await;
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        let names: Vec<&String> = value["components"]["schemas"]
            .as_object()
            .unwrap()
            .keys()
            .collect();

        assert_eq!(names, ["A", "B", "Item", "Node"]);
    }

    #[tokio::test]
    async fn registration_order_does_not_change_the_document() {
        let one = RastApi::new()
            .post("/nodes", handler::<Node>)
            .post("/items", handler::<Item>)
            .post("/a", handler::<A>);
        let two = RastApi::new()
            .post("/a", handler::<A>)
            .post("/items", handler::<Item>)
            .post("/nodes", handler::<Node>);

        assert_eq!(document(one).await, document(two).await);
    }

    #[test]
    fn two_types_under_one_name_in_two_routes_reject_the_second_route() {
        let error = RastApi::new()
            .post("/items", handler::<Item>)
            .post("/others", handler::<OtherItem>)
            .into_router()
            .unwrap_err();

        assert_eq!(
            error.errors(),
            [RouteError::InvalidSchema {
                method: Method::Post,
                path: "/others".to_owned(),
                error: SchemaError::NameConflict {
                    name: "Item".to_owned()
                },
            }]
        );
        assert_eq!(
            error.to_string(),
            "1 invalid route:\n- POST `/others`: two different types define the schema `Item`"
        );
    }

    #[test]
    fn every_schema_error_of_every_route_is_reported() {
        let error = RastApi::new()
            .post("/dangling", handler::<Dangling>)
            .post("/bad", handler::<BadName>)
            .post("/both", handler::<Both<BadName, Dangling>>)
            .into_router()
            .unwrap_err();

        let invalid = |path: &str| RouteError::InvalidSchema {
            method: Method::Post,
            path: path.to_owned(),
            error: SchemaError::InvalidName {
                name: "Bad Name".to_owned(),
            },
        };
        let dangling = |path: &str| RouteError::InvalidSchema {
            method: Method::Post,
            path: path.to_owned(),
            error: SchemaError::DanglingReference {
                name: "Nowhere".to_owned(),
            },
        };
        assert_eq!(
            error.errors(),
            [
                dangling("/dangling"),
                invalid("/bad"),
                invalid("/both"),
                dangling("/both")
            ]
        );
    }

    #[test]
    fn a_rejected_route_leaves_its_path_free() {
        let error = RastApi::new()
            .post("/a", handler::<Item>)
            .post("/b", handler::<OtherItem>)
            .post("/b", handler::<Node>)
            .into_router()
            .unwrap_err();

        // No `DuplicateRoute` for the second `/b`: the first was not registered.
        assert_eq!(error.errors().len(), 1, "{error}");
    }

    #[test]
    fn a_rejected_route_leaves_its_definitions_out() {
        let error = RastApi::new()
            .post("/a", handler::<Both<Item, Dangling>>)
            .post("/b", handler::<OtherItem>)
            .into_router()
            .unwrap_err();

        // `Item` of the rejected route was not merged, so `OtherItem` does
        // not clash with it.
        assert_eq!(
            error.errors(),
            [RouteError::InvalidSchema {
                method: Method::Post,
                path: "/a".to_owned(),
                error: SchemaError::DanglingReference {
                    name: "Nowhere".to_owned()
                },
            }]
        );
    }

    #[test]
    fn a_reference_written_by_hand_in_the_operation_must_be_defined() {
        /// Documents a body as a reference, without asking for a type.
        struct HandWritten;

        impl OperationInput for HandWritten {
            fn describe(
                _: &RouteInfo<'_>,
                operation: &mut Operation,
            ) -> Result<(), OperationError> {
                operation.set_request_body(RequestBody::new(
                    "application/json",
                    true,
                    JsonSchema::reference("Ghost"),
                ))
            }
        }

        impl<S: Send + Sync> FromRequestParts<S> for HandWritten {
            type Rejection = Infallible;

            async fn from_request_parts(_: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
                Ok(HandWritten)
            }
        }

        let error = RastApi::new()
            .post("/ghost", |_: HandWritten| async { "" })
            .into_router()
            .unwrap_err();

        assert_eq!(
            error.errors(),
            [RouteError::InvalidSchema {
                method: Method::Post,
                path: "/ghost".to_owned(),
                error: SchemaError::DanglingReference {
                    name: "Ghost".to_owned()
                },
            }]
        );
    }

    /// A body with two fields, to test two types in one route.
    struct Both<T, U>(PhantomData<(T, U)>);

    impl<T: Schema, U: Schema> Schema for Both<T, U> {
        fn schema() -> JsonSchema {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("0", T::schema())
                    .required("1", U::schema()),
            )
        }

        fn definitions(definitions: &mut Definitions) {
            T::definitions(definitions);
            U::definitions(definitions);
        }
    }
}
