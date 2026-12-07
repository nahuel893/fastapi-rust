# Step 10: errors, the equivalent of `HTTPException`

Step 9 made the return type the contract of a handler: what it answers, and
with which status, is documented from the type. This step adds the error a
handler answers on purpose, FastAPI's `HTTPException`, on top of that same
mechanism. Two types were added:

- **`HttpError`**, an error whose status is a value chosen when the handler
  runs; it documents nothing;
- **`StatusError<CODE>`**, the same error with the status in its type; it
  documents itself.

Both answer FastAPI's wire format: the status, `content-type:
application/json`, the body `{"detail": <detail>}` and any extra headers.

## What FastAPI does

```python
from fastapi import FastAPI, HTTPException

app = FastAPI()

items = {"foo": "The Foo Wrestlers"}

@app.get("/items/{item_id}")
async def read_item(item_id: str):
    if item_id not in items:
        raise HTTPException(
            status_code=404,
            detail="Item not found",
            headers={"X-Error": "There goes my error"},
        )
    return {"item": items[item_id]}
```

`raise` leaves the function, and every function that called it, until
something catches the exception. FastAPI catches `HTTPException` around the
call to your function and answers it with its exception handler:

```python
async def http_exception_handler(request, exc):
    headers = getattr(exc, "headers", None)
    if not is_body_allowed_for_status_code(exc.status_code):
        return Response(status_code=exc.status_code, headers=headers)
    return JSONResponse({"detail": exc.detail}, status_code=exc.status_code, headers=headers)
```

`detail` is anything JSON can hold: a string in the common case, a dict or a
list when the client needs more. The statuses that cannot carry a body (`1xx`,
`204`, `205`, `304`) are answered without one.

The exception is not part of the function's signature, so FastAPI cannot see
it when it builds the OpenAPI document. The `404` above is not documented
unless you also write `responses={404: {"model": Message}}` in the decorator,
by hand, where it can drift away from what the function raises.

## What Rust does instead: `Result`, `?` and `From`

Rust has no exceptions. A function that can fail says so in its return type,
`Result<T, E>`, and the caller has to look at which side it got before it can
use the value. Failing is returning `Err(e)`:

```rust
fn find(id: u32) -> Result<u32, StoreError> {
    if id == 1 { Ok(30) } else { Err(StoreError::Missing(id)) }
}
```

Passing the failure up, which an exception does by itself, is one character,
`?`:

```rust
fn price(id: u32) -> Result<u32, HttpError> {
    let price = find(id)?;
    Ok(price)
}
```

`find(id)?` is short for:

```rust
let price = match find(id) {
    Ok(value) => value,
    Err(error) => return Err(From::from(error)),
};
```

The `From::from` is what lets the two error types differ: `?` converts the
`StoreError` into the function's own error type, `HttpError`, through `impl
From<StoreError> for HttpError`. Without that implementation the program does
not compile. So the place where an application error becomes an HTTP answer
is written once, in that `From`, and the compiler checks that every `?` has
one.

What an exception gives implicitly, the type system makes explicit: a handler
that can fail returns `Result<T, E>`, `E` is in its signature, and so fastapi-rust
*can* see it when the route is registered. That is what makes the documented
form below possible.

## The same app in fastapi-rust

```rust
use axum::http::{HeaderName, HeaderValue};
use fastapi_rust::{FastApi, Json, Path, StatusError};

async fn read_item(Path(item_id): Path<String>) -> Result<Json<&'static str>, StatusError<404>> {
    if item_id == "foo" {
        Ok(Json("The Foo Wrestlers"))
    } else {
        Err(StatusError::new("Item not found").with_header(
            HeaderName::from_static("x-error"),
            HeaderValue::from_static("There goes my error"),
        ))
    }
}

let app = FastApi::new().get("/items/{item_id}", read_item);
```

`GET /items/bar` answers:

```
HTTP/1.1 404 Not Found
content-type: application/json
x-error: There goes my error
content-length: 27

{"detail":"Item not found"}
```

and the route is documented with its `404`, without a `responses=` to keep in
step:

```json
"responses": {
  "200": {"description": "Successful Response",
          "content": {"application/json": {"schema": {"type": "string"}}}},
  "404": {"description": "Not Found",
          "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HTTPError"}}}},
  "422": {"description": "Validation Error"}
}
```

with, once under `components.schemas`:

```json
"HTTPError": {"type": "object", "properties": {"detail": {}}, "required": ["detail"]}
```

The full program, with the other forms below, is
`crates/fastapi-rust/examples/errors.rs`.

## `HttpError`: a status chosen at run time

```rust
pub struct HttpError { /* status, detail, headers */ }

impl HttpError {
    pub fn new(status: StatusCode, detail: impl Into<Value>) -> Self;
    pub fn with_header(self, name: HeaderName, value: HeaderValue) -> Self;
    pub fn status(&self) -> StatusCode;
    pub fn detail(&self) -> &Value;
}
```

It is `raise HTTPException(...)` as a value:

```rust
Err(HttpError::new(StatusCode::NOT_FOUND, "Item not found"))
Err(HttpError::new(StatusCode::CONFLICT, json!({"field": "name", "msg": "taken"})))
```

- **The status** is an `http::StatusCode`, which only holds codes between
  100 and 999: an invalid status cannot be built, so it cannot fail when
  the error is answered.
- **The detail** is a `serde_json::Value`; `new` takes anything that converts
  into one (`&str`, `String`, numbers, `json!(...)`). The body is written as
  `{"detail":` followed by the value and `}`, in one buffer.
- **The headers** are added one by one with `with_header`, as typed
  `HeaderName` and `HeaderValue`, so an invalid header cannot be built either.
  The same name added twice sends both values. A `content-type` header
  replaces `application/json`, as in FastAPI, where the headers are given to
  `JSONResponse` before it sets its own content type.
- **The framing belongs to the framework.** A `content-length` or
  `transfer-encoding` header added with `with_header` is never sent: the
  body goes out with its real length. A length that disagreed with the body
  made `hyper` panic in debug builds (the connection closed with no answer)
  and wrote a corrupt HTTP/1.1 message in release builds, so it is dropped
  rather than trusted.
- **A status without a body** (`1xx`, `204`, `205`, `304`) is answered
  without body, `content-type` or `content-length`, even if `with_header`
  added them, with the other headers, as FastAPI's handler does. A `1xx`
  other than `101 Switching Protocols` cannot be the final answer of an
  HTTP/1.1 request: `hyper` refuses to send it and answers
  `500 Internal Server Error` instead, without the error's headers (checked
  over TCP for `100` and `103`). fastapi-rust does not work around it: an
  informational status is not an error to answer.

Because the status is a value, it is only known when the handler runs. When
the route is registered there is no value, only the type, so `HttpError`
documents nothing, like `StatusCode` in step 9: `Result<Json<u32>, HttpError>`
documents the `200` of `Json<u32>` and nothing for the error. That is where
FastAPI stands for every `HTTPException`.

## `StatusError<CODE>`: a status the compiler knows

```rust
pub struct StatusError<const CODE: u16> { /* detail, headers */ }

impl<const CODE: u16> StatusError<CODE> {
    pub fn new(detail: impl Into<Value>) -> Self;
    pub fn with_header(self, name: HeaderName, value: HeaderValue) -> Self;
    pub fn detail(&self) -> &Value;
}
```

It is the same idea as step 9's `Status<CODE, T>`: the status is a const
generic, part of the type, so `StatusError<404>` and `StatusError<409>` are
two types and `describe` can read the code without a value at hand. It
answers exactly as an `HttpError` with that status (its `IntoResponse` *is*
`HttpError::from(self).into_response()`), and documents:

```rust
impl<const CODE: u16> OperationOutput for StatusError<CODE> {
    fn describe(_: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        let schema = operation.schema_of::<DetailBody>();
        operation.add_response(CODE, ResponseDoc::content("application/json", schema))
    }
}
```

`DetailBody` is a private type whose `Schema` defines the named schema
`HTTPError` with `Definitions::define`, like any struct of step 6. Going
through `schema_of` and `add_response` means it gets every check of step 9 for
free:

- `HTTPError` is published once under `components.schemas`, however many
  routes and statuses refer to it;
- a type of yours that also claims the name `HTTPError` is a registration
  error (`RouteError::InvalidSchema`), as for any two types with one name;
- `StatusError<204>` (or `1xx`, `205`, `304`) is a registration error,
  `OperationError::ResponseContentNotAllowed`: content documented under a
  status that has no body. It never reaches a request;
- `StatusError<1000>` does not compile, through the same `const VALID`
  assertion as `Status`, checked by `new` as well as by `describe`, so even
  an error that is built and never answered is refused. As there,
  `cargo build` and `cargo test` report it, `cargo check` does not.

The detail is documented as `{}`, JSON Schema's "anything", because that is
what it is: any JSON value.

`?` turns a `StatusError` into an `HttpError` (`impl From<StatusError<CODE>>
for HttpError`), so a helper can return a precise `StatusError<404>` and a
handler that fails in several ways can still return `HttpError`.

## Your own error enum: the recommended pattern

Application code should not know about HTTP: a store fails with a
`StoreError`, not with a `404`. There are two ways to answer it, depending on
whether its statuses should be documented.

**Quick: `From<MyError> for HttpError`.** Write the translation once, and
every handler that returns `Result<T, HttpError>` can use `?` on a
`Result<_, StoreError>`:

```rust
enum StoreError {
    Missing(u32),
    Locked,
}

impl From<StoreError> for HttpError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Missing(id) => HttpError::new(StatusCode::NOT_FOUND, format!("price {id} not found")),
            StoreError::Locked => HttpError::new(StatusCode::SERVICE_UNAVAILABLE, "the store is locked")
                .with_header(header::RETRY_AFTER, HeaderValue::from_static("5")),
        }
    }
}

async fn read_price(Path(id): Path<u32>) -> Result<Json<u32>, HttpError> {
    let price = find_price(id)?;
    Ok(Json(price))
}
```

The errors are answered, not documented, since `HttpError` documents nothing.

**Documented: the enum is the error side.** Implement `IntoResponse` and
`OperationOutput` for the enum, each delegating to `StatusError`, and return
`Result<T, MyError>`:

```rust
enum UpdateError {
    Missing,
    Stale { version: u32 },
}

impl IntoResponse for UpdateError {
    fn into_response(self) -> Response {
        match self {
            UpdateError::Missing => StatusError::<404>::new("Item not found").into_response(),
            UpdateError::Stale { version } => {
                StatusError::<409>::new(json!({"msg": "the item changed", "version": version})).into_response()
            }
        }
    }
}

impl OperationOutput for UpdateError {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        StatusError::<404>::describe(route, operation)?;
        StatusError::<409>::describe(route, operation)
    }
}

async fn update_item(Path(item_id): Path<String>) -> Result<Json<&'static str>, UpdateError> { ... }
```

`PUT /items/{item_id}` then documents `200`, `404` and `409`, both errors
with `HTTPError`. A `match` without a wildcard makes the compiler point at
`into_response` when a new variant is not answered. `describe` has no value
to match on, so keeping its list of statuses in step with `into_response` is
up to you; write the two implementations next to each other for that
reason.

Why not a trait of fastapi-rust (`impl ApiError for MyError { fn status(); fn
detail() }`) that makes every such enum a response by itself? Rust's
*orphan rule*: fastapi-rust could not write `impl<E: ApiError> IntoResponse for E`,
because `IntoResponse` belongs to `axum` and `E` could be any type. Only a
trait or a type of the crate itself can be implemented for "any type", so the
enum would still need a wrapper or its own `IntoResponse`. `From` is the
standard Rust conversion, it is what `?` already calls, and it costs no new
concept.

## Small errors: why the headers are boxed

An error travels as the `Err` side of a `Result`, and a `Result` is as large
as its larger side. On a 64-bit target a `HeaderMap` is 96 bytes and the
detail, a `serde_json::Value`, 72; held inline, the headers would make
`HttpError` about 170 bytes, every `Result<Json<T>, HttpError>` that large
even when the answer is `Ok`, and Clippy's `result_large_err` lint (from 128
bytes on) would warn in every handler of yours. So the headers live behind `Option<Box<HeaderMap>>`:
`None`, and no allocation, for the common error without headers; one
allocation when the first header is added. `HttpError` is 88 bytes and
`StatusError` 80, under 128 (a test checks it); the success path allocates nothing it did
not before.

## What changed in existing documents

Step 9 left open "a handler that returns only a `ValidationError` lists a
`200`". It is closed here, in the response mechanism: a `ValidationError`
returned by the handler now counts as a documented response, as any error
side does, so the default `200` is no longer added beside it. A handler that
returns only a `ValidationError`, or `Result<StatusCode, ValidationError>`,
documents `422` alone. A route whose `422` comes only from validating
arguments keeps the default `200`, as before.

## Lean

No critical algorithm appears in this step: answering an error is writing
three things into a response, and documenting it reuses `add_response` and
`Definitions::define`, whose checks are already modelled (C3). Nothing was
added under `proofs/`.

## Known gaps

- **Exception handlers.** FastAPI lets you replace the handler of
  `HTTPException` (`@app.exception_handler(...)`) to change the format of
  every error. fastapi-rust has no such hook; the format is the one of
  `HttpError`. A different format is a type of your own that implements
  `IntoResponse` and `OperationOutput`.
- **`HttpError` is never documented.** A status chosen at run time cannot be
  documented from the type. Use `StatusError` or an enum that documents its
  statuses.
- **Non-finite floats.** Step 9 left `Json<f64>` holding `NaN` (written as
  `null`) to this step. It is still the case: refusing such an answer is a
  change to `Json`, not to errors, and it is out of this step's scope.
- **`Status<CODE, HttpError>`** answers `CODE`, not the `HttpError`'s status,
  since `Status` overwrites the status of its value (step 9), a `5xx` answered
  on purpose included; with a `CODE` that has no body (`204`), no body is
  sent. Use `StatusError<CODE>` instead. Only a `500` the framework builds
  for its own failure, such as a `Json` value that cannot be serialized,
  keeps its status: such a response carries a private marker, and `Status`
  leaves a marked response untouched.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Failing | `raise HTTPException(...)` anywhere below the handler | `Err(...)` returned, `?` to pass it up |
| `detail` omitted | the status's reason phrase | required: `new(detail)` |
| An invalid status (`1000`) | not checked by `HTTPException` when a detail is given | cannot be built (`StatusCode`), or does not compile (`StatusError<1000>`) |
| Headers | a `dict[str, str]`, checked when answered | typed `HeaderName` and `HeaderValue`, checked when built |
| Documenting the error | by hand, `responses={404: {...}}` | `StatusError<404>` documents itself; `HttpError` documents nothing |
| Schema of a documented error | the model you give | `HTTPError`, `{"detail": {}}`, under `components.schemas` |
| `StatusError<204>` / `HTTPException(204)` | answered without a body | a registration error, since a body is documented for a status that has none; `HttpError` with `204` is answered without a body |
| Changing the format of every error | `@app.exception_handler(HTTPException)` | not provided (see "Known gaps") |

## Running it

```bash
cargo run -p fastapi-rust --example errors
curl -i http://127.0.0.1:8000/items/foo
curl -i http://127.0.0.1:8000/items/bar
curl -i http://127.0.0.1:8000/prices/2
curl -i -X PUT http://127.0.0.1:8000/items/old
curl http://127.0.0.1:8000/openapi.json
```
