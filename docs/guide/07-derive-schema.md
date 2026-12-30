# Step 7: `#[derive(Schema)]`

Step 6 documented a struct with an `impl Schema` written by hand, next to
the struct, and warned that the two had to agree. This step generates that
impl from the struct with a derive macro, so they cannot drift apart:

```rust
use fastapi_rust::{FastApi, Json, Schema};
use serde::{Deserialize, Serialize};

#[derive(Schema, Serialize, Deserialize)]
struct Item {
    name: String,
    description: Option<String>,
    price: f64,
    tax: Option<f64>,
}

async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

let app = FastApi::new().post("/items", create_item);
```

`use fastapi_rust::Schema;` brings both the trait and the derive. The
published document is byte for byte the one of step 6's hand-written impl; a
test (`a_derived_impl_publishes_what_the_hand_written_impl_publishes` in
`tests/derive.rs`) compares the two.

## What FastAPI and Pydantic do

A Pydantic model is a class. When FastAPI builds the OpenAPI document, it
asks Pydantic for the JSON Schema of every model a route uses. Pydantic reads
the class at run time: its annotations (`name: str`), its defaults
(`= None`), its `Field(...)` settings and its `model_config`. Python can
inspect a class while the program runs, so no code needs to be generated.

Rust cannot inspect a struct while the program runs: field names and types
exist only in the compiler. To get a schema from a struct, something has to
read the struct's source when it is compiled. That is a derive macro.

## What a derive macro is

A *procedural macro* is a function that runs inside the compiler. It
receives the tokens of a piece of source code and returns new tokens, which
are compiled in its place. A *derive macro* is the kind written as
`#[derive(Name)]` on a struct or enum: it receives the item's tokens (its
attributes, name, generics and fields) and returns code to add next to it,
usually an `impl`. `#[derive(Debug)]` and serde's `#[derive(Deserialize)]`
are derive macros.

Three facts shape how this one is built:

- A procedural macro must live in a crate of its own (`proc-macro = true`),
  so the derive is in `fastapi-rust-macros` and re-exported by
  `fastapi-rust`. The trait and the derive share the name `Schema` without
  clashing: a trait lives in the type namespace, a macro in the macro
  namespace. serde does the same with `Deserialize`.
- The macro sees tokens, not types. It knows a field is written
  `Option<String>`; it cannot know what a type alias stands for, whether a
  type named `Option` is `std`'s, or whether a type implements a trait.
  Anything that needs that is left to the compiler, through the code the
  macro generates. Whether a field may be missing is one of those questions
  (see below).
- The generated code is compiled in the user's crate, where nothing but the
  derive may have been imported. So it names everything by its full path,
  `::fastapi_rust::JsonSchema`, `::fastapi_rust::ObjectSchema`, and so on.

The macro uses the three crates nearly every procedural macro uses:
`proc-macro2` (tokens that also exist outside the compiler, so the macro can
be unit-tested), `syn` (parses tokens into a syntax tree: a `DeriveInput`
with its fields and attributes) and `quote` (writes tokens back, with
`#name` for the parts that vary).

## How this one works

The work is split in two plain functions over `proc_macro2` tokens, in
`crates/fastapi-rust-macros/src/derive_schema.rs`:

1. `parse` reads the struct into a small model: the component name, and for
   each field its JSON key, its type and whether it has a serde default. It reports
   every reason the schema cannot be derived at once, each as a `syn::Error`
   pointing at its cause.
2. `Model::to_impl` writes the impl from the model.

The entry point turns errors into `compile_error!` invocations, carrying the
span of the cause, so the compiler underlines the attribute or keyword at
fault:

```text
error: `#[derive(Schema)]` does not support `#[serde(flatten)]`: the properties of the inner type would have to be merged into this object, which the schema API cannot do; write the `impl Schema` by hand
  --> src/main.rs:12:13
   |
12 |     #[serde(flatten)]
   |             ^^^^^^^
```

One check needs to know the field's type, so the macro cannot make it:
`skip_serializing_if` on a field serde requires. The derive writes a
`const` assertion on the type's `Schema::OPTIONAL` (below), with the span of
the attribute's key, and the compiler reports it there:

```text
error[E0080]: evaluation panicked: `#[serde(skip_serializing_if)]` needs a field serde may read missing: answers may leave the field out, so requests must be allowed to; make the field optional with `Option<..>` or `#[serde(default)]`
 --> src/main.rs:6:13
  |
6 |     #[serde(skip_serializing_if = "String::is_empty")]
  |             ^^^^^^^^^^^^^^^^^^^ evaluation of `_` failed here
```

Because the functions take and return `proc_macro2` tokens, the unit tests
in `derive_schema/tests.rs` call them on source text, and check both the
generated code and each error's message and the text it points at. The
`compile_fail` examples in the derive's documentation check, through the
compiler, that rejected input does not build.

## What it expands to

For the `Item` above, the derive writes the impl step 6 wrote by hand:

```rust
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
            let object = if <Option<String> as ::fastapi_rust::Schema>::OPTIONAL {
                object.optional("description", definitions.schema_of::<Option<String>>())
            } else {
                object.required("description", definitions.schema_of::<Option<String>>())
            };
            // `price` and `tax` the same way.
            ::fastapi_rust::JsonSchema::Object(object)
        });
    }
}
```

The `if` is on a constant, so the compiler keeps one branch: the result is
the hand-written `.required("name", ..).optional("description", ..)` chain
of step 6, which a test compares document for document. Two more items may
come with the impl:

- for each `skip_serializing_if` field without a default,
  `const _: () = ::core::assert!(<T as ::fastapi_rust::Schema>::OPTIONAL, "...");`;
- `#[allow(deprecated)]` on the impl and on those assertions, when the struct
  or one of its fields is `#[deprecated]` or allows `deprecated`. serde's
  derive does the same, so a deprecated model still builds under
  `-D warnings`.

- The component name is the struct's name, or its `#[serde(rename = "...")]`.
- The properties follow the fields' order.
- Each field's schema is asked for with `definitions.schema_of::<T>()`, never
  `T::schema()`, so the named schemas of the fields are registered too. A
  field of another derived type becomes a `$ref` to its definition; a
  struct that holds a `Vec` of itself, or two structs that refer to each
  other, terminate, because `define` claims the name before it builds the
  schema (step 6).
- A field is optional when serde accepts an object without it: it has a
  `#[serde(default)]`, or the struct has one, or its type's
  `Schema::OPTIONAL` is true. Every other field is required.

### Who decides that a field may be missing: the type

serde's derive does not look at a field's spelling to decide what a missing
field means. When the key is absent, the generated `Deserialize` calls the
field type's own `Deserialize` with a special deserializer that answers one
request, `deserialize_option`, with `None`, and fails with "missing field"
for every other. `Option<T>` asks for `deserialize_option`, so it reads
`None`. `Box<T>` reads as `T`, so `Box<Option<T>>` reads `None` too. A
`String`, a `Vec`, a `serde_json::Value` or a user type that happens to be
named `Option` ask for something else, and fail. (serde's derive does have a
function named `is_option` that reads the spelling, but it only decides
which lifetimes `Option<&str>` may borrow, not what a missing field means.)

A macro cannot ask that question, since it sees tokens. A first version of
this derive guessed from the spelling, and an adversarial review found the
guess wrong both ways: `Box<Option<T>>`, `((Option<T>))` and
`std::option::r#Option<T>` were published as required though serde accepts
them missing, and a user type `fake::Option<T>` (or `type Option<T> =
Vec<T>`) as optional though serde requires it.

So the answer now belongs to the type, through a constant of the `Schema`
trait:

```rust
pub trait Schema {
    // ...
    /// True when serde reads a missing field of this type as a value.
    const OPTIONAL: bool = false;
}
```

`Option<T>` sets it to `true`; `Box<T>` and `&T`, which read as `T`,
forward `T`'s; every other type of the crate keeps `false`, which a test
checks against serde for each one (`serde_json::Value` included: it reads
through `deserialize_any`). The derive writes
`<FieldType as ::fastapi_rust::Schema>::OPTIONAL` and lets the compiler
resolve the type, so a type alias of `Option` is optional, and a type
named `Option` that is not `std`'s is required, as serde treats them. A
hand-written impl sets the constant only when its type's `Deserialize` reads
`None` from `deserialize_option`.

## serde attributes: supported or rejected

The schema must describe what serde reads and writes, so the derive reads
the `#[serde(...)]` attributes too. A derive macro sees every attribute of
the item, including the ones other derives declare, so it reads serde's
without serde's help. Each attribute is either followed or rejected with a
compile error at its key: ignoring one that changes the JSON would publish a
schema that differs from the behavior, the one mistake the framework must
not make. Keys the derive does not know are rejected for the same reason.

Each supported row is pinned by a test in `tests/derive.rs` that registers a
route, asserts the whole `/openapi.json` text, and checks the schema against
serde through the app: the published properties are the keys of a full
body; the full body is accepted, and the answer holds only published
properties, every required one among them; and the body without one
property is accepted exactly when that property is not required. For
`rename_all`, the bodies are written by serde itself, for every rule.

| Attribute | Where | Decision | Why |
|-----------|-------|----------|-----|
| `Option<T>` field, under any spelling or alias, or behind `Box` | field | supported: optional, and its schema accepts `null` | serde reads a missing `Option` field as `None`; the type's `Schema::OPTIONAL` says so |
| `rename = "..."` | field | supported: the property name | serde reads and writes the field under that name |
| `rename = "..."` | struct | supported: the component name | it does not change the JSON; it is how to give two structs of the same name distinct components |
| `rename_all = "..."` | struct | supported: every property name, by serde's rule | the rules are copied from serde (`apply_to_field`), and checked against serde for all eight |
| `rename(serialize = .., deserialize = ..)`, `rename_all(...)` | either | rejected | one name for reading and another for writing cannot both be published |
| `default`, `default = "..."` | field | supported: the property is optional | serde fills a missing field from the default |
| `default`, `default = "..."` | struct | supported: every property is optional | same, for every field |
| `skip` | field | supported: the property is left out | serde neither reads nor writes it; a key of that name sent anyway is ignored, as any unlisted key |
| `skip_serializing`, `skip_deserializing` | field | rejected | the field would be read but not written, or the reverse, and one schema describes both; `skip` leaves it out of both |
| `skip_serializing_if = "..."` | field | supported on an optional field, a compile error on a required one | answers may leave the field out; that matches the schema only if the property is optional. The check is a `const` assertion on `Schema::OPTIONAL` in the generated code, reported at the attribute's key |
| `flatten` | field | rejected | the inner type's properties would have to be merged into this object, and `ObjectSchema` has no way to read another schema's properties |
| `alias = "..."` | field | rejected | serde also reads the field under the alias, which the schema cannot list |
| `with`, `serialize_with`, `deserialize_with` | field | rejected | custom code decides the JSON shape, which the macro cannot know |
| `deny_unknown_fields` | struct | rejected | serde then refuses keys the struct lacks, and `JsonSchema` has no `additionalProperties: false` |
| `tag`, `content`, `untagged` | struct | rejected | they change the JSON shape of the struct (a tag key is added) |
| `transparent` | struct | rejected | the struct is read and written as its only field; write the impl by hand with that field's schema |
| `from`, `try_from`, `into` | struct | rejected | the struct is read or written as another type; write the impl by hand with that type's schema |
| `crate = "..."`, `expecting = "..."` | struct | accepted, no effect | they change the path serde's code uses and an error message, not the JSON |
| any other key (`bound`, `borrow`, `remote`, ...) | either | rejected | the derive does not know how it changes the JSON |

Two more checks are not serde attributes but protect the same promise:
two fields with one JSON name (after renaming) are rejected, since a JSON
object cannot have a key twice; and a field's doc comment is not read, since
`ObjectSchema` has no description yet.

### Types the derive does not cover

| Type | Decision | Why |
|------|----------|-----|
| struct with named fields | supported | the required scope |
| tuple struct, newtype (`struct Id(u32)`) | rejected | serde writes them as an array, or as the inner value; write the impl by hand (step 3's `Username` example) |
| unit struct | rejected | serde writes it as `null` |
| enum without data | supported since 0.3.0 | a string with a list of values: see [step 17](17-routers.md#enums) |
| enum with data | rejected | serde has four ways to write one; write the impl by hand |
| union | rejected | serde does not support unions |
| generic struct (`Page<T>`), lifetimes, const parameters | rejected | every instance (`Page<Item>`, `Page<User>`) would claim the same component name and clash; a name per instance needs a naming scheme the API does not have. Write the impl by hand, with a name per instance |

A type can hold a value of itself behind `Box`, `Vec` or both:
`next: Option<Box<Node>>`, `children: Vec<Node>`. `Box<T>` is described as
`T`, because serde writes a box as the value it owns.

## C3 still holds: names, references, recursion

Gathering named schemas is critical algorithm C3. The derive adds no new
algorithm: what it generates is a call to `Definitions::define` with
`Self` and the struct's name, and `schema_of` for each field, exactly what a
hand-written impl does. The Lean model in
`proofs/FastapiRustProofs/SchemaComponents.lean` is stated over any graph of
types, each defining a name and asking for other types, so it already covers
derived types: the collection terminates on recursive types, every
reference in an accepted result has a definition, and one name is never
held by two different types. No new proof was needed.

The case to watch is two structs with the same name in two modules. Their
derived impls define the same name for two different types. As with
hand-written impls, `define` records the clash by `TypeId`, and the app
reports it when it is built, before any request:

```text
1 invalid route:
- POST `/shipping`: two different types define the schema `Address`
```

This holds for two routes, for one struct holding both (`Customer` with a
`billing::Address` and a `shipping::Address`), and for a derived and a
hand-written type of one name; each case has a test. To use both, give one
of them another component name with `#[serde(rename = "ShippingAddress")]`
on the struct. Generic structs are rejected, so their instances never reach
this point.

## Known differences from FastAPI

Observed against FastAPI 0.165.0 with Pydantic 2.14.4.

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Two models of one name in two modules | distinct names from the qualified name (`billing__Address`, `shipping__Address`) | an error when the app is built; rename one with `#[serde(rename = "...")]` |
| Generic models (`Page[Item]`) | one component per instance (`Page_Item_`) | rejected; write the impl by hand |
| Enums | `{"type":"string","enum":[...]}` | the same, for enums without data |
| `extra="forbid"` | `"additionalProperties": false` | `deny_unknown_fields` is rejected |
| Field aliases | the alias is the property name | `alias` is rejected; `rename` sets the one name |
| A nullable field that must be sent (`note: str \| None`) | required, nullable | not expressible: serde reads a missing `Option` as `None`, so an `Option` field is always optional |
| `title` on the model and each property | added | none |
| The class docstring | the model's `description` | doc comments are not read |
| Default values | published as `default` | the property is optional; the value is not published |
| A model holding an optional instance of itself (`parent: "Node \| None"`) | supported | `Option<Box<Node>>` |

## Running it

```bash
cargo run -p fastapi-axum --example json_body
curl http://127.0.0.1:8000/openapi.json
cargo test -p fastapi-axum --test derive
cargo test -p fastapi-rust-macros
```
