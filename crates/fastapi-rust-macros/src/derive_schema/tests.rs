//! What the derive accepts, what it rejects, and where its errors point.
//!
//! The tests parse source text, so every span has a position, and check
//! the message of each error and the text it points at.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::str::FromStr;

use proc_macro2::TokenStream;

use super::{derive_schema, parse};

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
        "pub struct Item { name: String, description: Option<String> }",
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
                    ::fastapi_rust::JsonSchema::Object(
                        ::fastapi_rust::ObjectSchema::new()
                            .required("name", definitions.schema_of::<String>())
                            .optional("description", definitions.schema_of::<Option<String>>())
                    )
                });
            }
        }
        "#,
    );
    assert_eq!(compact(&expanded), compact(&expected));
}

#[test]
fn raw_identifiers_lose_their_prefix() {
    let expanded = derive_schema(tokens("struct r#Loop { r#type: String }")).to_string();

    assert!(expanded.contains(r#"reference ("Loop")"#), "{expanded}");
    assert!(expanded.contains(r#"required ("type""#), "{expanded}");
}

#[test]
fn every_spelling_of_option_is_optional_and_nothing_else_is() {
    for (ty, method) in [
        ("Option<u8>", "optional"),
        ("std::option::Option<u8>", "optional"),
        ("::core::option::Option<Vec<u8>>", "optional"),
        ("Vec<Option<u8>>", "required"),
        ("Box<Option<u8>>", "required"),
        ("OptionLike<u8>", "required"),
        ("Option", "required"),
    ] {
        let expanded = derive_schema(tokens(&format!("struct S {{ f: {ty} }}"))).to_string();
        assert!(
            expanded.contains(&format!(". {method} (\"f\"")),
            "{ty}: {expanded}"
        );
    }
}

// Rejected: what is not a struct with named fields.

#[test]
fn an_enum_is_rejected_at_its_keyword() {
    assert_eq!(
        error("enum Color { Red, Green }"),
        (
            "`#[derive(Schema)]` supports structs with named fields only, not enums; write the `impl Schema` by hand".to_owned(),
            "enum".to_owned()
        )
    );
}

#[test]
fn a_union_is_rejected_at_its_keyword() {
    assert_eq!(
        error("union Bits { a: u8, b: i8 }"),
        (
            "`#[derive(Schema)]` supports structs with named fields only, not unions; write the `impl Schema` by hand".to_owned(),
            "union".to_owned()
        )
    );
}

#[test]
fn a_tuple_struct_is_rejected_at_its_fields() {
    assert_eq!(
        error("struct Pair(u8, u8);"),
        (
            "`#[derive(Schema)]` supports structs with named fields only, not tuple structs; write the `impl Schema` by hand".to_owned(),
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
            "`#[derive(Schema)]` supports structs with named fields only, not unit structs; write the `impl Schema` by hand".to_owned(),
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
fn a_generic_enum_reports_both_problems() {
    let messages: Vec<String> = errors("enum Either<L, R> { Left(L), Right(R) }")
        .into_iter()
        .map(|(_, text)| text)
        .collect();

    assert_eq!(messages, ["<L, R>", "enum"]);
}

#[test]
fn a_rejected_type_expands_to_compile_errors_only() {
    let expanded = compact(&derive_schema(tokens("enum Color { Red }")));

    assert!(expanded.starts_with("::core::compile_error!"), "{expanded}");
    assert!(!expanded.contains("::fastapi_rust"), "{expanded}");
}

// serde attributes: what changes the JSON shape is read or rejected.

/// The property list the derive generates for `source`, as
/// `.required("name", ..)`/`.optional("name", ..)` calls, compacted.
fn properties(source: &str) -> Vec<String> {
    let expanded = compact(&derive_schema(tokens(source)));
    expanded
        .split(").")
        .filter_map(|call| {
            let call = call.trim_start_matches("::fastapi_rust::ObjectSchema::new()");
            let call = call.trim_start_matches('.');
            let (method, rest) = call.split_once("(\"")?;
            let (name, _) = rest.split_once('"')?;
            matches!(method, "required" | "optional").then(|| format!("{method} {name}"))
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
            "required id",
            "required first-name",
            "optional tags",
            "optional limit",
            "optional note",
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
fn skip_serializing_if_is_rejected_on_a_required_field() {
    assert_eq!(
        error(r#"struct Item { #[serde(skip_serializing_if = "String::is_empty")] name: String }"#),
        (
            unsupported(
                "skip_serializing_if",
                "answers may leave the field out, but requests must have it, and one schema describes both; make the field optional with `Option<..>` or `#[serde(default)]`"
            ),
            "skip_serializing_if".to_owned()
        )
    );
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
