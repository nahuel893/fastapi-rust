# Step 5: query parameters and the `Params` core

This step adds `Query<T>`, typed query parameters with defaults, optional
and repeated values. More importantly, it adds the core every extractor of
*named* values is built on, so that step 11 (headers and cookies) can reuse it
instead of repeating it:

- **`Params`**, a named group of scalar parameters: their types, names and
  defaults, declared once;
- **`Field<T>`**, one declared parameter: a name and an optional default;
- **`ParamValue`**, how one parameter is read: one value, `Option` or `Vec`;
- **`ParamSource`** and **`RawParam`**, a place of the request that holds
  named values, and one raw value from it;
- **`params::extract`** and **`params::describe`**, which read a group from a
  source and document it in OpenAPI;
- **`Query<T>`** and **`QuerySource`**, the query string as a source.

`Parameter` also gained an optional default, rendered as `schema.default`.

## The same app in FastAPI and in fastapi-rust

```python
from fastapi import FastAPI, Query

app = FastAPI()

@app.get("/search")
async def search(q: str, skip: int = 0, limit: int = 10,
                 tags: list[str] = Query(default=[]), sort: str | None = None):
    return {"q": q, "skip": skip, "limit": limit, "tags": tags, "sort": sort}
```

```rust
use fastapi_rust::{FastApi, Field, Json, ParamValues, Params, Query};
use serde_json::{Value, json};

struct Search { q: String, skip: u32, limit: u32, tags: Vec<String>, sort: Option<String> }

impl Params for Search {
    type Values = (String, u32, u32, Vec<String>, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("q"), Field::new("skip").default(0), Field::new("limit").default(10),
         Field::new("tags"), Field::new("sort"))
    }

    fn from_values((q, skip, limit, tags, sort): Self::Values) -> Self {
        Self { q, skip, limit, tags, sort }
    }
}

async fn search(Query(search): Query<Search>) -> Json<Value> {
    Json(json!({"q": search.q, "skip": search.skip, "limit": search.limit,
                "tags": search.tags, "sort": search.sort}))
}

let app = FastApi::new().get("/search", search);
```

FastAPI reads the names, types and defaults from the function's signature.
Rust cannot, so `Params` states them: `Values` is the tuple of types,
`fields()` the tuple of `Field`s in the same order, and `from_values` builds
the struct. The compiler checks that the two tuples line up: `Fields` is
derived from `Values` (`(Field<String>, Field<u32>, ...)`), so a missing field,
an extra one or a default of the wrong type does not compile. The trait is
written by hand for now; a derive macro can generate it later from the struct.

`Field::new("skip").default(0)` needs no type annotation: the expected
`Field<u32>` comes from `Values`, and the literal `0` becomes a `u32`.

## What each kind of value means

The type in `Values` decides how a parameter is read and documented:

| Type | Absent | Sent several times | Documented |
|------|--------|--------------------|------------|
| `T: FromParam` | `missing` error | the last value | `required: true` |
| `T: FromParam` with `.default(v)` | `v` | the last value | `required: false`, `schema.default: v` |
| `Option<T>` | `None` | the last value | `required: false`, schema of `T` |
| `Vec<T>` | an empty vector | every value, in request order | `required: false`, `{"type": "array", "items": ...}` |

`T` is any `FromParam` type of step 4 (integers, floats, `bool`, `String`)
or one of yours, so the same text gives the same error in a path and in a
query. A sent value is always validated, even when the parameter has a
default or is an `Option`: `?page=x` for an `Option<u8>` is an `int_parsing`
error, not `None`.

## The default is declared once

FastAPI's Review Focus for this step: the documentation and the extractor
must not be able to disagree on a default. In fastapi-rust the default lives in
one place, `Params::fields()`, and both sides read it from there:

- `params::extract` calls `fields()` and, for an absent parameter, moves the
  default out of its `Field`;
- `params::describe` calls `fields()` and publishes the same default as
  `schema.default`.

`Field::default(value)` requires `T: Into<serde_json::Value> + Clone` and
stores, next to the value, a plain function pointer that writes it as JSON.
The conversion is chosen where the bound is known, so reading a value needs
neither the bound nor the conversion; nothing is converted per request. A test
sends a request without the parameters and checks that each value equals the
published `schema.default`.

A default must have a JSON form for that to hold. `serde_json` writes a NaN or
infinite float as `null`, which a `number` schema does not accept, while the
extractor would still hand the handler the NaN or infinity. So
`Field::new("ratio").default(f64::NAN)` is refused when the route is
registered: `Operation::add_parameter` rejects a parameter whose default is
`null` under a schema that does not accept `null`, with
`OperationError::InvalidDefault` naming the parameter.

## Decisions

| Case | Behavior |
|------|----------|
| Required parameter absent | `{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}` |
| Scalar sent twice (`?limit=1&limit=2`) | the last one wins, as in FastAPI |
| Present but empty (`?limit=`, `?limit`) | the text is `""` and goes through `FromParam`: an error for a number, `""` for a `String` |
| Unknown parameters | ignored |
| Decoding | `+` is a space, `%XX` is decoded, invalid UTF-8 becomes U+FFFD, as Starlette does |
| No query string | the same as an empty one |
| An item of a `Vec` that does not convert | located at its index: `["query","tags",1]` |
| Two fields with one name, or an empty name | the route is rejected (`DuplicateParameter`, `EmptyParameterName`) |
| A default with no JSON form (NaN, infinite floats) | the route is rejected (`InvalidDefault`) |
| Two `Query` arguments in one handler | allowed when their names do not overlap; an overlap is `DuplicateParameter` |

## Every error, in declaration order

Every field is read, even after one fails, and each problem is reported with
its own `loc`, in the order the fields are declared (not the order of the
query string):

```bash
curl 'http://127.0.0.1:8000/search?limit=ten&tags=a'
# {"detail":[
#   {"type":"missing","loc":["query","q"],"msg":"Field required","input":null},
#   {"type":"int_parsing","loc":["query","limit"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"ten"}
# ]}
```

A bad item of a repeated parameter adds its index: with `ids: Vec<u8>`,
`?ids=1&ids=x&ids=3&ids=300` reports `["query","ids",1]` (`int_parsing`) and
`["query","ids",3]` (`less_than_equal`, `ctx: {"le": 255}`).

## Why not `serde`

`axum`'s own `Query<T>` deserializes the query string with `serde`. fastapi-rust
does not, for three reasons:

- a `Deserialize` implementation stops at the first error, and this step must
  report every one;
- `serde`'s errors are text, so they cannot say which FastAPI error `type`
  applies (`int_parsing`, `less_than_equal` with its `ctx`);
- `#[serde(default)]` keeps defaults inside generated code, where the OpenAPI
  documentation cannot read them, so the two could drift apart.

The `FromParam` parsers of step 4 give exactly the errors needed, and the
`Field`s keep the defaults where both sides can read them. `serde` enters in
step 6, for JSON bodies, where its shape fits.

## The core: sources and raw values

`Query` is a thin layer. The work is in `fastapi_rust::params`, written against a
source of named values:

```rust
pub enum RawParam<'a> { Text(Cow<'a, str>), NotUnicode(Cow<'a, str>) }

pub trait ParamSource {
    fn location(&self) -> ParameterLocation;
    fn values<'s>(&'s self, name: &str) -> impl Iterator<Item = RawParam<'s>>;
}

pub fn extract<P: Params>(source: &impl ParamSource) -> Result<P, ValidationError>;
pub fn describe<P: Params>(location: ParameterLocation, operation: &mut Operation) -> Result<(), OperationError>;
```

`location` gives the first key of every `loc` that `extract` reports. It is
read once per extraction, so all the errors of one group are located in the
same part of the request. `describe` does not read it: it runs when the route
is registered, before any request exists, and takes its own `location`. The
extractor author passes the same location to both, as `Query<T>` does with
`ParameterLocation::Query`; nothing checks that the two agree. `values` borrows from the source (`Cow::Borrowed`
when nothing had to be decoded), so reading a parameter copies nothing until
`FromParam` builds the value. `RawParam::NotUnicode` is for sources that keep
raw bytes, such as headers: it is reported as `string_unicode` with the same
message `Path` uses. The query string never produces it, since invalid UTF-8
is replaced by U+FFFD, as in Starlette.

`QuerySource::new(query)` decodes the query string into its `(name, value)`
pairs: one list per request, plus one owned string for each name or value that
had to be decoded (a `+` or a `%XX`), whether or not the route reads that
parameter. Each `Query` argument of a handler decodes the query string again.
Each field then scans the list, which for the handful of parameters of a route
is cheaper than building a map, and `FromParam` builds the value from the
borrowed text (a `String` field copies it). A field that fails also collects
its errors in a list of its own. There is no `dyn` and no
`Any` on the request path: `extract` is generic, and the tuple implementations
of `ParamValues` (1 to 16 values, written by a macro like `PathParams`) read
each field with its own type.

`describe` always documents the `422` response, and adds one `Parameter` per
field through `Operation::add_parameter`, so the registration errors are the
ones that method already reports. Step 11 adds a header source and a cookie
source; `Header<T>` and `Cookie<T>` are then `extract` and `describe` with
another `ParamSource`.

## In the OpenAPI document

```json
"parameters": [
  {"name": "q", "in": "query", "required": true, "schema": {"type": "string"}},
  {"name": "skip", "in": "query", "required": false,
   "schema": {"type": "integer", "minimum": 0, "maximum": 4294967295, "default": 0}},
  {"name": "limit", "in": "query", "required": false,
   "schema": {"type": "integer", "minimum": 0, "maximum": 4294967295, "default": 10}},
  {"name": "tags", "in": "query", "required": false,
   "schema": {"type": "array", "items": {"type": "string"}}},
  {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}}
]
```

## Benchmark scenario

`query-params`: `GET /search?q=rust&limit=25` answering
`{"q":"rust","skip":0,"limit":25}`, with `q` required and `skip` and `limit`
defaulting to 0 and 10. fastapi-rust uses `Query<T>`; FastAPI
`q: str, skip: int = 0, limit: int = 10`; `axum` reads
`Query<HashMap<String, String>>` and converts each value by hand, since the
benchmark crate has no `serde` derive. It measures decoding the query string
and reading three parameters, one of them from its default. The numbers are in
`docs/benchmarks.md` once the full measurement is run.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Declaring parameters | from the function signature | a `Params` implementation (a derive can come later) |
| `Option<T>` in the schema | `anyOf: [T, null]`, `default: null` | the schema of `T`, `required: false` |
| A `list` without a default | required, and needs `Query()` to be read from the query | `Vec<T>`: never required, empty when absent |
| `title` in each schema | `"Skip"`, `"Limit"`, ... | none |
| Integer text `1.0`, ` 1`, `1_000` | accepted (Pydantic) | `int_parsing`, as for path parameters (step 4) |
| A default on an `Option` or a `Vec` | allowed | not available: `Field::default` needs a `FromParam` type |
| Errors of several arguments (two `Query`, or `Path` and `Query`) | all reported in one `422`: path, query, header, cookie, then body | all reported in one `422`, in the order of the handler's arguments ([step 14](14-error-collection.md)) |
| Value constraints (`Query(ge=1, le=100)`, `min_length`, ...) | declared on `Query()` | declared on the `Field` (`Field::new("limit").ge(1).le(100)`), checked and published ([step 8](08-validation.md)) |

## Running it

```bash
cargo run -p fastapi-rust --example search
curl 'http://127.0.0.1:8000/search?q=rust&limit=25'
# {"q":"rust","skip":0,"limit":25,"tags":[],"sort":null}
curl 'http://127.0.0.1:8000/search?q=rust&tags=web&tags=async&sort=name'
# {"q":"rust","skip":0,"limit":10,"tags":["web","async"],"sort":"name"}
curl 'http://127.0.0.1:8000/search?limit=ten&tags=a'
curl http://127.0.0.1:8000/openapi.json
```
