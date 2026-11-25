# Step 3: the `Schema` trait

This step adds a way for a Rust type to describe the JSON it accepts. Nothing
uses it yet: from step 4 on, every parameter and response type asks its
`Schema` for the fragment that goes into the OpenAPI document.

## What JSON Schema is

JSON Schema is a JSON document that describes other JSON documents: which
type a value has, which range a number may take, what the elements of a list
look like. OpenAPI 3.1 uses it, unchanged, for every request and response
body and every parameter.

```json
{"type": "integer", "minimum": 0, "maximum": 255}
```

This schema accepts `0`, `17` and `255`, and rejects `-1`, `256`, `1.5` and
`"17"`. Tools such as Swagger UI read it to draw forms; client generators read
it to choose types.

## The same idea in FastAPI and in RastApi

```python
from typing import Optional
from pydantic import TypeAdapter

TypeAdapter(Optional[str]).json_schema()
# {'anyOf': [{'type': 'string'}, {'type': 'null'}]}
```

```rust
use rastapi::Schema;

<Option<String>>::schema().to_value()
// {"anyOf":[{"type":"string"},{"type":"null"}]}
```

The output is the same, on purpose: `Option<T>` renders the shape Pydantic
produces for `Optional[...]`.

The difference is *when* the work happens. Pydantic inspects the type
annotation while the program runs: it looks at `Optional[str]`, finds `str`
inside it, and builds the schema from that. In RastApi the compiler picks the
right code for `Option<String>` while it builds the program; at run time the
call only creates the value.

## What a trait is

A *trait* is a set of functions a type promises to provide. `Schema` has one:

```rust
pub trait Schema {
    fn schema() -> JsonSchema;
}
```

A type joins by implementing it:

```rust
impl Schema for bool {
    fn schema() -> JsonSchema {
        JsonSchema::Boolean
    }
}
```

If you know Python's `typing.Protocol`, the idea is close: a protocol lists
methods, and any class that has them fits. Two differences matter here. A
Rust type must say `impl Schema for ...` explicitly; and the compiler checks
it, so `String::schema()` compiles while `std::fs::File::schema()` does not.

You can implement `Schema` for your own types the same way:

```rust
struct Username(String);

impl Schema for Username {
    fn schema() -> JsonSchema {
        JsonSchema::String
    }
}
```

Step 6 writes such an implementation by hand for a struct, and step 7 adds
`#[derive(Schema)]` to generate it.

## Why `schema` takes no `self`

Most methods take `self`, a value of the type. `schema` does not: it is called
on the type, `u8::schema()`, not on a value, `5u8.schema()`.

The schema belongs to the type, not to one of its values: every `u8` has the
same one. And RastApi needs it when the app is built, before any request has
arrived, so before any value of the type exists. A function without `self`
(Python would call it a class method) can be called at that moment.

## How `Vec<T>` composes: generics and trait bounds

There is no separate implementation for `Vec<u8>`, `Vec<String>` and
`Vec<Vec<bool>>`. There is one, for every `T`:

```rust
impl<T: Schema> Schema for Vec<T> {
    fn schema() -> JsonSchema {
        JsonSchema::Array {
            items: Box::new(T::schema()),
        }
    }
}
```

Read it as: "for any type `T` that implements `Schema`, `Vec<T>` implements
`Schema` too, and its schema is an array whose items have `T`'s schema."

- `<T>` makes the implementation *generic*: `T` is a placeholder for a type.
- `T: Schema` is a *trait bound*: the implementation only applies when `T`
  implements `Schema`. That is what allows the body to call `T::schema()`.

When you write `<Vec<Vec<bool>>>::schema()`, the compiler resolves it step by
step: `Vec<Vec<bool>>` needs `Vec<bool>: Schema`, which needs `bool: Schema`,
which exists. If any step is missing, the program does not compile. `Option<T>`
works the same way.

`Box` appears because an `Array` contains another `JsonSchema`. A value cannot
contain itself directly (its size would be infinite), so the inner schema is
stored on the heap and the `Array` holds a pointer to it.

## The rendering table

`JsonSchema::to_value` turns the schema into a `serde_json::Value`, with keys
always in the same order, so the same type always produces the same text.

| Rust type | JSON Schema |
|-----------|-------------|
| `bool` | `{"type":"boolean"}` |
| `i32` | `{"type":"integer","format":"int32"}` |
| `i64` | `{"type":"integer","format":"int64"}` |
| `i8` | `{"type":"integer","minimum":-128,"maximum":127}` |
| `i16` | `{"type":"integer","minimum":-32768,"maximum":32767}` |
| `u8` | `{"type":"integer","minimum":0,"maximum":255}` |
| `u16` | `{"type":"integer","minimum":0,"maximum":65535}` |
| `u32` | `{"type":"integer","minimum":0,"maximum":4294967295}` |
| `u64`, `usize` | `{"type":"integer","minimum":0}` |
| `isize` | `{"type":"integer"}` |
| `f32` | `{"type":"number","format":"float"}` |
| `f64` | `{"type":"number","format":"double"}` |
| `String` | `{"type":"string"}` |
| `Vec<T>` | `{"type":"array","items":<T>}` |
| `Option<T>` | `{"anyOf":[<T>,{"type":"null"}]}` |

Some choices in it:

- **`int32` and `int64` are OpenAPI formats**, so they say the range in one
  word. The smaller integers have no format, so their range is written as
  `minimum` and `maximum`. This is stricter than Pydantic, which documents
  every `int` as `{"type": "integer"}` because Python integers have no size.
- **`u64` and `usize` have no upper bound** in the schema: OpenAPI has no
  unsigned 64-bit format, and `18446744073709551615` is too large for many
  JSON tools (JavaScript among them) to read exactly.
- **`isize` has neither**: its width depends on the machine the program is
  compiled for, so no single range would be true everywhere.

## `Option<Option<T>>` is the same as `Option<T>`

In Rust, `Option<Option<bool>>` has three states besides the boolean: `None`,
`Some(None)` and `Some(Some(_))`. JSON has only one `null`, so both `None` and
`Some(None)` arrive as `null`, and the schema cannot tell them apart. Writing
`{"anyOf":[{"anyOf":[...,{"type":"null"}]},{"type":"null"}]}` would be valid
but redundant.

`JsonSchema::nullable` avoids it: wrapping a schema that already accepts
`null` returns it unchanged. `Option<T>` uses it, so
`<Option<Option<bool>>>::schema()` equals `<Option<bool>>::schema()`. As a
second line of defense, rendering also lists `null` only once when a nested
`Nullable` was built by hand.

`Vec<Option<T>>` is a different case and keeps its shape: the list itself is
never `null`, but each element may be.

```json
{"type":"array","items":{"anyOf":[{"type":"string"},{"type":"null"}]}}
```

## Why the enum is `#[non_exhaustive]`

`JsonSchema` has no variant for objects or references yet; steps 6 and 7 add
them. `#[non_exhaustive]` tells code outside the crate that more variants may
appear, so a `match` on it must have a `_ =>` arm. Adding a variant later is
then not a breaking change.

## Known differences from Pydantic

| Case | Pydantic | RastApi today |
|------|----------|---------------|
| `int` / `i8`..`u32` | `{"type":"integer"}` | Adds a format or bounds that match the Rust type |
| `float` / `f64` | `{"type":"number"}` | Adds `"format":"double"` (`"float"` for `f32`) |
| `Optional[Optional[str]]` | One `anyOf` with `null` | Same |
| `list[str]` / `Vec<String>` | `{"type":"array","items":{"type":"string"}}` | Same |
| Custom types | Derived from the class at run time | Implement `Schema` by hand; derived from step 7 |
