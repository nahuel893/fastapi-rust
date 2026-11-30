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

#[test]
fn a_serde_attribute_is_rejected_for_now() {
    assert_eq!(
        error("struct Item { #[serde(default)] tags: Vec<String> }"),
        (
            "`#[derive(Schema)]` does not read `serde` attributes yet".to_owned(),
            "#[serde(default)]".to_owned()
        )
    );
}
