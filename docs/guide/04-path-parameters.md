# Step 4: path parameters and the extractor mechanism

This step gives handlers their first typed argument, `Path<T>`, and, more
importantly, the mechanism every later argument type plugs into. Five pieces
were added:

- **`OperationInput`**, a trait for handler arguments that describe themselves
  to the route's OpenAPI `Operation`;
- **`Endpoint<T>`**, the bound the route methods now require: an `axum`
  handler whose arguments all implement `OperationInput`;
- **`FromParam`**, which reads one parameter from its text, with FastAPI's
  error types and messages;
- **`ValidationError`**, the `422` answer in FastAPI's format;
- **`Path<T>`**, the first extractor built on all of the above.

The error location (`loc`) is critical algorithm C6 of the design, so it
comes with Lean proofs.

## The same app in FastAPI and in fastapi-rust

```python
from fastapi import FastAPI

app = FastAPI()

@app.get("/items/{item_id}")
async def read_item(item_id: int):
    return {"item_id": item_id}
```

```rust
use fastapi_rust::{FastApi, Json, Path};
use serde_json::{Value, json};

async fn read_item(Path(item_id): Path<u32>) -> Json<Value> {
    Json(json!({"item_id": item_id}))
}

let app = FastApi::new().get("/items/{item_id}", read_item);
```

FastAPI matches the function parameter to the template by its *name*
(`item_id`). fastapi-rust matches by *position*: `Path<T>` holds one value per
template parameter, in template order. Several parameters are a tuple:

```rust
async fn read_user_item(Path((user_id, item_id)): Path<(u64, String)>) -> String {
    format!("{user_id}: {item_id}")
}
```

`Path(item_id): Path<u32>` is a *pattern* in the argument position: it
unpacks the one-field struct `Path` so the body sees a plain `u32`.

## What an extractor is in `axum`

An `axum` handler is an async function whose arguments are built from the
request. Each argument type says how, by implementing one of two traits:

- `FromRequestParts`: built from the method, URI and headers, without the
  body. Any number of arguments can do this.
- `FromRequest`: may consume the body. Only the *last* argument can, because
  the body is a stream that can be read once.

When a request arrives, `axum` builds the arguments in order. If one fails,
its *rejection* (any type that can become a response) is answered and the
handler never runs. `Path<T>`'s rejection is `PathRejection`: `422` with the
validation errors, or `500` in the one case that is a server mistake (see
below).

## Describing an argument: `OperationInput`

FastAPI reads the handler's signature with Python's introspection when the
route is registered, and builds the OpenAPI operation from the parameter
types. Rust has no run-time introspection, so fastapi-rust asks the types
themselves. Every handler argument implements:

```rust
pub trait OperationInput {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
}
```

`describe` takes no `self`, like `Schema::schema`: it runs when the route is
registered, before any value exists. `RouteInfo` gives the method and the
path template; `Operation` has one method per thing an argument can declare:

| Method | Declares | Refused with |
|--------|----------|--------------|
| `set_path_parameters(route, schemas)` | the schema of each template parameter, in order | `DuplicatePathExtractor` (second call), `PathParameterCount` (wrong count) |
| `add_parameter(parameter)` | a query, header or cookie parameter | `PathParameterNotAllowed` (a path one), `DuplicateParameter` |
| `set_request_body(body)` | the request body | `DuplicateRequestBody` |
| `may_fail_validation()` | the `422` response | never |

A refusal becomes `RouteError::InvalidHandler` and, like every other route
error, is reported by `into_router` together with the others. So
`Path<(u32, u32)>` on `/items/{id}` is an error when the app is built, not a
surprise on the first request.

`axum`'s own `HeaderMap`, `Method`, `Uri` and `Request` implement
`OperationInput` and describe nothing. Any other foreign extractor does not
compile as a fastapi-rust handler argument until it implements the trait; Rust's
orphan rule then requires a wrapper type of your own (shown below).

## How `Endpoint` reads a function's argument types

`FastApi::get` used to require `H: Handler<T, ()>` (step 1). It now requires:

```rust
pub trait Endpoint<T>: Handler<T, ()> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
}
```

Since [step 14](14-error-collection.md) `Endpoint` no longer builds on
`Handler`: it reads the arguments itself, with a second method, `call`, and
the bounds `axum` uses are written out in its implementations.

`axum` implements `Handler` once per number of arguments, with a macro, and
uses `T` to tell those implementations apart: `((),)` for no arguments,
`(M, T1, T2)` for two, and so on. fastapi-rust does the same, with the same
markers, adding one bound per argument:

```rust
impl<F, Fut, M, T1, T2> Endpoint<(M, T1, T2)> for F
where
    F: Handler<(M, T1, T2), ()> + FnOnce(T1, T2) -> Fut,
    Fut: Future,
    T1: OperationInput,
    T2: OperationInput,
{
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        T1::describe(route, operation)?;
        T2::describe(route, operation)?;
        Ok(())
    }
}
```

This is how a function's argument types are read without introspection: the
compiler picks the implementation whose `FnOnce(T1, T2)` matches the
function, and `T1`, `T2` are its argument types. The macro writes it for 0 to
16 arguments. The route method stores `H::describe`, a plain function
pointer, and calls it once when the route is accepted. The return type is not
constrained yet; step 9 adds response models here.

After the arguments have run, a template parameter nobody declared is
documented as a required string. A route like `get("/items/{id}", || async
{})` therefore still lists `id`: an OpenAPI document whose operation omits a
parameter of its path is invalid.

## Writing a new extractor

The acceptance criterion of this step: a new extractor is added by creating a
new file, without editing existing ones. `tests/extension.rs` does exactly
that. A header extractor:

```rust
use axum::extract::FromRequestParts;
use axum::http::{StatusCode, request::Parts};
use fastapi_rust::{Operation, OperationError, OperationInput, Parameter, ParameterLocation, RouteInfo, Schema};

/// The `x-api-key` header.
struct ApiKey(String);

// 1. Extract it at request time, as any `axum` extractor.
impl<S: Send + Sync> FromRequestParts<S> for ApiKey {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let value = parts.headers.get("x-api-key").and_then(|v| v.to_str().ok());
        value.map(|v| ApiKey(v.to_owned())).ok_or(StatusCode::UNAUTHORIZED)
    }
}

// 2. Describe it at registration time.
impl OperationInput for ApiKey {
    fn describe(_route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.add_parameter(Parameter::new(ParameterLocation::Header, "x-api-key", true, String::schema()))
    }
}
```

`FastApi::new().get("/me", |ApiKey(key): ApiKey| async move { key })` now
documents the header in `/openapi.json` and rejects requests without it. A
body extractor is the same with `FromRequest` and `set_request_body`. To use a
foreign `axum` extractor, wrap it (`struct MyQuery<T>(axum::extract::Query<T>)`)
and implement both traits on the wrapper. The query, body, header and cookie
extractors of steps 5, 6 and 11 are built this way.

## Reading a parameter: `FromParam`

A path parameter arrives as text, already percent-decoded (`a%20b` is
`a b`). `FromParam::from_param(text)` turns it into a value or a `ParamError`
holding the FastAPI error `type`, its message and an optional context. Each
parser is a pure function:

| Type | Accepted text | Error `type` |
|------|---------------|--------------|
| `i8` to `i64`, `isize`, `u8` to `u64`, `usize` | an optional `+` or `-`, then ASCII digits | `int_parsing` |
| the same, out of the type's range | | `greater_than_equal` (`ctx: {"ge": min}`) or `less_than_equal` (`ctx: {"le": max}`) |
| `f32`, `f64` | what Rust's `str::parse` accepts | `float_parsing` |
| the same, `nan`, `inf` or `infinity` (any case or sign) | | `finite_number` |
| the same, out of the type's finite range (`1e39` for `f32`) | | `greater_than_equal` or `less_than_equal`, as for integers |
| `bool` | `true`, `false`, `1`, `0`, `on`, `off`, `yes`, `no`, `t`, `f`, `y`, `n`, any case | `bool_parsing` |
| `String` | anything | |

The range check reads its bounds from the type's `Schema`, so the `minimum`
and `maximum` published in OpenAPI and the numbers in the error message come
from the same place and cannot drift apart. Digits are accumulated with
checked arithmetic: `4294967296` for a `u32`, or a number of sixty digits,
is a `less_than_equal` error, never an overflow or a panic.

Floats work the same way. `f32` publishes `minimum` and `maximum` of
±3.4028234663852886e+38 (`f32::MAX`) and `f64` ±1.7976931348623157e+308,
because `format` alone does not constrain anything: `1e39` is a valid JSON
number, but not an `f32`. The text is compared with the bounds as an `f64`,
so `1e400`, which does not even fit an `f64`, is still a range error and not
an infinity. An `f32` is then parsed directly from the text, so it is rounded
once, not twice through `f64`.

Your own types implement `FromParam` (and `Schema`) to be usable in
`Path<T>`; the trait's documentation has an example.

## The 422 answer

Every parameter that fails is reported, in template order, in one answer:

```bash
curl -i http://127.0.0.1:8000/items/abc
# HTTP/1.1 422 Unprocessable Entity
# content-type: application/json
# {"detail":[{"type":"int_parsing","loc":["path","item_id"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"abc"}]}

curl http://127.0.0.1:8000/items/-1
# {"detail":[{"type":"greater_than_equal","loc":["path","item_id"],"msg":"Input should be greater than or equal to 0","input":"-1","ctx":{"ge":0}}]}
```

This is FastAPI's body, key for key and in the same order: `type`, `loc`,
`msg`, `input`, and `ctx` only when the error has one. `loc` starts with the
part of the request (`"path"`), followed by keys (strings) and array indexes
(numbers) down to the offending value. `ValidationError`, `ErrorDetail` and
`Loc` are public, so any extractor can answer the same way.

The document now lists the parameter and the possible `422`:

```json
"/items/{item_id}": {
  "get": {
    "parameters": [
      {"name": "item_id", "in": "path", "required": true,
       "schema": {"type": "integer", "minimum": 0, "maximum": 4294967295}}
    ],
    "responses": {
      "200": {"description": "Successful Response"},
      "422": {"description": "Validation Error"}
    }
  }
}
```

An operation with no parameters is rendered exactly as before step 4. Since
step 9 the `200` entry also lists the content the handler returns; see
[step 9](09-responses.md).

Two more cases answer without running the handler:

- A parameter that is not valid UTF-8 once decoded (`/files/a%FFb`) is a
  `string_unicode` error, located at that parameter, with its raw segment
  (`a%FFb`) as `input`. The other parameters are still read, so every bad
  parameter is reported, in template order. `axum` stops at the first such
  parameter and does not say which segment it was, so `Path` rebuilds the
  pairs from the matched route pattern and the request path when this
  happens.
- `Path<T>` seeing another number of parameters than it reads is a `500`: a
  server mistake, not the client's. `FastApi` checks the count against the
  template at registration, so it only happens outside that check: on a
  plain `axum` router, or when the app's router is nested under a prefix
  that has parameters of its own (`nest("/tenants/{tenant}", router)`), since
  `axum` then hands the prefix's parameters to the inner routes too. Nesting
  under a parameterized prefix is not supported; `axum`'s own `Path` has the
  same limit. A prefix without parameters (`nest("/api", router)`) works.

## What the Lean proofs guarantee

`proofs/FastapiRustProofs/ErrorLoc.lean` models JSON values, `Loc`, its
`resolve` (follow the keys and indexes, `none` if a step is missing), and
`collect`, the error collection of `Path`: given the request's
`(name, input)` pairs and whether each one parses, it returns the failures.

| Theorem | Statement |
|---------|-----------|
| `resolve_append` | resolving `a ++ b` is resolving `a`, then `b` inside the result |
| `collect_sound` | every reported pair is a parameter of the request, and it fails |
| `collect_complete` | every failing parameter is reported, and the report equals the filter of the failures, so it keeps template order |
| `collect_loc_resolves` | with unique names, `[name]` resolves, in the object the parameters form, to exactly the reported input |
| `collect_path_loc_resolves` | the same for the `["path", name]` fastapi-rust reports, through `resolve_append` |

Together they are C6 for path parameters: every reported location is a real
path into the input and points at the offending value. Names are unique
because the path template parser rejects duplicates (C1). Each theorem has a
property test of the same name: `resolve_append` on random JSON values in
`tests/validation.rs`, and the four `collect_` ones through HTTP in
`tests/path.rs`, sending random mixes of valid and invalid segments, some of
them not valid UTF-8 once decoded, to `/{a}/{b}/{c}/{d}` read as
`(u8, bool, i16, f32)`.

## Benchmark scenario

`path-param`: `GET /items/42` answering `{"item_id": 42}`, with `Path<u32>`
in fastapi-rust and `axum` and `item_id: int` in FastAPI. It measures the cost of
reading and validating one parameter. The numbers are in
`docs/benchmarks.md` once the full measurement is run.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Matching arguments to the template | by name | by position, in template order |
| Integer text `1.0`, ` 1`, `1_000` | accepted, as `1`, `1` and `1000` (Pydantic 2.14) | rejected with `int_parsing`: only an optional sign and digits |
| `nan`, `inf` for a float | accepted | rejected with `finite_number`: they have no JSON form |
| A template parameter the handler does not read | left out of the operation, which makes the document invalid | documented as a required string |
| Range of an integer | unbounded `int` unless constrained | the Rust type's range, published as `minimum`/`maximum` and checked |
| The `422` response in OpenAPI | has a `content` schema (`HTTPValidationError`) | description only, until object schemas arrive (step 6) |
| Mounting routes under a parameterized prefix | works (`include_router(router, prefix="/tenants/{tenant}")`): parameters are matched by name | not supported with `nest`: `Path` answers `500` |
| An argument type nobody described | introspected | does not compile until it implements `OperationInput` |

## Running it

```bash
cargo run -p fastapi-rust --example items
curl http://127.0.0.1:8000/items/42
curl http://127.0.0.1:8000/items/abc
curl http://127.0.0.1:8000/openapi.json

cd proofs && lake build
```
