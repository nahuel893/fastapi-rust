//! What `#[dependency]` accepts, what it rejects, where its errors point, and
//! what it expands to.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::str::FromStr;

use proc_macro2::TokenStream;

use super::{expand, parse};

const DB: &str = "async fn db() -> Result<Db, HttpError> { Ok(Db) }";

fn tokens(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap()
}

/// The text of `tokens` without whitespace.
fn compact(tokens: &TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

fn expanded(item: &str) -> String {
    compact(&expand(&TokenStream::new(), tokens(item)))
}

/// Every error `#[dependency(args)]` reports on `item`, as (message, the
/// source text it points at), in order.
fn errors(args: &str, item: &str) -> Vec<(String, String)> {
    let Err(error) = parse(&tokens(args), tokens(item)) else {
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

#[test]
fn the_expansion_is_the_function_and_a_dependency_that_calls_it() {
    let expected = tokens(
        r#"
        async fn db() -> Result<Db, HttpError> { Ok(Db) }

        #[doc = "The dependency `db`: ask for its value with `Depends<db>`, or replace it with `FastApi::override_dependency::<db, _>`."]
        #[allow(non_camel_case_types)]
        struct db {}

        impl ::fastapi_rust::Dependency for db {
            type Value = <Result<Db, HttpError> as ::fastapi_rust::DependencyResult>::Value;

            fn describe(
                route: &::fastapi_rust::RouteInfo<'_>,
                operation: &mut ::fastapi_rust::Operation,
            ) -> ::core::result::Result<(), ::fastapi_rust::OperationError> {
                ::fastapi_rust::DependencyFn::describe(&db, route, operation)
            }

            async fn resolve(
                parts: &mut ::fastapi_rust::__private::Parts,
            ) -> ::core::result::Result<Self::Value, ::fastapi_rust::__private::Response> {
                ::fastapi_rust::DependencyFn::call(db, parts).await
            }
        }
        "#,
    );

    assert_eq!(expanded(DB), compact(&expected));
}

#[test]
fn attributes_documentation_and_visibility_are_kept() {
    let expanded = expanded(&format!(
        "/// The database.\n#[cfg(feature = \"db\")] #[deprecated(note = \"use v2\")] pub(crate) {DB}"
    ));

    for part in [
        "#[doc=\"Thedatabase.\"]",
        "#[cfg(feature=\"db\")]#[deprecated(note=\"usev2\")]#[doc=\"Thedependency",
        "pub(crate)structdb{}",
        "#[cfg(feature=\"db\")]#[allow(deprecated)]impl::fastapi_rust::Dependency",
    ] {
        assert!(expanded.contains(part), "{part} in {expanded}");
    }
}

#[test]
fn raw_identifiers_keep_their_prefix() {
    let expanded = expanded("async fn r#type() -> Result<u8, E> { Ok(1) }");

    assert!(expanded.contains("`Depends<r#type>`"), "{expanded}");
    assert!(expanded.contains("structr#type{}"), "{expanded}");
}

#[test]
fn every_other_function_is_rejected_where_it_is_wrong() {
    for (args, item, message, text) in [
        (
            "scope = 1",
            DB,
            "`#[dependency]` takes no arguments: remove them",
            "scope = 1",
        ),
        (
            "",
            "struct Db {}",
            "`#[dependency]` goes on the `async fn` that makes the value",
            "struct Db {}",
        ),
        (
            "",
            "fn db() -> Result<Db, E> {}",
            "a dependency must be an `async fn`: write `async fn db(..)`",
            "fn",
        ),
        (
            "",
            "const async fn db() -> Result<Db, E> {}",
            "a dependency cannot be a `const fn`: remove `const`",
            "const",
        ),
        (
            "",
            "async unsafe fn db() -> Result<Db, E> {}",
            "a dependency cannot be `unsafe`: the router calls it with no way to uphold its safety contract; remove `unsafe` and keep the `unsafe` block inside the body",
            "unsafe",
        ),
        (
            "",
            "async extern \"C\" fn db() -> Result<Db, E> {}",
            "a dependency cannot have an ABI: remove `extern`",
            "extern \"C\"",
        ),
        (
            "",
            "async fn db<T>() -> Result<T, E> {}",
            "a dependency cannot be generic: `Depends` names one concrete function; write one function for each type",
            "<T>",
        ),
        (
            "",
            "async fn db(&self) -> Result<Db, E> {}",
            "a dependency is a free function, not a method: move it out of the `impl` block and take what it needs as arguments",
            "&self",
        ),
        (
            "",
            "async fn db(pool: impl Pool) -> Result<Db, E> {}",
            "a dependency cannot be generic: `Depends` names one concrete function; give this argument a concrete type instead of `impl Trait`",
            "impl Pool",
        ),
        (
            "",
            "async fn db(a: u8) {}",
            "a dependency must return a `Result` with its value, as in `-> Result<Db, HttpError>`",
            "async fn db(a: u8)",
        ),
        (
            "",
            "async fn db() -> Result<impl Clone, E> {}",
            "a dependency must name the type of its value: write a concrete type instead of `impl Trait`",
            "impl Clone",
        ),
    ] {
        assert_eq!(
            errors(args, item),
            [(message.to_owned(), text.to_owned())],
            "{item}"
        );
    }
}

#[test]
fn every_problem_is_reported_and_the_function_is_kept() {
    let item = "fn db<T>() {}";
    let found: Vec<String> = errors("1", item)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert_eq!(found, ["1", "fn", "<T>"]);

    let expanded = compact(&expand(&tokens("1"), tokens(item)));
    assert!(expanded.starts_with("::core::compile_error!"), "{expanded}");
    assert!(expanded.ends_with(&compact(&tokens(item))), "{expanded}");
}
