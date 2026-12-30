//! Procedural macros for fastapi-rust.
//!
//! Rust requires procedural macros to live in a crate of their own, so they
//! are kept here and re-exported by the `fastapi-rust` crate: use them as
//! `fastapi_rust::Schema` and `fastapi_rust::get`, never from this crate
//! directly.

mod dependency;
mod derive_schema;
mod function;
mod options;
// The path grammar of the app, compiled here too, so that the route
// attributes check a path by the very rules the app applies when the route
// is registered. A proc-macro crate cannot use items of `fastapi-rust` (that
// crate depends on this one), and `cargo package` takes no file from outside
// the crate, so this is a copy, which `tests/path_template_copy.rs` keeps
// identical. Only `parse` and the error's `Display` are used here.
#[allow(dead_code)]
mod path_template;
mod route;

use route::Method;

/// Derives `fastapi_rust::Schema` for a struct with named fields.
///
/// The struct is documented once, under its name, in the OpenAPI document's
/// `components.schemas`, and referred to by that name everywhere it
/// appears. The generated impl is the one a user would write by hand with
/// `ObjectSchema` and `Definitions::define`:
///
/// - `schema()` returns `JsonSchema::reference("<Name>")`;
/// - `definitions` defines `<Name>` as an object with one property per
///   field, in declaration order, each field's schema asked for with
///   `Definitions::schema_of`, so that the named schemas of the fields are
///   registered too (recursive types included);
/// - a field is optional when serde accepts an object without it: when it
///   has a serde default, or when its type's `Schema::OPTIONAL` is true.
///   serde reads a missing field through the type's own `Deserialize`, so
///   the decision is the type's, not its spelling's: `Option<T>`,
///   `Box<Option<T>>` and any alias of `Option` are optional, a user type
///   that happens to be named `Option` is not. Every other field is
///   required.
///
/// The schema describes what serde reads and writes, so the `serde`
/// attributes are read too. Supported, with the effect serde gives them:
///
/// | Attribute | Effect on the schema |
/// |-----------|----------------------|
/// | `#[serde(rename = "Name")]` on the struct | the component name |
/// | `#[serde(rename_all = "...")]` on the struct | every property name, by serde's rule |
/// | `#[serde(default)]`, `#[serde(default = "...")]` on the struct | every property optional |
/// | `#[serde(rename = "...")]` on a field | the property name |
/// | `#[serde(default)]`, `#[serde(default = "...")]` on a field | the property optional |
/// | `#[serde(skip)]` on a field | the property left out |
/// | `#[serde(skip_serializing_if = "...")]` on an optional field | none: the property is already optional |
/// | `#[serde(crate = "...")]`, `#[serde(expecting = "...")]` on the struct | none |
///
/// Every other serde attribute is rejected at compile time, with an error
/// at its key: `flatten`, `alias`, `deny_unknown_fields`, `tag`,
/// `untagged`, `transparent`, `from`, `into`, `with` and the rest change
/// the JSON shape in ways the schema cannot describe, and ignoring them
/// would publish a schema that differs from the behavior. Two fields with
/// one JSON name are rejected too. `skip_serializing_if` on a required field
/// (no default, and a type whose `Schema::OPTIONAL` is false) is a compile
/// error from a `const` assertion the derive generates, pointing at the
/// attribute's key.
///
/// When the struct or one of its fields is `#[deprecated]` or allows
/// `deprecated`, the generated code allows it too, as serde's does.
///
/// Generated code names everything by its full path (`::fastapi_rust::..`),
/// so it needs no import, but the crate must be a dependency under the name
/// `fastapi_rust`.
///
/// Two types with the same name (in two modules) claim the same component
/// name; the app reports it as `SchemaError::NameConflict` when it is built,
/// as for hand-written impls.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Definitions, Schema};
///
/// #[derive(Schema)]
/// struct Item {
///     name: String,
///     tags: Option<Vec<String>>,
/// }
///
/// let mut definitions = Definitions::new();
/// let schema = definitions.schema_of::<Item>();
///
/// assert_eq!(schema.to_value().to_string(), r##"{"$ref":"#/components/schemas/Item"}"##);
/// let components = definitions.finish().unwrap();
/// assert_eq!(components[0].0, "Item");
/// assert_eq!(
///     components[0].1.to_value().to_string(),
///     r#"{"type":"object","properties":{"name":{"type":"string"},"tags":{"anyOf":[{"type":"array","items":{"type":"string"}},{"type":"null"}]}},"required":["name"]}"#,
/// );
/// ```
///
/// An enum whose variants hold no data is a string with those values. It
/// also gets `FromParam`, to be read from the path, the query, headers and
/// cookies, and `From<Color> for serde_json::Value`, which a default needs.
/// `rename`, `rename_all` and the `rename` of a variant are read:
///
/// ```
/// use fastapi_rust::{Definitions, FromParam, Schema};
///
/// #[derive(Debug, PartialEq, Schema, serde::Serialize, serde::Deserialize)]
/// #[serde(rename_all = "lowercase")]
/// enum Color {
///     Red,
///     Green,
/// }
///
/// let mut definitions = Definitions::new();
/// let _ = definitions.schema_of::<Color>();
/// let components = definitions.finish().unwrap();
/// assert_eq!(components[0].1.to_value().to_string(), r#"{"type":"string","enum":["red","green"]}"#);
///
/// assert_eq!(Color::from_param("red"), Ok(Color::Red));
/// let error = Color::from_param("blue").unwrap_err();
/// assert_eq!(error.message(), "Input should be 'red' or 'green'");
/// ```
///
/// Any other type is rejected at compile time, with an error that points at
/// the cause. An enum with data:
///
/// ```compile_fail
/// use fastapi_rust::Schema;
///
/// #[derive(Schema)]
/// enum Shape {
///     Circle(f64),
///     Point,
/// }
/// ```
///
/// A serde attribute the schema cannot follow:
///
/// ```compile_fail
/// use fastapi_rust::Schema;
///
/// #[derive(Schema, serde::Deserialize)]
/// #[serde(deny_unknown_fields)]
/// struct Item {
///     name: String,
/// }
/// ```
///
/// `skip_serializing_if` on a field serde requires, even when its type is
/// named `Option`: the check is on the type, not its name.
///
/// ```compile_fail
/// use fastapi_rust::{JsonSchema, Schema};
///
/// mod not_std {
///     #[derive(serde::Serialize, serde::Deserialize)]
///     pub struct Option<T>(pub T);
/// }
///
/// impl Schema for not_std::Option<String> {
///     fn schema() -> JsonSchema {
///         JsonSchema::String
///     }
/// }
///
/// fn never<T>(_: &T) -> bool {
///     false
/// }
///
/// #[derive(Schema, serde::Serialize, serde::Deserialize)]
/// struct Item {
///     #[serde(skip_serializing_if = "never")]
///     name: not_std::Option<String>,
/// }
/// ```
///
/// A generic struct, whose instances would all claim one name:
///
/// ```compile_fail
/// use fastapi_rust::Schema;
///
/// #[derive(Schema)]
/// struct Page<T> {
///     items: Vec<T>,
/// }
/// ```
#[proc_macro_derive(Schema)]
pub fn derive_schema(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    derive_schema::derive_schema(input.into()).into()
}

/// Declares the handler of `GET` requests to a path: `#[get("/items/{id}")]`,
/// the `@app.get("/items/{item_id}")` of FastAPI.
///
/// The function is left as it is, an ordinary `async fn` that can still be
/// called directly or registered by hand. Next to it, the attribute
/// generates a type with the same name (types and functions live in
/// separate namespaces, so the two do not clash) implementing
/// `fastapi_rust::Route`, so that `app.add_route::<read_item>()` registers
/// the route. It works in an `ApiRouter` too.
///
/// # Options
///
/// After the path, in any order, as in FastAPI:
///
/// - `tags = ["items"]`: the groups of the route in `/docs`.
/// - `summary = "..."`: its title. Without it, the name of the function:
///   `read_item` is "Read Item".
/// - `description = "..."`: its text, in Markdown. Without it, **the doc
///   comment of the function**, which is therefore public.
/// - `operation_id = "..."`: its name in generated clients.
/// - `deprecated = true`: marks it in the document. Rust's own
///   `#[deprecated]` is for callers of the function and does not.
/// - `include_in_schema = false`: leaves it out of the document.
/// - `dependencies = [current_user]`: `#[dependency]` functions that run
///   before the handler, for their effect.
///
/// For `#[get("/items/{id}")]` on `read_item`, the generated code is:
///
/// ```text
/// #[doc = "The route `GET /items/{id}`, handled by `read_item`: ..."]
/// #[allow(non_camel_case_types)]
/// struct read_item {}
///
/// impl ::fastapi_rust::Route for read_item {
///     fn register(router: ::fastapi_rust::ApiRouter) -> ::fastapi_rust::ApiRouter {
///         ::fastapi_rust::ApiRouter::route(
///             router,
///             ::fastapi_rust::Method::Get,
///             "/items/{id}",
///             ::fastapi_rust::RouteOptions::named("read_item"),
///             read_item,
///         )
///     }
/// }
/// ```
///
/// The type takes the function's visibility and `cfg` attributes, so a
/// route declared in a module is registered as
/// `app.add_route::<handlers::read_item>()`. It takes the function's
/// `#[deprecated]` attribute too, so `app.add_route::<old>()` warns as
/// `app.get(path, old)` does.
///
/// # Compile-time checks
///
/// The path is a string literal, checked by the grammar the app applies at
/// run time (see `fastapi_rust::PathTemplate`), so an invalid path is a
/// compile error at the literal. It may be empty, for a route that is the
/// prefix of its `ApiRouter`. An unknown option is a compile error too. The function must be a free `async fn`: not `const`,
/// `unsafe` or `extern`, not a method taking `self`, and not generic (no
/// type or lifetime parameter, no `impl Trait` argument; a `where` clause
/// alone is accepted). What
/// the app checks when the route is registered (a duplicate route, a
/// reserved path, a `Path<T>` that does not match the template, ...) is
/// still reported by `FastApi::into_router`, as for a hand-registered route.
///
/// # Limits
///
/// - A generic handler is rejected: the route needs one concrete function.
///   Register an instance by hand, `app.get(path, handler::<u32>)`. An
///   `impl Trait` argument makes the function generic too, and it has no
///   instance to name: give the argument a concrete type.
/// - Closures cannot carry attributes; register them by hand.
/// - The attribute goes on a free function. On an associated function of an
///   `impl` block, the generated type and impl cannot be placed, and the
///   compiler rejects them.
/// - A type named like the handler must not already exist in the same
///   module.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Path, get};
///
/// #[get("/items/{id}")]
/// async fn read_item(Path(id): Path<u32>) -> String {
///     format!("item {id}")
/// }
///
/// let router = FastApi::new().add_route::<read_item>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
///
/// With options:
///
/// ```
/// use fastapi_rust::{HttpError, dependency, get};
///
/// #[dependency]
/// async fn signed_in() -> Result<(), HttpError> {
///     Ok(())
/// }
///
/// /// The *newest* first.
/// #[get("/items", tags = ["items"], summary = "Every item", dependencies = [signed_in])]
/// async fn list_items() -> &'static str {
///     "everything"
/// }
/// ```
///
/// An invalid path does not compile:
///
/// ```compile_fail
/// use fastapi_rust::get;
///
/// #[get("/items/{id")]
/// async fn read_item() {}
/// ```
///
/// Nor does a function that is not `async`:
///
/// ```compile_fail
/// use fastapi_rust::get;
///
/// #[get("/")]
/// fn root() -> &'static str {
///     "Hello World"
/// }
/// ```
///
/// Registering the route of a deprecated handler warns, as registering the
/// handler does; denied, it does not compile:
///
/// ```compile_fail
/// #![deny(deprecated)]
/// use fastapi_rust::{FastApi, get};
///
/// #[get("/")]
/// #[deprecated(note = "use `root_v2`")]
/// async fn root() -> &'static str {
///     "Hello World"
/// }
///
/// let app = FastApi::new().add_route::<root>();
/// ```
///
/// Declaring it does not warn:
///
/// ```
/// #![deny(deprecated)]
/// use fastapi_rust::get;
///
/// #[get("/")]
/// #[deprecated(note = "use `root_v2`")]
/// async fn root() -> &'static str {
///     "Hello World"
/// }
/// ```
#[proc_macro_attribute]
pub fn get(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    route::expand(Method::Get, args.into(), item.into()).into()
}

/// Declares a dependency: what handlers and other dependencies ask for with
/// `Depends`, FastAPI's `Depends`.
///
/// It goes on an `async fn` that returns a `Result` with the value, whose
/// arguments are extractors that do not read the body: `State`, `Header`,
/// `Query`, `Path`, `Cookie`, `Cleanup` and other `Depends`. The function
/// stays as it is, and a type of the same name implements
/// `fastapi_rust::Dependency` by calling it.
///
/// The function is free, not generic, and names its return type.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{Depends, FastApi, HttpError, Json, State, dependency, get};
///
/// #[derive(Clone)]
/// struct Config {
///     page_size: u32,
/// }
///
/// #[dependency]
/// async fn page_size(State(config): State<Config>) -> Result<u32, HttpError> {
///     Ok(config.page_size)
/// }
///
/// #[get("/")]
/// async fn root(Depends(size): Depends<page_size>) -> Json<u32> {
///     Json(size)
/// }
///
/// let router = FastApi::new()
///     .state(Config { page_size: 20 })
///     .add_route::<root>()
///     .into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
///
/// A value that is not in a `Result` does not compile:
///
/// ```compile_fail
/// use fastapi_rust::dependency;
///
/// #[dependency]
/// async fn page_size() -> u32 {
///     20
/// }
/// ```
#[proc_macro_attribute]
pub fn dependency(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    dependency::expand(&args.into(), item.into()).into()
}

/// Declares the handler of `POST` requests to a path: `#[post("/items")]`,
/// the `@app.post("/items")` of FastAPI.
///
/// Registered with `app.add_route::<create_item>()`, which calls
/// `FastApi::post`. Same checks and limits as `#[get]`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, post};
///
/// #[post("/items")]
/// async fn create_item() -> &'static str {
///     "created"
/// }
///
/// let router = FastApi::new().add_route::<create_item>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[proc_macro_attribute]
pub fn post(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    route::expand(Method::Post, args.into(), item.into()).into()
}

/// Declares the handler of `PUT` requests to a path:
/// `#[put("/items/{id}")]`, the `@app.put("/items/{item_id}")` of FastAPI.
///
/// Registered with `app.add_route::<replace_item>()`, which calls
/// `FastApi::put`. Same checks and limits as `#[get]`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Path, put};
///
/// #[put("/items/{id}")]
/// async fn replace_item(Path(id): Path<u32>) -> String {
///     format!("replaced {id}")
/// }
///
/// let router = FastApi::new().add_route::<replace_item>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[proc_macro_attribute]
pub fn put(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    route::expand(Method::Put, args.into(), item.into()).into()
}

/// Declares the handler of `PATCH` requests to a path:
/// `#[patch("/items/{id}")]`, the `@app.patch("/items/{item_id}")` of
/// FastAPI.
///
/// Registered with `app.add_route::<update_item>()`, which calls
/// `FastApi::patch`. Same checks and limits as `#[get]`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Path, patch};
///
/// #[patch("/items/{id}")]
/// async fn update_item(Path(id): Path<u32>) -> String {
///     format!("updated {id}")
/// }
///
/// let router = FastApi::new().add_route::<update_item>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[proc_macro_attribute]
pub fn patch(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    route::expand(Method::Patch, args.into(), item.into()).into()
}

/// Declares the handler of `DELETE` requests to a path:
/// `#[delete("/items/{id}")]`, the `@app.delete("/items/{item_id}")` of
/// FastAPI.
///
/// Registered with `app.add_route::<delete_item>()`, which calls
/// `FastApi::delete`. Same checks and limits as `#[get]`.
///
/// # Examples
///
/// ```
/// use fastapi_rust::{FastApi, Path, delete};
///
/// #[delete("/items/{id}")]
/// async fn delete_item(Path(id): Path<u32>) -> String {
///     format!("deleted {id}")
/// }
///
/// let router = FastApi::new().add_route::<delete_item>().into_router()?;
/// # Ok::<(), fastapi_rust::BuildError>(())
/// ```
#[proc_macro_attribute]
pub fn delete(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    route::expand(Method::Delete, args.into(), item.into()).into()
}
