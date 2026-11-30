# Step 6: JSON body, object schemas and schema components

This step lets a handler read a typed JSON body, and lets the OpenAPI
document describe structs. Four pieces were added:

- **`Json<T>`**, fastapi-rust's own JSON type: a body extractor with FastAPI's
  `422` answers, and a response identical to `axum`'s `Json`;
- **object schemas** (`JsonSchema::Object`, built with `ObjectSchema`) and
  **references** (`JsonSchema::Ref`, `{"$ref": "#/components/schemas/Item"}`);
- **`Definitions`**, which gathers the named schemas a type refers to, and
  the new method `Schema::definitions` through which a type registers them;
- **`components.schemas`** in `/openapi.json`, with every named schema of
  every route, checked when the route is registered.

Gathering the named schemas is critical algorithm C3 of the design, so it
comes with Lean proofs.

## The same app in FastAPI and in fastapi-rust

```python
from fastapi import FastAPI
from pydantic import BaseModel

class Item(BaseModel):
    name: str
    description: str | None = None
    price: float
    tax: float | None = None

app = FastAPI()

@app.post("/items")
async def create_item(item: Item) -> Item:
    return item
```

```rust
use fastapi_rust::{Definitions, FastApi, Json, JsonSchema, ObjectSchema, Schema};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    description: Option<String>,
    price: f64,
    tax: Option<f64>,
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(ObjectSchema::new()
                .required("name", definitions.schema_of::<String>())
                .optional("description", definitions.schema_of::<Option<String>>())
                .required("price", definitions.schema_of::<f64>())
                .optional("tax", definitions.schema_of::<Option<f64>>()))
        });
    }
}

async fn create_item(Json(item): Json<Item>) -> Json<Item> {
    Json(item)
}

let app = FastApi::new().post("/items", create_item);
```

`serde` reads and writes the JSON; `Schema` describes it. The `impl Schema`
is written by hand in this step, and it must agree with the struct; step 7's
`#[derive(Schema)]` generates it from the struct, so the two cannot drift
apart.

> Since step 7, `#[derive(Schema)]` writes this impl for you, and reads the
> `serde` attributes that change the JSON; see
> [step 7](07-derive-schema.md). This chapter keeps the hand-written form,
> which is still how a type the derive does not cover is documented.

## How a struct describes itself: a name and a reference

A struct is documented once, under a name, in the document's
`components.schemas`; everywhere it appears, its schema is a reference to that
name. Pydantic does the same with `$defs`, which FastAPI moves to
`components.schemas`. Two methods carry the two halves:

- `Schema::schema()` returns the reference, `JsonSchema::reference("Item")`.
- `Schema::definitions(&mut Definitions)` registers the named schema with
  `definitions.define::<Self>("Item", build)`. Its default does nothing, so
  every type of step 3 keeps working unchanged; `Option<T>` and `Vec<T>`
  forward to `T`, so `Vec<Item>` registers `Item`.

`definitions.schema_of::<T>()` does both: it registers what `T` needs and
returns `T::schema()`. It also records the names the returned schema refers
to, so that `finish` checks them even when no definition holds them. The
closure `build` uses it for every field, so a struct's fields register their
own named schemas in turn.

### Recursive types

`struct Node { children: Vec<Node> }` refers to itself. If `define` built the
schema first and then stored the name, building `Node` would ask for `Node`
again, forever. So `define` claims the name for the type *before* running
`build`: when `build` asks for `Node` again, the name is already there and
`define` returns at once. The result is one definition whose `children`
refers to itself:

```json
"Node": {"type": "object",
         "properties": {"children": {"type": "array", "items": {"$ref": "#/components/schemas/Node"}}},
         "required": ["children"]}
```

The same holds for types that refer to each other (`A` has a `B`, `B` has a
list of `A`).

### What can go wrong

The name is claimed together with the type that claims it (its `TypeId`).
Three mistakes are possible, and `Definitions::finish` reports every one it
finds (`SchemaError`):

| Error | When |
|-------|------|
| `NameConflict` | two different types define the same name, in one route or in two |
| `InvalidName` | the name is empty or has a character outside `a-z A-Z 0-9 . _ -` (OpenAPI's rule for component names) |
| `DanglingReference` | a definition, or a schema returned by `schema_of`, refers to a name nothing defines, as when `schema()` returns `reference("Item")` but `definitions` defines `"Itme"` |

In an app, these are route errors (`RouteError::InvalidSchema`), reported by
`into_router` and `serve` like every other route mistake, before any request:

```text
1 invalid route:
- POST `/others`: two different types define the schema `Item`
```

The app checks each route's schemas alone, including the references the
operation holds directly (the body's own `$ref`), then against the schemas
of the routes accepted before, and only then merges them. The same type under
the same name in many routes is one definition.

`components.schemas` lists the definitions sorted by name, after `paths`. An
app with no named schema has no `components` key, so its document is byte for
byte what it was before this step.

## Object schemas

`ObjectSchema` lists properties in declaration order, each required or
optional:

```rust
let item = ObjectSchema::new()
    .required("name", String::schema())
    .optional("tags", <Vec<String>>::schema());
// {"type":"object","properties":{"name":{"type":"string"},"tags":{...}},"required":["name"]}
```

`required` is left out when nothing is required. Declaring a property twice
replaces the first declaration in its position: a JSON object cannot have a
key twice.

Optional and nullable are two separate things, as in JSON Schema. FastAPI's
`description: str | None = None` is both: it may be left out (optional) and
may be `null` (nullable). In fastapi-rust that is
`.optional("description", schema_of::<Option<String>>())`; serde reads a
missing `Option` field as `None`. A field that may be left out but not be
`null`, as `#[serde(default)] tags: Vec<String>`, is
`.optional("tags", schema_of::<Vec<String>>())`.

## Reading the body: `Json<T>`

`Json<T>` reads the whole body, so it is a `FromRequest` extractor and must
be the handler's last argument (`axum`'s rule). It answers without running
the handler in these cases, each pinned by a test in `tests/json.rs`:

| Request | Answer |
|---------|--------|
| `Content-Type` absent, sent more than once, or not `application/json` nor `application/<name>+json` (type and subtype HTTP tokens, `<name>` not empty; parameters after `;` allowed) | `415`, `{"detail":"Expected request with `Content-Type: application/json`"}` |
| Body over the limit (2 MiB, or what `DefaultBodyLimit` sets) | `413`, `axum`'s answer |
| Empty body | `422` `missing` at `["body"]`, `input` `null` |
| Not JSON | `422` `json_invalid` at `["body", <byte offset>]`, `input` `{}`, `ctx.error` the `serde_json` message |
| A required field absent | `422` `missing` at the field, `input` the object that lacks it |
| Anything else of the wrong shape | `422` `value_error` at the offending value, `msg` serde's message |

```bash
curl -X POST http://127.0.0.1:8000/items -H 'content-type: application/json' -d '{"name": "Widget"}'
# {"detail":[{"type":"missing","loc":["body","price"],"msg":"Field required","input":{"name":"Widget"}}]}

curl -X POST http://127.0.0.1:8000/items -H 'content-type: application/json' -d '{"name": }'
# {"detail":[{"type":"json_invalid","loc":["body",9],"msg":"JSON decode error","input":{},"ctx":{"error":"expected value at line 1 column 10"}}]}
```

### One pass on success, a second look on failure

A valid body is deserialized once, straight from the bytes into `T`
(`serde_json::from_slice`), with no intermediate `serde_json::Value`. That
is the path every successful request takes, so it is the one kept cheap.

Only when that fails does `Json` look again, to say where and why:

1. It parses the bytes as a `Value`. If that fails too, the body is not
   JSON: `json_invalid`, at the byte offset `serde_json` stopped at (the end
   of the body for a premature end). FastAPI decodes JSON before validating,
   so this check comes first even when the shape was already wrong earlier
   in the body.
2. A `Value` keeps only the last of a key sent twice in one object, while
   serde may have failed on the first, so a location found in it could
   point at the wrong occurrence. While parsing, `Json` notes the first key,
   in reading order, that repeats a key of its object. If there is one, it
   is the error: `value_error`, ``duplicate field `<key>` ``, located at the
   key, with the value of its first occurrence as `input`. That occurrence
   ended before the repeat began, so it holds no repeated key itself and its
   `input` is exactly what was sent.
3. Otherwise it deserializes again through `serde_path_to_error`, which
   records the path (`items`, `1`, `name`) where serde failed. The `input`
   is the value at that path, found with `Loc::resolve` (C6), and the path
   is cut back to its longest prefix that `resolve` finds, so `loc` is
   always a real path into the body.
4. serde reports a missing field as the message ``missing field `name` ``.
   `Json` takes the name between the first backtick and the last one, so a
   field named ``a`b`` is read whole. That becomes `missing`, located at the
   field, only when the whole path was found and leads to an object that
   lacks the field. Any other error becomes `value_error` at the path, with
   serde's text, without its ` at line .. column ..` suffix, as `msg`.

serde reads `#[serde(flatten)]` fields and internally tagged enums
(`#[serde(tag = "...")]`) through a buffer that `serde_path_to_error` cannot
see into, so their errors come with a short or empty path. Rule 4 keeps
those from blaming a field the object has: `{"type":"A","x":99,"sub":{}}`,
where `sub.x` is missing, is a `value_error` at `["body"]` with the message
``missing field `x` `` and the whole object as `input`. The location is
then the deepest place known to be right, not the field itself. When the
object at that place happens to lack a field of the same name, it is still
reported as `missing` there. The same rule turns a custom error that only
reads like serde's, on a value that is not an object, into a `value_error`.

Pydantic's error types for a value of the wrong type (`float_parsing`,
`string_type`, ...) are not used yet: step 8 added value constraints
(`gt`, `min_length`, ...) and kept serde's `value_error` for type errors
(see [step 8](08-validation.md)).

### The response

`Json<T>` as a return value hands the value to `axum::Json`, so responses
have the same bytes and the same `content-type: application/json` as before
this step, when `fastapi_rust::Json` was a re-export of `axum`'s. A test compares
the two, including the `500` answer for a value `serde_json` cannot write.

### The OpenAPI side

`Json<T>` documents the operation's body through `Operation::schema_of`,
which registers `T`'s named schemas in the operation, then
`Operation::set_request_body`:

```json
"requestBody": {
  "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Item"}}},
  "required": true
},
"responses": {"200": {...}, "422": {"description": "Validation Error"}}
```

`Path<T>` and `Query<T>` document their parameters the same way, so a
`FromParam` type with a named schema (a `UserId` newtype, say) is published
under `components.schemas` too. An extractor written outside the crate
documents its own schemas the same way: `operation.schema_of::<T>()` rather
than `T::schema()`, so that the named schemas reach the document. A custom
`PathParams` or `ParamValue` implementation does it by overriding
`PathParams::schemas_in` or `ParamValue::register_schemas`; their defaults
register nothing, so a named schema there is reported as a
`DanglingReference` when the app is built.

## What the Lean proofs guarantee

`proofs/FastapiRustProofs/SchemaComponents.lean` models the types of a program as
a finite graph: each node defines a name and asks for other nodes (its
fields), in any shape, cycles included. `visit` is `define` applied to a list
of nodes, written to follow the Rust code step by step: a name held by the
same node stops; a name held by another node is a conflict and is not built;
a free name is claimed, the children are visited, and the schema is stored.
`finish`, `conflictsWith`, `absorb` and `merge` model the check and the app's
merge across routes.

`visit` is defined by well-founded recursion, with no fuel: the measure is
the number of nodes whose name is not claimed yet, then the number of nodes
left in the list. Lean accepts the definition only because every descent
into a node's children follows the claim of a new name. That acceptance is
the termination proof.

| Theorem | Statement |
|---------|-----------|
| `collect_total` | on any graph the collection returns, and claims the name of every root type |
| `collect_no_clash` | claimed names are unique, each is held by a type of that name, and every root type is either the one held under its name or its name is reported as a conflict |
| `collect_roots_defined` | the name each root type defines gets a finished schema |
| `finish_refs_defined` | a result that `finish` accepts defines every name its schemas, and the schemas returned by `schema_of`, refer to |
| `finish_roots_defined` | a result that `finish` accepts defines the name each root type's `schema()` refers to, even when it disagrees with its `definitions` |
| `collect_closed` | when types refer to named schemas only through `schema_of`, and each `schema()` refers to the name its `definitions` defines, the collection itself leaves no reference dangling |
| `merge_no_clash` | a merge that succeeds keeps unique names, and every entry of both sides is found with its own type |
| `merge_closed` | merging two collections that leave nothing dangling leaves nothing dangling |

A node of the model carries two names: the one its `definitions` defines and
the one its `schema()` refers to (`refers`), so a type whose two methods
disagree is part of the model.

Every theorem has a property test of the same name that builds random graphs
of marker types `N<0>` to `N<5>`, with names drawn from a pool of three so
that they clash, and now and then a `schema()` that refers to another name.
`finish_refs_defined` (which also checks `finish_roots_defined`) and
`collect_closed` go through the public API in `tests/definitions.rs`, with
`Definitions::schema_of` itself. The other five look at the
collection's private state, so they are in the `tests` module of
`src/definitions.rs`. The Lean file also holds the same examples as the unit
tests (a recursive `Node`, a pair `A`/`B`, a clash, a dangling reference,
and a `schema()` that refers to `Item` while `definitions` defines `Itme`).

## Benchmark scenario

`json-body`: `POST /items` with `{"name":"Widget","price":9.99,"tags":["a","b"]}`,
answering the same object, with `Json<Item>` in fastapi-rust and `axum` and a
Pydantic `Item` as body and return type in FastAPI. It measures reading,
checking and writing a small struct. The harness checks first that the three
apps answer it identically. The numbers are in `docs/benchmarks.md` once the
full measurement is run.

## Known differences from FastAPI

Observed against FastAPI 0.165.0 with Pydantic 2.14.4.

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| `Content-Type` absent or not JSON | `422` `model_attributes_type`, with the body text as `input` | `415` |
| `ctx.error` of `json_invalid` | Python's message (`Expecting value`) | `serde_json`'s message, with its line and column |
| A value of the wrong type | Pydantic's type (`float_parsing`, ...) | `value_error` with serde's message |
| A struct sent as a JSON array (`["W", 2.5]`) | `422` `model_attributes_type` | accepted: serde reads a struct from an array of its fields, in order |
| A body with several problems (`{}` for `Item`) | one error per problem (`name` and `price` missing) | one error: serde stops at the first problem it meets |
| A key twice in one object | accepted, the last one wins | accepted when the body converts (a field the struct ignores, a `HashMap`: the last one wins); a struct field twice is `422` `value_error` ``duplicate field `name` ``; a body that fails for any reason and repeats a key reports that key (see above) |
| `#[serde(flatten)]` fields and internally tagged enums | located at the field | located at the deepest place known to be right, often the outer object (see above) |
| The schema of a struct | generated from the model | written by hand, until `#[derive(Schema)]` (step 7) |
| The `422` response in OpenAPI | has a `content` schema (`HTTPValidationError`) | description only |
| Value constraints (`Field(gt=0)`, `min_length`, ...) | checked and published | checked and published when the type writes `Schema::validate` and applies its `Constraints` in `definitions` ([step 8](08-validation.md)) |

The byte offsets of `json_invalid` agree with FastAPI's for ASCII bodies:
FastAPI counts characters, fastapi-rust counts bytes.

### Known limits

The second look on failure parses the body as a `serde_json::Value`, which
the success path never builds. Two kinds of numbers behave differently
there:

- A number out of the range of `f64` (`1e400`) is skipped without complaint
  in a field the struct ignores, so `{"name":"W","price":1,"extra":1e400}`
  is accepted. When the same body fails for another reason, as
  `{"name":"W","extra":1e400}` (no `price`), the `Value` cannot hold the
  number and the error is `json_invalid` at the number instead of `missing`
  `price`. A number out of range in a field the struct reads,
  `{"name":"W","price":1e400}`, is `json_invalid` too, not `value_error`.
- An integer past `u64::MAX` is held as the nearest `f64`, so the `input`
  of its error is rounded: `18446744073709551616` for a `u64` is reported
  with `input` `1.8446744073709552e+19`.

## Running it

```bash
cargo run -p fastapi-rust --example json_body
curl -X POST http://127.0.0.1:8000/items -H 'content-type: application/json' \
  -d '{"name": "Widget", "price": 9.99}'
curl http://127.0.0.1:8000/openapi.json

cd proofs && lake build
```
