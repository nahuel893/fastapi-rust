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
  `Option<String>`; it cannot know what a type alias stands for, or whether
  a type implements a trait. Anything that needs that is left to the
  compiler, through the code the macro generates.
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
   each field its JSON key, its type and whether it is required. It reports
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
            ::fastapi_rust::JsonSchema::Object(
                ::fastapi_rust::ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .optional("description", definitions.schema_of::<Option<String>>())
                    .required("price", definitions.schema_of::<f64>())
                    .optional("tax", definitions.schema_of::<Option<f64>>()),
            )
        });
    }
}
```

- The component name is the struct's name, or its `#[serde(rename = "...")]`.
- The properties follow the fields' order.
- Each field's schema is asked for with `definitions.schema_of::<T>()`, never
  `T::schema()`, so the named schemas of the fields are registered too. A
  field of another derived type becomes a `$ref` to its definition; a
  struct that holds a `Vec` of itself, or two structs that refer to each
  other, terminate, because `define` claims the name before it builds the
  schema (step 6).
- A field is optional when serde accepts an object without it: its type is
  `Option<..>` (serde reads a missing `Option` as `None`), or it has a
  `#[serde(default)]`, or the struct has one. Every other field is required.

The macro decides "is an `Option`" from the spelling, as serde's own derive
does for its `Option` rules: the last segment of the type's path is
`Option`, with one type argument. `Option<T>`, `std::option::Option<T>` and
`::core::option::Option<T>` qualify. A type alias of `Option` does not: the
macro cannot see through it. Such a field is published as required, while
serde accepts it missing. Add `#[serde(default)]` to make both say optional.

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
| `Option<T>` field | field | supported: optional, and its schema accepts `null` | serde reads a missing `Option` field as `None` |
| `rename = "..."` | field | supported: the property name | serde reads and writes the field under that name |
| `rename = "..."` | struct | supported: the component name | it does not change the JSON; it is how to give two structs of the same name distinct components |
| `rename_all = "..."` | struct | supported: every property name, by serde's rule | the rules are copied from serde (`apply_to_field`), and checked against serde for all eight |
| `rename(serialize = .., deserialize = ..)`, `rename_all(...)` | either | rejected | one name for reading and another for writing cannot both be published |
| `default`, `default = "..."` | field | supported: the property is optional | serde fills a missing field from the default |
| `default`, `default = "..."` | struct | supported: every property is optional | same, for every field |
| `skip` | field | supported: the property is left out | serde neither reads nor writes it; a key of that name sent anyway is ignored, as any unlisted key |
| `skip_serializing`, `skip_deserializing` | field | rejected | the field would be read but not written, or the reverse, and one schema describes both; `skip` leaves it out of both |
| `skip_serializing_if = "..."` | field | supported on an optional field, rejected on a required one | answers may leave the field out; that matches the schema only if the property is optional |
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
| enum, including enums of unit variants | rejected | `JsonSchema` has no `enum` keyword, so a string enum cannot be described without changing its public API |
| union | rejected | serde does not support unions |
| generic struct (`Page<T>`), lifetimes, const parameters | rejected | every instance (`Page<Item>`, `Page<User>`) would claim the same component name and clash; a name per instance needs a naming scheme the API does not have. Write the impl by hand, with a name per instance |

A field of type `Box<T>` does not compile: `Schema` has no impl for `Box<T>`
yet, so `Option<Box<Node>>` cannot be used for a recursive type. `Vec<Node>`
and `Option<Vec<Node>>` can.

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
| Enums | `{"type":"string","enum":[...]}` | rejected |
| `extra="forbid"` | `"additionalProperties": false` | `deny_unknown_fields` is rejected |
| Field aliases | the alias is the property name | `alias` is rejected; `rename` sets the one name |
| A nullable field that must be sent (`note: str \| None`) | required, nullable | not expressible: serde reads a missing `Option` as `None`, so an `Option` field is always optional |
| `title` on the model and each property | added | none |
| The class docstring | the model's `description` | doc comments are not read |
| Default values | published as `default` | the property is optional; the value is not published |
| A model holding an optional instance of itself (`parent: "Node \| None"`) | supported | `Option<Box<Node>>` does not compile: `Box<T>` has no `Schema` impl yet; `Vec<Node>` works |

## Running it

```bash
cargo run -p fastapi-rust --example json_body
curl http://127.0.0.1:8000/openapi.json
cargo test -p fastapi-rust --test derive
cargo test -p fastapi-rust-macros
```
