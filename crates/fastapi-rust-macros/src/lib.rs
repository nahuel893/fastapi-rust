//! Procedural macros for fastapi-rust.
//!
//! Rust requires procedural macros to live in a crate of their own, so they
//! are kept here and re-exported by the `fastapi-rust` crate: use them as
//! `fastapi_rust::Schema`, never from this crate directly. The route
//! attributes (`#[get("/...")]`) arrive in roadmap step 13.

mod derive_schema;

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
/// Anything but a struct with named fields is rejected at compile time,
/// with an error that points at the cause. An enum:
///
/// ```compile_fail
/// use fastapi_rust::Schema;
///
/// #[derive(Schema)]
/// enum Color {
///     Red,
///     Green,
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
