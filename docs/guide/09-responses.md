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

> This chapter covers the first phase of the step. Struct responses, which
> need the object schemas and `Json<T>` of step 6, and the `response-model`
> benchmark scenario come in its second phase.

## The same app in FastAPI and in RastApi

```python
from fastapi import FastAPI, HTTPException, Response

app = FastAPI()

@app.post("/items", status_code=201)
async def create_item():
    return {"item_id": 1}

@app.get("/items/{item_id}", responses={404: {"description": "Not Found"}})
async def read_item(item_id: int):
    if item_id != 1:
        raise HTTPException(status_code=404, detail=f"item {item_id} not found")
    return {"item_id": item_id}

@app.delete("/items/{item_id}", status_code=204)
async def delete_item(item_id: int):
    return Response(status_code=204)
```

```rust
use rastapi::{Created, Json, NoContent, Path, RastApi, Status};
use serde_json::{Value, json};

async fn create_item() -> Created<Json<Value>> {
    Status(Json(json!({"item_id": 1})))
}

async fn read_item(Path(item_id): Path<u32>) -> Result<Json<Value>, Status<404, String>> {
    if item_id == 1 {
        Ok(Json(json!({"item_id": item_id})))
    } else {
        Err(Status(format!("item {item_id} not found")))
    }
}

async fn delete_item(Path(_item_id): Path<u32>) -> NoContent {
    Status(())
}

let app = RastApi::new()
    .post("/items", create_item)
    .get("/items/{item_id}", read_item)
    .delete("/items/{item_id}", delete_item);
```

In FastAPI the status code lives in the decorator (`status_code=201`) and the
extra responses in a dictionary (`responses={404: ...}`); both can drift away
from what the function really returns. In RastApi they are the return type,
so the compiler keeps the code and the documentation together:
`Status<201, Json<T>>` answers `201` *and* documents `201`, never `200`.

`read_item` is documented as:

```json
"responses": {
  "200": {"description": "Successful Response",
          "content": {"application/json": {"schema": {}}}},
  "404": {"description": "Not Found",
          "content": {"text/plain; charset=utf-8": {"schema": {"type": "string"}}}},
  "422": {"description": "Validation Error"}
}
```

The schema of `Json<Value>` is `{}`, JSON Schema's "anything": a
`serde_json::Value` can hold any JSON. A typed `Json<T>` publishes the schema
of `T`.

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
| `Status<CODE, T>` | what `T` documents, under `CODE` |
| `Result<T, E>` | what `T` documents and what `E` documents |
| `StatusCode`, `Response`, `(StatusCode, T)`, `Undocumented<T>` | nothing |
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
| `InvalidStatus` | a status outside `100..=999` |
| `EmptyResponseContentType` | content with an empty content type |

The same response documented twice is accepted once, so
`Result<String, String>` documents one `200`.

The responses are rendered in ascending order of status, so the document stays
the same byte for byte whatever order they were added in. The `422
Validation Error` of step 4 is unchanged and takes its place in that order;
if the handler documents a `422` of its own, that one is kept.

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

The arguments are described first, then the return type. A handler whose
return type does not implement `OperationOutput` no longer compiles as a
RastApi handler, exactly as for arguments in step 4.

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

**Answering.** `Status` sends `(StatusCode, T)` to `axum`, which builds `T`'s
response and then overwrites its status. So the response carries `CODE`
whatever `T` would have answered.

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
no value, only the type, so RastApi cannot know which status to document.
They document nothing; such a route keeps the default `200` entry. Use
`Status<CODE, T>` when the code is fixed, and `Result` with a `Status` on each
side when there are two.

`Result<Json<Item>, StatusCode>` is a common middle ground: the `Ok` side is
documented, the error codes are not.

`Undocumented<T>` documents nothing for any `T` that can become a response.
Use it for response types of other crates: Rust's orphan rule forbids
implementing RastApi's trait for another crate's type, so the wrapper is the
way in.

## What changed in existing documents

Before this step, every operation rendered `"200": {"description":
"Successful Response"}`. A handler that returns text, such as `|| async {
"hello" }`, now documents its body:

```json
"200": {"description": "Successful Response",
        "content": {"text/plain; charset=utf-8": {"schema": {"type": "string"}}}}
```

An operation whose return type documents nothing (`()`, `StatusCode`,
`Undocumented<T>`) renders exactly the bytes it rendered before. The tests of
earlier steps whose handlers return text were updated to expect the new
entry; nothing else in them changed.

## Known gaps

- **Struct responses.** Until step 6's object schemas arrive, `Json<T>` can
  only document the types that implement `Schema` today (numbers, strings,
  `Vec`, `Option`, `serde_json::Value`). The second phase of this step adds
  struct responses as `$ref`s to `components.schemas`.
- **Non-finite floats.** Step 3 left this to step 9: `Json<f64>` holding `NaN`
  or an infinity is written as `null`, which `{"type":"number"}` does not
  accept. It is still the case. The schema describes every value that has a
  JSON form; refusing such responses belongs with the error handling of step
  10.
- **`Status` around a `Result`.** `Status<201, Result<Json<T>, StatusCode>>`
  answers its error side with `201` too, because `Status` overwrites whatever
  status its value has. Put the `Status` on each side instead.
- **The `422` response** still has no `content` schema (FastAPI's
  `HTTPValidationError`); this step leaves it as step 4 wrote it.
- **Other `axum` response types** (`Redirect`, `Bytes`, header tuples such as
  `(HeaderMap, T)`) have no `OperationOutput`; wrap them in `Undocumented`.

## Known differences from FastAPI

| Case | FastAPI | RastApi |
|------|---------|---------|
| Where the status code is declared | the decorator (`status_code=201`), apart from the return value | the return type (`Status<201, T>`), which also sets it |
| A handler returning a string | `application/json` with the empty schema (the default response class is JSON) | `text/plain; charset=utf-8` with a string schema, as `axum` sends it |
| Extra statuses (`404`) | declared by hand in `responses={...}` | documented from the error side of a `Result` |
| Description of a main response with a non-`2xx` code | "Successful Response" | the reason phrase ("Not Found") |
| A body declared for `204` | dropped from the document | a registration error |
| Several possible statuses for one return type | documented as declared | documented once each; the same status with different content is a registration error |

## Running it

```bash
cargo run -p rastapi --example responses
curl -i -X POST http://127.0.0.1:8000/items
curl -i http://127.0.0.1:8000/items/2
curl -i -X DELETE http://127.0.0.1:8000/items/1
curl http://127.0.0.1:8000/openapi.json
```
