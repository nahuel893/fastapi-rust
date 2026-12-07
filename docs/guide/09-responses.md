# Step 9: responses and status codes

Step 4 taught handler *arguments* to describe what they read. This step does
the same for the *return type*: what a handler answers, and with which status
code, is now part of the OpenAPI document, derived from the type alone. Four
pieces were added:

- **`OperationOutput`**, the mirror of `OperationInput` for return types;
- **`ResponseDoc`** and **`Operation::add_response`**, the documented
  responses of an operation, keyed by status;
- **`Status<CODE, T>`**, which answers `T` with the status `CODE` and documents
  it there (`Created<T>`, `Accepted<T>` and `NoContent` name the common ones);
- **`Undocumented<T>`**, for a response you want, or have to, leave out.

`Endpoint` now requires every return type to implement `OperationOutput`.

A struct answered as `Json<T>` is published once, under
`components.schemas`, and referred to with `$ref`, like a struct read as a
body in step 6.

## The same app in FastAPI and in fastapi-rust

```python
from fastapi import FastAPI, HTTPException, Response
from pydantic import BaseModel

app = FastAPI()

class Item(BaseModel):
    item_id: int
    name: str

class Problem(BaseModel):
    detail: str

@app.post("/items", status_code=201, response_model=Item)
async def create_item():
    return {"item_id": 1, "name": "Widget"}

@app.get("/items/{item_id}", response_model=Item, responses={404: {"model": Problem}})
async def read_item(item_id: int):
    if item_id != 1:
        raise HTTPException(status_code=404, detail=f"item {item_id} not found")
    return {"item_id": item_id, "name": "Widget"}

@app.delete("/items/{item_id}", status_code=204)
async def delete_item(item_id: int):
    return Response(status_code=204)
```

```rust
use fastapi_rust::{Created, Definitions, FastApi, Json, JsonSchema, NoContent, ObjectSchema, Path, Schema, Status};
use serde::Serialize;

#[derive(Serialize)]
struct Item {
    item_id: u32,
    name: String,
}

// Written by hand until step 7 derives it; `Problem { detail: String }` is
// the same with its own name and field.
impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(ObjectSchema::new()
                .required("item_id", definitions.schema_of::<u32>())
                .required("name", definitions.schema_of::<String>()))
        });
    }
}

async fn create_item() -> Created<Json<Item>> {
    Status(Json(Item { item_id: 1, name: "Widget".to_owned() }))
}

async fn read_item(Path(item_id): Path<u32>) -> Result<Json<Item>, Status<404, Json<Problem>>> {
    if item_id == 1 {
        Ok(Json(Item { item_id, name: "Widget".to_owned() }))
    } else {
        Err(Status(Json(Problem { detail: format!("item {item_id} not found") })))
    }
}

async fn delete_item(Path(_item_id): Path<u32>) -> NoContent {
    Status(())
}

let app = FastApi::new()
    .post("/items", create_item)
    .get("/items/{item_id}", read_item)
    .delete("/items/{item_id}", delete_item);
```

The full program is `crates/fastapi-rust/examples/responses.rs`.

In FastAPI the status code lives in the decorator (`status_code=201`), the
response model in another argument (`response_model=Item`) and the extra
responses in a dictionary (`responses={404: ...}`). All three can drift away
from what the function really returns. In fastapi-rust they are the return type,
so the compiler keeps the code and the documentation together:
`Status<201, Json<T>>` answers `201` *and* documents `201`, never `200`.

`read_item` is documented as:

```json
"responses": {
  "200": {"description": "Successful Response",
          "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Item"}}}},
  "404": {"description": "Not Found",
          "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Problem"}}}},
  "422": {"description": "Validation Error"}
}
```

and `Item` and `Problem` appear once each under `components.schemas`, even
though `Item` is answered by two routes. A `Json<serde_json::Value>` is
documented as `{}`, JSON Schema's "anything": a `Value` can hold any JSON.

## Describing a return type: `OperationOutput`

```rust
pub trait OperationOutput {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
}
```

It is the same signature as `OperationInput::describe`: no `self`, because it
runs once when the route is registered, before any response exists. A return
type documents itself with one `Operation` method:

```rust
operation.add_response(201, ResponseDoc::content("application/json", u64::schema()))?;
operation.add_response(204, ResponseDoc::empty())?;
```

`ResponseDoc` holds only the content. The description follows from the
status, as FastAPI writes it: "Successful Response" for any `2xx`, the
reason phrase otherwise ("Not Found", "Conflict"), and "Additional Response"
for a code that has none.

What each return type documents:

| Return type | Documented as |
|-------------|---------------|
| `Json<T>`, `T: Schema` | `200`, `application/json`, the schema of `T` |
| `String`, `&'static str`, `Cow<'static, str>` | `200`, `text/plain; charset=utf-8`, a string |
| `Html<T>` | `200`, `text/html; charset=utf-8`, a string |
| `()` | `200`, no content |
| `Status<CODE, T>` | what `T` documents, under `CODE`; `CODE` without content when `T` documents no response |
| `Result<T, E>` | what `T` documents and what `E` documents |
| `ValidationError` | `422 Validation Error`, the same entry validating extractors add |
| `PathRejection` | `422`, and `500` with a text message |
| `JsonRejection` | `400` and `413` with a text message, `415` with `{"detail": string}`, `422` |
| `StatusError<CODE>` ([step 10](10-errors.md)) | `CODE`, `application/json`, the named schema `HTTPError` |
| `StatusCode`, `Response`, `(StatusCode, T)`, `HttpError` ([step 10](10-errors.md)), `Undocumented<T>`, `Infallible` | nothing |
| (nothing documented at all) | `200` "Successful Response" without content, as before this step |

The content types are the ones `axum` really sends for those types; a test
compares the documented content type with the `Content-Type` header of the
answer for each of them.

`add_response` refuses, and the route is rejected with
`RouteError::InvalidHandler`, when:

| Error | Case |
|-------|------|
| `ConflictingResponse` | the same status documented twice with different content, such as `Result<Json<u32>, Json<String>>` (both `200`) |
| `ResponseContentNotAllowed` | content under a status whose responses never have a body: `1xx`, `204`, `205`, `304`. `Status<204, Json<T>>` is a registration error |
| `InvalidStatus` | a status outside `100..=999`, given to `add_response` or `with_status` |
| `EmptyResponseContentType` | content with an empty or blank content type |

The same response documented twice is accepted once, so
`Result<String, String>` documents one `200`.

The responses are rendered in ascending order of status, so the document stays
the same byte for byte whatever order they were added in. The `422
Validation Error` of step 4 is unchanged and takes its place in that order;
if the handler documents a `422` of its own, that one is kept.

## Struct responses: `schema_of` and `components.schemas`

A struct's schema is a reference, `{"$ref": "#/components/schemas/Item"}`;
its object schema is a *named* schema that has to be registered so the
document can publish it (step 6). `Json<T>` therefore documents its response
through `Operation::schema_of`, not `T::schema()`:

```rust
impl<T: Schema> OperationOutput for Json<T> {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let schema = operation.schema_of::<T>();
        operation.add_response(200, ResponseDoc::content("application/json", schema))
    }
}
```

`schema_of` returns the same schema as `T::schema()` and also registers, in
the route's operation, every named schema `T` needs (`Vec<Item>` registers
`Item`). When the route is registered the app checks that every `$ref` in the
operation has its named schema, then merges the route's named schemas into
the document's. So:

- a struct used only as a response is published, like one read as a body;
- the same struct as body and response of one route, or answered by several
  routes, is published once;
- two different types that claim the same name are a registration error
  (`RouteError::InvalidSchema`), wherever each is used.

`Status` and `Result` describe their inner types on the same operation, so a
struct inside `Created<Json<Item>>` or on the error side of a `Result` is
registered too.

A return type of your own that answers a struct must do the same: build the
schema with `operation.schema_of::<T>()`. With `T::schema()` the document
would hold a `$ref` to a name nobody registered, and the route is rejected
with `SchemaError::DanglingReference`, before any request.

## How `Endpoint` reads the return type

Step 4's `Endpoint` matched the function's argument types with `FnOnce(T1,
T2) -> Fut`. The return type was right there: it is the `Output` of the
future `Fut`. This step adds one bound and one call:

```rust
impl<F, Fut, M, T1, T2> Endpoint<(M, T1, T2)> for F
where
    F: Handler<(M, T1, T2), ()> + FnOnce(T1, T2) -> Fut,
    Fut: Future,
    Fut::Output: OperationOutput,
    T1: OperationInput,
    T2: OperationInput,
{
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        T1::describe(route, operation)?;
        T2::describe(route, operation)?;
        <Fut::Output as OperationOutput>::describe(route, operation)
    }
}
```

(Since [step 14](14-error-collection.md) the `Handler` bound is replaced by
the bounds `axum` uses, written out, and the implementation also has `call`.)

The arguments are described first, then the return type. A handler whose
return type does not implement `OperationOutput` no longer compiles as a
fastapi-rust handler, exactly as for arguments in step 4.

## `Status<CODE, T>`: a number in a type

```rust
pub struct Status<const CODE: u16, T>(pub T);
pub type Created<T> = Status<201, T>;
```

`const CODE: u16` is a *const generic*: a type parameter that is a value
rather than a type. `Status<201, Json<Item>>` and `Status<404, Json<Item>>` are
two different types, and the code is known to the compiler, so `describe` can
read it without any value at hand.

You build it with `Status(value)`; the code comes from the return type.
Writing `Created(value)` does not work: Rust does not let a type alias be used
as a constructor.

**Answering.** `Status` builds `T`'s response and then overwrites its
status with `CODE`, so the response carries `CODE` whatever `T` would have
answered. Two exceptions keep the answer honest:

- a `500` the framework builds for its own failure is sent untouched.
  `Json<T>` answers `500` when `T` fails to serialize; `Created<Json<T>>`
  must not turn that into a `201`. Such a response carries a private marker
  in its extensions, and `Status` keeps the status of a marked response
  only. A `5xx` answered on purpose (a `StatusError<503>`, an `HttpError`
  or a `StatusCode` of `500`) is the value's answer like any other status,
  so it becomes `CODE`, as the document says;
- when `CODE` is a status whose responses never have a body (`1xx`, `204`,
  `205`, `304`), the body is dropped with its `Content-Type` and
  `Content-Length`, whatever `T` is. `Status<204, Undocumented<Json<u32>>>`
  answers an empty `204`.

**Documenting.** `Status` must document what `T` documents, moved to `CODE`.
It does so with `Operation::with_status`:

```rust
impl<const CODE: u16, T: OperationOutput> OperationOutput for Status<CODE, T> {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        operation.with_status(CODE, |inner| T::describe(route, inner))
    }
}
```

`with_status` sets the responses already documented aside, lets `T` describe
itself, takes what `T` documented (usually one `200`) and adds every one of
those responses back under `CODE`, through the same checks as `add_response`.
That is where `Status<204, Json<T>>` is caught: the `200` with content of
`Json<T>` moves to `204`, which cannot carry content. Since the response
carries `CODE` at run time whatever `T` says, *every* status `T` documents
moves, not only `200`: `Status<202, Status<201, String>>` answers and
documents `202`.

When `T` documents no response at all (`StatusCode`, `Response`,
`Undocumented<U>`), `with_status` still documents `CODE`, without content:
the answer carries `CODE` anyway. So `Status<201, StatusCode>` documents
`201`, never `200`.

A `ValidationError` documents its `422` as a flag rather than a response (see
"fastapi-rust's own error answers" below), and that answer moves too:
`Status<400, ValidationError>` documents `400` with its body, `{"detail":
[...]}` as `application/json`, and no `422` for it; a `422` that comes from
validating the handler's arguments stays. Since the body is content,
`Status<204, ValidationError>` is a `ResponseContentNotAllowed` registration
error, like `Status<204, Json<T>>`.

**A code that is not a code.** HTTP codes are three digits. `Status<1000, T>`
does not compile:

```rust
impl<const CODE: u16, T> Status<CODE, T> {
    const VALID: () = assert!(CODE >= 100 && CODE <= 999, "...");
}
```

`into_response` and `describe` both evaluate `Self::VALID`. A constant is
computed by the compiler, so a failed `assert!` there is a compile error, not
a panic. The compiler evaluates it when it generates code for that `CODE`:
`cargo build` and `cargo test` report it, `cargo check` does not.

## Status codes only known at run time

`StatusCode`, `axum::response::Response` and `(StatusCode, T)` carry their
status as a *value*, chosen when the handler runs. At registration there is
no value, only the type, so fastapi-rust cannot know which status to document.
They document nothing; a route that returns only them keeps the default `200`
entry. Wrapped in `Status<CODE, T>` they document `CODE`, so use `Status` when
the code is fixed, and `Result` with a `Status` on each side when there are
two: `Result<Json<u32>, Status<404, Undocumented<&str>>>` documents `200` and
`404`.

`Result<Json<Item>, StatusCode>` is a common middle ground: the `Ok` side is
documented, the error codes are not.

`Undocumented<T>` documents nothing for any `T` that can become a response.
Use it for response types of other crates: Rust's orphan rule forbids
implementing fastapi-rust's trait for another crate's type, so the wrapper is the
way in.

## What changed in existing documents

Before this step, every operation rendered `"200": {"description":
"Successful Response"}`. A handler that returns text, such as `|| async {
"hello" }`, now documents its body:

```json
"200": {"description": "Successful Response",
        "content": {"text/plain; charset=utf-8": {"schema": {"type": "string"}}}}
```

An operation whose return type documents nothing (`StatusCode`,
`Undocumented<T>`) renders exactly the bytes it rendered before, the default
`200` entry. `()` renders the same bytes for another reason: it *does*
document a response, `200` without content. The difference shows when they
are combined:

| Return type | With `()` | With `StatusCode` |
|-------------|-----------|-------------------|
| `Status<204, _>` | `204`, moved from the `200` of `()` | `204`, because `T` documents nothing |
| `Result<_, Status<404, String>>` | `200` and `404` | only `404`: nothing documents a `200` |
| `Result<_, Json<u32>>` | `ConflictingResponse`: two different `200`s | the `200` of `Json<u32>` |

The tests of earlier steps whose handlers return text or `Json<T>` were
updated to expect the new entry; nothing else in them changed.

## fastapi-rust's own error answers

`ValidationError`, `PathRejection` and `JsonRejection` are responses too, so
a handler may return them, as in `Result<Json<Item>, ValidationError>`. Each
documents the statuses it can answer. `ValidationError` documents `422` by
calling `may_fail_validation`, the same entry a validating extractor adds, so
a route that both reads `Path<u32>` and returns a `ValidationError` lists one
`422`. Returned by the handler, that `422` counts as a documented response, as
any error side does: a handler that answers only a `ValidationError` (or
`Result<StatusCode, ValidationError>`) lists `422` alone, without the default
`200`. (Until step 10 it also listed the default `200`.) `PathRejection` adds the `500` it answers when a route's parameter
count does not match, and `JsonRejection` the `400` and `413` of a body that
cannot be read and the `415` of a wrong `Content-Type`. `Infallible`, the
error of a `Result` that cannot fail, documents nothing.

## Known gaps

- **Non-finite floats.** Step 3 left this to step 9: `Json<f64>` holding `NaN`
  or an infinity is written as `null`, which `{"type":"number"}` does not
  accept. It is still the case. The schema describes every value that has a
  JSON form; refusing such responses belongs with the error handling of step
  10.
- **`Status` around a `Result`.** `Status<201, Result<Json<T>, StatusCode>>`
  answers its error side with `201` too, a `5xx` included, because
  `Status` overwrites the status of its value. Put the `Status` on each side
  instead.
- **`impl IntoResponse` as a return type** does not compile: it names no
  type that could document itself. The compiler says so ("is not a fastapi-rust
  handler", with a note naming `OperationOutput` and `Undocumented<T>`).
  Write `Undocumented<impl IntoResponse>` to keep it out of the document.
- **`Content-Length: 0` on body-less statuses.** `Status` removes the length
  of a dropped body; `axum`'s router then writes `Content-Length: 0` for the
  empty body, which matches it. `hyper` leaves the header out on the wire for
  `1xx`, `204` and `304`; only `205` sends `Content-Length: 0`.
- **The `422` response** still has no `content` schema (FastAPI's
  `HTTPValidationError`); this step leaves it as step 4 wrote it.
- **Other `axum` response types** (`Redirect`, `Bytes`, header tuples such as
  `(HeaderMap, T)`) have no `OperationOutput`; wrap them in `Undocumented`.

## Benchmark scenario

`response-model`: `GET /users/7` answering
`{"id":7,"name":"Ada Lovelace","email":"ada@example.com","tags":["admin","math"]}`.
The stored user also holds a password, which the answer leaves out. FastAPI
returns the stored dict and lets `response_model=User` validate and filter it
on every request. fastapi-rust and `axum` turn the record into a `User` struct,
which has no password field, and answer `Json<User>`: the filter is the type,
so it costs a move, not a validation. The numbers are in `docs/benchmarks.md`
once the full measurement is run.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Where the status code is declared | the decorator (`status_code=201`), apart from the return value | the return type (`Status<201, T>`), which also sets it |
| A handler returning a string | `application/json` with the empty schema (the default response class is JSON) | `text/plain; charset=utf-8` with a string schema, as `axum` sends it |
| Extra statuses (`404`) | declared by hand in `responses={...}` | documented from the error side of a `Result` |
| Description of a main response with a non-`2xx` code | "Successful Response" | the reason phrase ("Not Found") |
| A body declared for `204` | dropped from the document | a registration error |
| Several possible statuses for one return type | documented as declared | documented once each; the same status with different content is a registration error |
| Leaving fields out of an answer (`response_model`) | the returned value is validated against the model and filtered on every response; a value that does not fit is a `500` | the answer is a struct of the response type; a field it does not have cannot be sent, and a value that does not fit does not compile |
| The response model's schema | under `components.schemas`, named after the class | under `components.schemas`, named by its `Schema` implementation |

## Running it

```bash
cargo run -p fastapi-rust --example responses
curl -i -X POST http://127.0.0.1:8000/items
curl -i http://127.0.0.1:8000/items/2
curl -i -X DELETE http://127.0.0.1:8000/items/1
curl http://127.0.0.1:8000/openapi.json
```
