//! What the route attributes accept, what they reject, where their errors
//! point, and what they expand to.
//!
//! The tests parse source text, so every span has a position, and check
//! the message of each error and the text it points at.

// A failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::str::FromStr;

use proc_macro2::TokenStream;

use super::{Method, expand, parse};
use crate::options::documentation;
use crate::path_template::PathTemplate;

fn tokens(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap()
}

/// The text of `tokens` without whitespace, so that two token streams
/// compare equal whatever spacing their punctuation was printed with.
fn compact(tokens: &TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

/// Every error `#[get(args)]` reports on `item`, as (message, the source
/// text it points at), in order.
fn errors(args: &str, item: &str) -> Vec<(String, String)> {
    let Err(error) = parse(Method::Get, tokens(args), tokens(item)) else {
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

/// The one error `#[get(args)]` reports on `item`.
fn error(args: &str, item: &str) -> (String, String) {
    let mut errors = errors(args, item);
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0)
}

const HANDLER: &str = "async fn read_item() -> String { String::new() }";

// Accepted: what each attribute expands to.

#[test]
fn the_expansion_is_the_function_and_a_route_that_calls_the_engine() {
    let expanded = expand(
        Method::Get,
        tokens(r#""/items/{id}""#),
        tokens("async fn read_item(Path(id): Path<u32>) -> String { id.to_string() }"),
    );

    let expected = tokens(
        r#"
        async fn read_item(Path(id): Path<u32>) -> String { id.to_string() }

        #[doc = "The route `GET /items/{id}`, handled by `read_item`: register it with `FastApi::add_route::<read_item>()`."]
        #[allow(non_camel_case_types)]
        struct read_item {}

        impl ::fastapi_rust::Route for read_item {
            fn register(router: ::fastapi_rust::ApiRouter) -> ::fastapi_rust::ApiRouter {
                ::fastapi_rust::ApiRouter::route(
                    router,
                    ::fastapi_rust::Method::Get,
                    "/items/{id}",
                    ::fastapi_rust::RouteOptions::named("read_item"),
                    read_item,
                )
            }
        }
        "#,
    );
    assert_eq!(compact(&expanded), compact(&expected));
}

#[test]
fn each_attribute_registers_its_method() {
    for (method, call, http) in [
        (Method::Get, "Method::Get,", "GET"),
        (Method::Post, "Method::Post,", "POST"),
        (Method::Put, "Method::Put,", "PUT"),
        (Method::Patch, "Method::Patch,", "PATCH"),
        (Method::Delete, "Method::Delete,", "DELETE"),
    ] {
        let expanded = compact(&expand(method, tokens(r#""/items""#), tokens(HANDLER)));

        assert!(expanded.contains(call), "{expanded}");
        assert!(expanded.contains(&format!("`{http}/items`")), "{expanded}");
    }
}

#[test]
fn attributes_documentation_and_visibility_are_kept() {
    let expanded = compact(&expand(
        Method::Get,
        tokens(r#""/""#),
        tokens(
            "/// Reads the item.\n#[must_use]\n#[cfg(feature = \"items\")]\npub(crate) async fn read_item() -> String { String::new() }",
        ),
    ));

    let function = compact(&tokens(
        "/// Reads the item.\n#[must_use]\n#[cfg(feature = \"items\")]\npub(crate) async fn read_item()",
    ));
    assert!(expanded.starts_with(&function), "{expanded}");
    // The route goes wherever the function goes: same visibility, same
    // `cfg`, so a disabled handler leaves no route naming it.
    assert!(
        expanded.contains(r#"#[cfg(feature="items")]#[doc="Theroute"#),
        "{expanded}"
    );
    assert!(
        expanded.contains("pub(crate)structread_item{}"),
        "{expanded}"
    );
    assert!(
        expanded.contains(&compact(&tokens(
            "#[cfg(feature = \"items\")] impl ::fastapi_rust::Route"
        ))),
        "{expanded}"
    );
}

#[test]
fn the_route_of_a_deprecated_handler_is_deprecated_too() {
    let expanded = compact(&expand(
        Method::Get,
        tokens(r#""/""#),
        tokens(&format!("#[deprecated(note = \"use v2\")] {HANDLER}")),
    ));

    assert!(
        expanded.contains(r#"#[deprecated(note="usev2")]#[doc="Theroute"#),
        "{expanded}"
    );
}

#[test]
fn a_deprecated_handler_is_registered_without_a_warning() {
    let expanded = compact(&expand(
        Method::Get,
        tokens(r#""/""#),
        tokens(&format!("#[deprecated] {HANDLER}")),
    ));
    assert!(
        expanded.contains("#[allow(deprecated)]impl::fastapi_rust::Route"),
        "{expanded}"
    );

    let expanded = compact(&expand(Method::Get, tokens(r#""/""#), tokens(HANDLER)));
    assert!(!expanded.contains("deprecated"), "{expanded}");
}

#[test]
fn raw_identifiers_keep_their_prefix_in_the_documentation() {
    let expanded = expand(
        Method::Get,
        tokens(r#""/""#),
        tokens("async fn r#type() -> String { String::new() }"),
    );
    let expanded = expanded.to_string();

    // `add_route::<type>()` would not compile: `type` is a keyword.
    assert!(
        expanded.contains("handled by `r#type`: register it with `FastApi::add_route::<r#type>()`"),
        "{expanded}"
    );
    assert!(expanded.contains("struct r#type"), "{expanded}");
}

#[test]
fn a_where_clause_without_generic_parameters_is_accepted() {
    assert_eq!(
        errors(
            r#""/""#,
            "async fn read_item() -> String where String: Clone { String::new() }"
        ),
        []
    );
}

// Rejected: the argument.

#[test]
fn a_missing_path_is_rejected() {
    assert_eq!(
        error("", HANDLER).0,
        r#"`#[get]` needs the route path, as in `#[get("/items/{id}")]`"#
    );
}

#[test]
fn an_argument_that_is_not_a_string_literal_is_rejected_at_it() {
    let message =
        r#"the route path must be a string literal, as in `#[get("/items/{id}")]`"#.to_owned();
    for (args, text) in [
        ("42", "42"),
        ("PATH", "PATH"),
        (r#"b"/items""#, r#"b"/items""#),
        ("concat!(\"/a\", \"/b\")", "concat"),
        (r#"path = "/items""#, "path"),
    ] {
        assert_eq!(
            error(args, HANDLER),
            (message.clone(), text.to_owned()),
            "{args}"
        );
    }
}

const OPTIONS: &str = "`tags`, `summary`, `description`, `operation_id`, `deprecated`, `include_in_schema` and `dependencies`";

#[test]
fn what_is_not_an_option_is_rejected_at_its_first_token() {
    let comma = "expected `,` and an option, as in `, tags = [\"items\"]`".to_owned();
    let option =
        format!("expected an option, as in `tags = [\"items\"]`: the options are {OPTIONS}");
    for (args, message, text) in [
        (r#""/a" tags"#, comma, "tags"),
        (r#""/a", "/b""#, option.clone(), r#""/b""#),
        (r#""/a", tags = [], = 3"#, option, "="),
        (
            r#""/a", tags"#,
            "expected a value: `tags = ...`".to_owned(),
            "tags",
        ),
        (
            r#""/a", tags("b")"#,
            "expected a value: `tags = ...`".to_owned(),
            "tags",
        ),
    ] {
        assert_eq!(error(args, HANDLER), (message, text.to_owned()), "{args}");
    }
}

#[test]
fn every_wrong_option_is_reported_at_it() {
    let tags = "`tags` is a list of string literals: `tags = [\"items\"]`";
    let dependencies =
        "`dependencies` is a list of `#[dependency]` functions: `dependencies = [current_user]`";
    let args = r#""/a b", tags = "x", tags = [X], summary = 3, deprecated = "yes",
        dependencies = [f()], status_code = 201, response_model = Item, nope = 1,
        include_in_schema = true, include_in_schema = true"#;

    let found = errors(args, "fn read_item() {}");

    let said = |name: &str| {
        format!(
            "`{name}` is not an option: the return type of the function says it, as in `-> Created<Json<Item>>`"
        )
    };
    let unknown = format!("unknown option `nope`: the options are {OPTIONS}");
    let (status_code, response_model) = (said("status_code"), said("response_model"));
    let expected = [
        (tags, r#""x""#),
        (tags, "X"),
        ("`summary` is a string literal: `summary = \"...\"`", "3"),
        ("`deprecated` is `true` or `false`", r#""yes""#),
        (dependencies, "f()"),
        (&status_code, "status_code"),
        (&response_model, "response_model"),
        (&unknown, "nope"),
        ("`include_in_schema` is given twice", "include_in_schema"),
    ];
    assert_eq!(found.len(), expected.len() + 2, "{found:?}");
    assert_eq!(found[0].1, r#""/a b""#);
    assert_eq!(found[found.len() - 1].1, "fn");
    for (found, (message, text)) in found[1..].iter().zip(expected) {
        assert_eq!((found.0.as_str(), found.1.as_str()), (message, text));
    }
}

#[test]
fn the_options_go_to_the_route() {
    let expanded = compact(&expand(
        Method::Get,
        tokens(
            r#""/a", tags = ["x", "y",], summary = "S", description = "D", operation_id = "o",
            deprecated = true, include_in_schema = false, dependencies = [user, auth::admin],"#,
        ),
        tokens(&format!("/// Not used.\n{HANDLER}")),
    ));

    let options = compact(&tokens(
        r#"::fastapi_rust::RouteOptions::named("read_item")
            .tag("x").tag("y").summary("S").description("D").operation_id("o")
            .deprecated(true).include_in_schema(false)
            .depends::<user>().depends::<auth::admin>(),"#,
    ));
    assert!(expanded.contains(&options), "{expanded}");
}

#[test]
fn a_doc_comment_is_the_description() {
    for (doc, description) in [
        ("/// One.", "One."),
        ("///\n/// One.\n///\n///   - two  \n///", "One.\n\n  - two"),
        ("///One.\n/// Two.", "One.\n Two."),
        (
            "/** One.\n   * Two.\n   *\n   *  Three.\n */",
            "One.\nTwo.\n\n Three.",
        ),
        ("/** One.\n\n    * a\n    b\n */", "One.\n\n* a\nb"),
        (
            "/// One.\n#[doc = include_str!(\"x\")]\n#[doc(hidden)]",
            "One.",
        ),
        (
            "#[doc = \"One.\"]\n#[must_use]\n#[doc = \"Two.\"]",
            "One.\nTwo.",
        ),
        ("///   \n///", ""),
        ("", ""),
    ] {
        let item = tokens(&format!("{doc}\n{HANDLER}"));
        let function: syn::ItemFn = syn::parse2(item).unwrap();
        assert_eq!(documentation(&function.attrs), description, "{doc}");
    }
}

#[test]
fn a_suffixed_string_is_rejected_at_it() {
    assert_eq!(
        error(r#""/a"suffix"#, HANDLER),
        (
            "the route path cannot have a suffix: write it as a plain string literal".to_owned(),
            r#""/a"suffix"#.to_owned()
        )
    );
}

/// Templates on both sides of each rule of `PathTemplate`'s grammar.
const TEMPLATES: [&str; 27] = [
    "/",
    "/items",
    "/items/",
    "/a//b",
    "/items/{id}",
    "/users/{user_id}/items/{item_id}",
    "/{_x9}",
    "/a-._~!$&'()*+,;=:@",
    "/v1:@x",
    "",
    "items",
    "/{id",
    "/id}",
    "/{{id}}",
    "/{}",
    "/{9id}",
    "/{file_path:path}",
    "/item-{id}",
    "/{a}-{b}",
    "/{id}/{id}",
    "/a b",
    "/a?b",
    "/caf\u{e9}",
    "/%20",
    "/:id",
    "/*rest",
    "/{a}/{b}/{c}/{d}/{e}/{f}/{g}/{h}/{i}/{j}/{k}/{l}/{m}/{n}/{o}/{p}/{q}/{r}/{s}/{t}/{u}/{v}/{w}/{x}/{y}/{z}",
];

#[test]
fn the_path_is_checked_by_the_grammar_the_app_checks_at_build_time() {
    for template in TEMPLATES {
        let literal = format!("{template:?}");
        let found = errors(&literal, HANDLER);

        match PathTemplate::parse(template) {
            // The path of a route that is the prefix of its router.
            _ if template.is_empty() => assert_eq!(found, []),
            Ok(_) => assert_eq!(found, [], "{template}"),
            Err(runtime) => assert_eq!(
                found,
                [(format!("invalid route path: {runtime}"), literal.clone())],
                "{template}"
            ),
        }
    }
}

#[test]
fn the_grammar_table_has_valid_and_invalid_templates() {
    let valid = TEMPLATES
        .iter()
        .filter(|template| PathTemplate::parse(template).is_ok())
        .count();

    assert_eq!(valid, 9);
}

#[test]
fn a_raw_string_path_is_read_as_its_value() {
    assert_eq!(errors(r##"r#"/items/{id}"#"##, HANDLER), []);
}

// Rejected: the item.

#[test]
fn a_function_that_is_not_async_is_rejected_at_fn() {
    assert_eq!(
        error(r#""/""#, "fn read_item() -> String { String::new() }"),
        (
            "a route handler must be an `async fn`: write `async fn read_item(..)`".to_owned(),
            "fn".to_owned()
        )
    );
}

#[test]
fn qualifiers_a_handler_cannot_have_are_rejected_at_their_keyword() {
    for (item, message, text) in [
        (
            "const async fn read_item() {}",
            "a route handler cannot be a `const fn`: remove `const`",
            "const",
        ),
        (
            "async unsafe fn read_item() {}",
            "a route handler cannot be `unsafe`: the router calls it with no way to uphold its safety contract; remove `unsafe` and keep the `unsafe` block inside the body",
            "unsafe",
        ),
        (
            r#"async extern "C" fn read_item() {}"#,
            "a route handler cannot have an ABI: remove `extern`",
            r#"extern "C""#,
        ),
    ] {
        assert_eq!(
            error(r#""/""#, item),
            (message.to_owned(), text.to_owned()),
            "{item}"
        );
    }
}

#[test]
fn a_method_is_rejected_at_its_receiver() {
    let message = "a route handler is a free function, not a method: move it out of the `impl` block and take what it needs as arguments";
    for (item, text) in [
        ("async fn read_item(&self) {}", "&self"),
        ("async fn read_item(self: Arc<Self>) {}", "self: Arc<Self>"),
    ] {
        assert_eq!(
            error(r#""/""#, item),
            (message.to_owned(), text.to_owned()),
            "{item}"
        );
    }
}

#[test]
fn a_generic_handler_is_rejected_at_its_parameters() {
    let message = "a route handler cannot be generic: a route needs one concrete function; register an instance by hand, as in `app.get(path, read_item::<u32>)`";
    for (item, text) in [
        ("async fn read_item<T>() {}", "<T>"),
        ("async fn read_item<'a>() {}", "<'a>"),
        ("async fn read_item<T>() where T: Clone {}", "<T>"),
    ] {
        assert_eq!(
            error(r#""/""#, item),
            (message.to_owned(), text.to_owned()),
            "{item}"
        );
    }
}

#[test]
fn an_impl_trait_argument_is_rejected_at_its_type() {
    let message = "a route handler cannot be generic: a route needs one concrete function; give this argument a concrete type instead of `impl Trait`";
    for (item, text) in [
        ("async fn read_item(_: impl Clone) {}", "impl Clone"),
        (
            "async fn read_item(id: u32, Json(items): Json<Vec<impl Clone + Send>>) {}",
            "impl Clone + Send",
        ),
        (
            "async fn read_item(f: &(impl Fn() -> u8)) {}",
            "impl Fn() -> u8",
        ),
        (
            "async fn read_item(pair: (u8, [impl Copy; 2])) {}",
            "impl Copy",
        ),
    ] {
        assert_eq!(
            error(r#""/""#, item),
            (message.to_owned(), text.to_owned()),
            "{item}"
        );
    }
}

#[test]
fn an_item_that_is_not_a_function_is_rejected_at_it() {
    for item in ["struct Item {}", "const ID: u32 = 1;", "mod items {}"] {
        assert_eq!(
            error(r#""/""#, item),
            (
                "`#[get]` goes on the `async fn` that handles the route".to_owned(),
                item.to_owned()
            ),
            "{item}"
        );
    }
}

#[test]
fn every_problem_is_reported_in_source_order() {
    let found: Vec<String> = errors(
        r#""items""#,
        "const fn read_item<T>(&self, a: impl Clone, b: u8, c: impl Copy) {}",
    )
    .into_iter()
    .map(|(_, text)| text)
    .collect();

    assert_eq!(
        found,
        [
            r#""items""#,
            "const",
            "fn",
            "<T>",
            "&self",
            "impl Clone",
            "impl Copy"
        ]
    );
}

#[test]
fn a_rejected_route_keeps_the_function_and_adds_no_route() {
    let item = "fn read_item() -> String { String::new() }";
    let expanded = compact(&expand(Method::Get, tokens(r#""items""#), tokens(item)));

    assert!(expanded.starts_with("::core::compile_error!"), "{expanded}");
    assert!(expanded.ends_with(&compact(&tokens(item))), "{expanded}");
    assert!(!expanded.contains("::fastapi_rust"), "{expanded}");
}
