//! What the derive accepts, what it rejects, and where its errors point.
//!
//! The tests parse source text, so every span has a position, and check
//! the message of each error and the text it points at.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::str::FromStr;

use proc_macro2::TokenStream;

use super::{Shape, derive_schema, parse};

fn tokens(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap()
}

/// The text of `tokens` without whitespace, so that two token streams
/// compare equal whatever spacing their punctuation was printed with.
fn compact(tokens: &TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

/// Every error the derive reports on `source`, as (message, the source text
/// it points at), in order.
fn errors(source: &str) -> Vec<(String, String)> {
    let Err(error) = parse(tokens(source)) else {
        return Vec::new();
    };
    error
        .into_iter()
        .map(|error| {
            let text = error.span().source_text().unwrap_or_default();
            (error.to_string(), text)
        })
        .collect()
}

/// The one error the derive reports on `source`.
fn error(source: &str) -> (String, String) {
    let mut errors = errors(source);
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0)
}

// Accepted.

#[test]
fn a_named_field_struct_is_accepted() {
    assert!(parse(tokens("struct Item { name: String, price: f64 }")).is_ok());
}

#[test]
fn the_expansion_is_the_hand_written_impl() {
    let expanded = derive_schema(tokens(
        "pub struct Item { name: String, #[serde(default)] tags: Vec<String> }",
    ));

    let expected = tokens(
        r#"
        #[automatically_derived]
        impl ::fastapi_rust::Schema for Item {
            fn schema() -> ::fastapi_rust::JsonSchema {
                ::fastapi_rust::JsonSchema::reference("Item")
            }

            fn definitions(definitions: &mut ::fastapi_rust::Definitions) {
                definitions.define::<Self>("Item", |definitions| {
                    let object = ::fastapi_rust::ObjectSchema::new();
                    let object = if <String as ::fastapi_rust::Schema>::OPTIONAL {
                        object.optional("name", definitions.schema_of::<String>())
                    } else {
                        object.required("name", definitions.schema_of::<String>())
                    };
                    let object = object.optional("tags", definitions.schema_of::<Vec<String>>());
                    ::fastapi_rust::JsonSchema::Object(object)
                });
            }

            fn validate(
                &self,
                at: ::fastapi_rust::At<'_>,
                errors: &mut ::std::vec::Vec<::fastapi_rust::ErrorDetail>,
            ) {
                ::fastapi_rust::Schema::validate(&self.name, at.key("name"), errors);
                ::fastapi_rust::Schema::validate(&self.tags, at.key("tags"), errors);
                let _ = (at, errors);
            }
        }
        "#,
    );
    assert_eq!(compact(&expanded), compact(&expected));
}

#[test]
fn raw_identifiers_lose_their_prefix() {
    let expanded = compact(&derive_schema(tokens("struct r#Loop { r#type: String }")));

    assert!(expanded.contains(r#"reference("Loop")"#), "{expanded}");
    assert!(expanded.contains(r#"required("type""#), "{expanded}");
}

#[test]
fn parentheses_and_groups_around_a_field_type_are_dropped() {
    let expanded = compact(&derive_schema(tokens("struct S { f: ((Option<u8>)) }")));

    assert!(
        expanded.contains("<Option<u8>as::fastapi_rust::Schema>::OPTIONAL"),
        "{expanded}"
    );
    assert!(!expanded.contains("(Option"), "{expanded}");
}

#[test]
fn skip_serializing_if_without_a_default_asserts_the_type_is_optional_at_the_key() {
    let expanded = derive_schema(tokens(
        r#"struct S { #[serde(skip_serializing_if = "f")] note: Box<Option<u8>> }"#,
    ));

    let text = compact(&expanded);
    assert!(
        text.contains(
            "const_:()=::core::assert!(<Box<Option<u8>>as::fastapi_rust::Schema>::OPTIONAL,"
        ),
        "{text}"
    );
    let span = expanded
        .into_iter()
        .find(|token| token.to_string() == "const")
        .map(|token| token.span().source_text());
    assert_eq!(span, Some(Some("skip_serializing_if".to_owned())));
}

#[test]
fn skip_serializing_if_with_a_default_asserts_nothing() {
    let expanded = compact(&derive_schema(tokens(
        r#"struct S { #[serde(default, skip_serializing_if = "f")] note: u8 }"#,
    )));

    assert!(!expanded.contains("assert"), "{expanded}");
}

#[test]
fn deprecation_is_allowed_where_the_struct_or_a_field_mentions_it() {
    for source in [
        "#[deprecated] struct S { a: u8 }",
        "#[allow(dead_code, deprecated)] struct S { a: u8 }",
        "struct S { #[allow(deprecated)] a: Old }",
        "struct S { #[deprecated] a: u8 }",
    ] {
        let expanded = compact(&derive_schema(tokens(source)));
        assert!(
            expanded.starts_with("#[automatically_derived]#[allow(deprecated)]impl"),
            "{source}: {expanded}"
        );
    }

    let expanded = compact(&derive_schema(tokens(
        "#[allow(dead_code)] struct S { a: u8 }",
    )));
    assert!(!expanded.contains("deprecated"), "{expanded}");
}

// Rejected: what is not a struct with named fields.

#[test]
fn a_union_is_rejected_at_its_keyword() {
    assert_eq!(
        error("union Bits { a: u8, b: i8 }"),
        (
            "`#[derive(Schema)]` supports structs with named fields and enums without data only, not unions; write the `impl Schema` by hand".to_owned(),
            "union".to_owned()
        )
    );
}

#[test]
fn a_tuple_struct_is_rejected_at_its_fields() {
    assert_eq!(
        error("struct Pair(u8, u8);"),
        (
            "`#[derive(Schema)]` supports structs with named fields and enums without data only, not tuple structs; write the `impl Schema` by hand".to_owned(),
            "(u8, u8)".to_owned()
        )
    );
    assert_eq!(error("struct Id(u32);").1, "(u32)");
}

#[test]
fn a_unit_struct_is_rejected_at_its_name() {
    assert_eq!(
        error("struct Marker;"),
        (
            "`#[derive(Schema)]` supports structs with named fields and enums without data only, not unit structs; write the `impl Schema` by hand".to_owned(),
            "Marker".to_owned()
        )
    );
}

#[test]
fn generic_parameters_are_rejected_at_the_parameters() {
    let message = "`#[derive(Schema)]` does not support generic types: every instance would claim one component name; write the `impl Schema` by hand, with a name per instance";
    for (source, text) in [
        ("struct Page<T> { items: Vec<T> }", "<T>"),
        ("struct Text<'a> { text: &'a str }", "<'a>"),
        (
            "struct Buffer<const N: usize> { len: u8 }",
            "<const N: usize>",
        ),
    ] {
        assert_eq!(
            error(source),
            (message.to_owned(), text.to_owned()),
            "{source}"
        );
    }
}

#[test]
fn a_generic_enum_with_data_reports_every_problem() {
    let messages: Vec<String> = errors("enum Either<L, R> { Left(L), Right(R) }")
        .into_iter()
        .map(|(_, text)| text)
        .collect();

    assert_eq!(messages, ["<L, R>", "(L)", "(R)"]);
}

#[test]
fn a_rejected_type_expands_to_compile_errors_only() {
    let expanded = compact(&derive_schema(tokens("enum Color { Red(u8) }")));

    assert!(expanded.starts_with("::core::compile_error!"), "{expanded}");
    assert!(!expanded.contains("::fastapi_rust"), "{expanded}");
}

// serde attributes: what changes the JSON shape is read or rejected.

/// How the derive publishes each property of `source`: `"optional <name>"`
/// for a property serde always reads missing (a default), `"typed <name>"`
/// for one the field type's `Schema::OPTIONAL` decides.
fn properties(source: &str) -> Vec<String> {
    let Ok(model) = parse(tokens(source)) else {
        return Vec::new();
    };
    let Shape::Object(properties) = model.shape else {
        return Vec::new();
    };
    properties
        .iter()
        .map(|property| {
            let kind = if property.default {
                "optional"
            } else {
                "typed"
            };
            format!("{kind} {}", property.name)
        })
        .collect()
}

#[test]
fn supported_attributes_shape_the_properties() {
    assert_eq!(
        properties(
            r#"
            #[serde(rename_all = "kebab-case", crate = "serde", expecting = "an item")]
            struct Item {
                #[serde(rename = "id")] item_id: u8,
                first_name: String,
                #[serde(default)] tags: Vec<String>,
                #[serde(default = "ten")] limit: u8,
                #[serde(skip)] cache: u8,
                #[serde(skip_serializing_if = "Option::is_none")] note: Option<String>,
                #[serde(skip_serializing_if = "Vec::is_empty", default)] labels: Vec<String>,
            }
            "#
        ),
        [
            "typed id",
            "typed first-name",
            "optional tags",
            "optional limit",
            "typed note",
            "optional labels",
        ]
    );
}

#[test]
fn a_container_default_makes_every_field_optional() {
    for attribute in ["default", r#"default = "Item::new""#] {
        assert_eq!(
            properties(&format!(
                "#[serde({attribute})] struct Item {{ name: String, n: u8 }}"
            )),
            ["optional name", "optional n"],
            "{attribute}"
        );
    }
}

#[test]
fn the_container_rename_is_the_component_name() {
    let expanded = compact(&derive_schema(tokens(
        r#"#[serde(rename = "Thing")] struct Item { name: String }"#,
    )));

    assert!(expanded.contains(r#"reference("Thing")"#), "{expanded}");
    assert!(expanded.contains(r#"define::<Self>("Thing""#), "{expanded}");
}

#[test]
fn an_unknown_rename_rule_is_rejected_at_the_rule() {
    assert_eq!(
        error(r#"#[serde(rename_all = "Title Case")] struct Item { name: String }"#),
        (
            r#"unknown rename rule `Title Case`; expected one of "lowercase", "UPPERCASE", "PascalCase", "camelCase", "snake_case", "SCREAMING_SNAKE_CASE", "kebab-case", "SCREAMING-KEBAB-CASE""#.to_owned(),
            r#""Title Case""#.to_owned()
        )
    );
}

/// The message for `#[serde(<key>)]` rejected for `reason`.
fn unsupported(key: &str, reason: &str) -> String {
    format!("`#[derive(Schema)]` does not support `#[serde({key})]`: {reason}")
}

const TWO_NAMES: &str =
    "a name for reading and another for writing cannot both be published; give one name";
const OPAQUE: &str = "the derive does not know how it changes the JSON shape";

#[test]
fn container_attributes_that_change_the_shape_are_rejected_at_their_key() {
    let shape = "it changes the JSON shape of the struct in a way the schema does not describe";
    for (attribute, key, reason) in [
        (
            "deny_unknown_fields",
            "deny_unknown_fields",
            "serde then refuses keys the struct does not have, and the schema cannot say so",
        ),
        (r#"tag = "kind""#, "tag", shape),
        (r#"content = "c""#, "content", shape),
        ("untagged", "untagged", shape),
        (
            "transparent",
            "transparent",
            "the struct is read and written as its only field; write the `impl Schema` by hand, with that field's schema",
        ),
        (
            r#"from = "Raw""#,
            "from",
            "the struct is read or written as another type; write the `impl Schema` by hand, with that type's schema",
        ),
        (
            r#"try_from = "Raw""#,
            "try_from",
            "the struct is read or written as another type; write the `impl Schema` by hand, with that type's schema",
        ),
        (
            r#"into = "Raw""#,
            "into",
            "the struct is read or written as another type; write the `impl Schema` by hand, with that type's schema",
        ),
        (
            r#"rename(serialize = "A", deserialize = "B")"#,
            "rename",
            TWO_NAMES,
        ),
        (
            r#"rename_all(serialize = "camelCase")"#,
            "rename_all",
            TWO_NAMES,
        ),
        (r#"remote = "Other""#, "remote", OPAQUE),
        (r#"bound = "T: Clone""#, "bound", OPAQUE),
        ("non_exhaustive", "non_exhaustive", OPAQUE),
    ] {
        assert_eq!(
            error(&format!(
                "#[serde({attribute})] struct Item {{ name: String }}"
            )),
            (unsupported(key, reason), key.to_owned()),
            "{attribute}"
        );
    }
}

#[test]
fn field_attributes_that_change_the_shape_are_rejected_at_their_key() {
    let one_side = "the field is then read but not written, or written but not read, and one schema describes both; use `#[serde(skip)]` to leave it out of both";
    let custom = "the field is read or written by custom code whose JSON shape the derive cannot know; write the `impl Schema` by hand";
    for (attribute, key, reason) in [
        (
            "flatten",
            "flatten",
            "the properties of the inner type would have to be merged into this object, which the schema API cannot do; write the `impl Schema` by hand",
        ),
        (
            r#"alias = "nom""#,
            "alias",
            "serde also reads the field under the alias, which the schema cannot list",
        ),
        ("skip_serializing", "skip_serializing", one_side),
        ("skip_deserializing", "skip_deserializing", one_side),
        (r#"with = "codec""#, "with", custom),
        (
            r#"serialize_with = "codec::write""#,
            "serialize_with",
            custom,
        ),
        (
            r#"deserialize_with = "codec::read""#,
            "deserialize_with",
            custom,
        ),
        (r#"rename(deserialize = "nom")"#, "rename", TWO_NAMES),
        ("borrow", "borrow", OPAQUE),
        (r#"getter = "Item::name""#, "getter", OPAQUE),
    ] {
        assert_eq!(
            error(&format!(
                "struct Item {{ #[serde({attribute})] name: String }}"
            )),
            (unsupported(key, reason), key.to_owned()),
            "{attribute}"
        );
    }
}

#[test]
fn two_fields_with_one_json_name_are_rejected_at_the_second() {
    assert_eq!(
        error(
            r#"#[serde(rename_all = "UPPERCASE")] struct Item { #[serde(rename = "ID")] key: u8, id: u8 }"#
        ),
        (
            "two fields have the JSON name `ID`".to_owned(),
            "id".to_owned()
        )
    );
}

#[test]
fn every_rejected_attribute_is_reported_in_source_order() {
    let texts: Vec<String> = errors(
        r#"
        #[serde(deny_unknown_fields, tag = "t")]
        struct Item {
            #[serde(flatten, alias = "b")] a: Inner,
            #[serde(with = "codec")] c: u8,
        }
        "#,
    )
    .into_iter()
    .map(|(_, text)| text)
    .collect();

    assert_eq!(
        texts,
        ["deny_unknown_fields", "tag", "flatten", "alias", "with"]
    );
}

// Enums without data.

/// The texts of the variants of `source`.
fn variants(source: &str) -> Vec<String> {
    match parse(tokens(source)).map(|model| model.shape) {
        Ok(Shape::Text(variants)) => variants.into_iter().map(|variant| variant.name).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn the_variants_are_the_values() {
    for (source, names) in [
        (
            "enum E { Red, DarkGreen = 4, r#Type }",
            ["Red", "DarkGreen", "Type"],
        ),
        (
            r#"#[serde(rename_all = "snake_case", rename = "Other")]
            enum E { Red, #[serde(rename = "GREEN")] DarkGreen, HTTPCode }"#,
            ["red", "GREEN", "h_t_t_p_code"],
        ),
        (
            r#"#[serde(rename_all = "SCREAMING-KEBAB-CASE")] enum E { Red, DarkGreen, V2 }"#,
            ["RED", "DARK-GREEN", "V2"],
        ),
    ] {
        assert_eq!(variants(source), names, "{source}");
    }
}

#[test]
fn an_enum_that_is_not_only_names_is_rejected_at_the_cause() {
    let data = "`#[derive(Schema)]` supports enums whose variants hold no data only; write the `impl Schema` by hand";
    for (source, message, text) in [
        ("enum E { A, B(u8) }", data, "(u8)"),
        ("enum E { A, B {} }", data, "{}"),
        (
            "enum E {}",
            "`#[derive(Schema)]` does not support an enum without variants: no value could be sent",
            "E",
        ),
        (
            r#"enum E { A, #[serde(rename = "A")] B }"#,
            "two variants have the JSON name `A`",
            "B",
        ),
    ] {
        assert_eq!(error(source), (message.to_owned(), text.to_owned()));
    }
}

#[test]
fn other_serde_attributes_of_an_enum_are_rejected_at_their_key() {
    let reason =
        "the schema lists one text for each variant, and only `rename` and `rename_all` say which";
    for key in ["untagged", "default", "deny_unknown_fields", "transparent"] {
        let source = format!("#[serde({key})] enum E {{ A }}");
        assert_eq!(error(&source), (unsupported(key, reason), key.to_owned()));
    }
    for key in ["skip", "other", "alias", "untagged", "skip_deserializing"] {
        let source = format!("enum E {{ #[serde({key} = \"x\")] A }}");
        assert_eq!(error(&source), (unsupported(key, reason), key.to_owned()));
    }
    assert_eq!(
        error(r#"enum E { #[serde(rename(serialize = "a"))] A }"#).1,
        "rename"
    );
}

#[test]
fn deprecation_is_allowed_where_a_variant_mentions_it() {
    let expanded = compact(&derive_schema(tokens("enum E { #[deprecated] A, B }")));
    assert_eq!(expanded.matches("#[allow(deprecated)]").count(), 3);
}
