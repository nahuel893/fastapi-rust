# Step 1: the app and its routes

This step adds the `FastApi` type. You register a handler for an HTTP method
and a path, and the app answers requests with it.

## The same app in FastAPI and in fastapi-rust

```python
app = FastAPI()

@app.get("/")
async def root():
    return {"message": "Hello World"}
```

```rust
async fn root() -> Json<Value> {
    Json(json!({"message": "Hello World"}))
}

FastApi::new().get("/", root).serve("127.0.0.1:8000").await
```

Two differences are visible already:

- **No decorator yet.** `app.get("/", root)` is a normal method call. The
  decorator form `#[get("/")]` arrives in step 13, as a macro that generates
  this call; see [Step 13](13-route-macros.md).
- **The return type is explicit.** Python returns a `dict` and FastAPI turns it
  into JSON at run time. In Rust the function says `Json<Value>`, and the
  conversion is chosen at compile time.

## What happens when a request arrives

fastapi-rust does not parse HTTP or match paths itself. It owns an `axum::Router`
and forwards each registration to it, once fastapi-rust's own checks have accepted
the route (since step 2; a rejected route never reaches `axum`).

1. `hyper` reads the bytes from the socket and parses them into a request.
2. `axum`'s router looks up the path. It stores all paths in a *radix tree*
   (a tree where routes that share a prefix share a branch), so the lookup
   cost depends on the length of the path, not on how many routes exist.
3. The path gives a *method router*: one slot per HTTP method. `axum` picks
   the slot for the request's method. A `HEAD` request with no slot of its own
   uses the `GET` slot.
4. The handler in that slot runs and its return value becomes the response.
   For `HEAD`, the body is dropped before sending.

Steps 2 and 3 explain two responses you get for free:

| Situation | Response | Why |
|-----------|----------|-----|
| No route has this path | 404 with the body `{"detail":"Not Found"}` | The tree lookup found nothing |
| The path exists, the method does not | 405 with an `Allow` header and the body `{"detail":"Method Not Allowed"}` | The path matched, but its slot for this method is empty; `Allow` lists the methods that would work (`GET,HEAD` for a `get` route) |

Both bodies are the ones FastAPI sends, so a client reads every error of an app,
these two included, in one `{"detail": ...}` format.

## What "a handler" means to the compiler

`get` is declared like this:

```rust
pub fn get<H, T>(self, path: &str, handler: H) -> Self
where
    H: Handler<T, ()>,
    T: 'static,
```

`Handler` is a *trait*: a set of capabilities a type promises to have. `axum`
implements it for every async function whose parameters can be built from a
request and whose return value can be turned into a response. So "is this
function a valid handler?" is answered by the compiler, before the program
runs. In FastAPI the equivalent mistake shows up when the app starts, or when
the route is first called.

`T` stands for the function's parameter types. It only exists so that
functions with different parameter lists can all implement the same trait.

This trait is the hook the rest of the roadmap builds on: from step 4,
fastapi-rust's own parameter types will both extract a value from the request and
describe themselves for the OpenAPI document.

## The builder style

Each route method takes the app by value and returns it, so calls chain:

```rust
FastApi::new()
    .get("/items", list_items)
    .post("/items", create_item)
```

Registering `get` and `post` on the same path adds two slots to the same
method router; the second call does not replace the first.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust today |
|------|---------|---------------|
| `/items/` requested, `/items` registered | Redirects (307) to `/items` | the same, since [step 15](15-v1-gaps.md) |
| `HEAD` on a `get` route | 405 | 200 without body, as HTTP recommends |
| Same method and path registered twice | The first one wins silently | `RouteError::DuplicateRoute` |
| Path without a leading `/` | Fails when the app is built | `RouteError::InvalidPath` (`MissingLeadingSlash`) |
| `/items/{id}` and `/items/{item_id}` on different methods | Allowed | `RouteError::ConflictingParamNames` |
| Two parameters in one segment: `/items/{a}-{b}` | Allowed | `RouteError::InvalidPath` (`MixedSegment`) |
| A segment starting with `:` or `*`, without braces | Allowed | `RouteError::InvalidPath` (`ReservedPrefix`); with braces, as in `/:{a}`, the brace error comes first (`MixedSegment`), following the order of errors described in [step 2](02-openapi.md#path-templates) |
| Converter: `/files/{file_path:path}` | Matches the rest of the path | `RouteError::InvalidPath` (`InvalidParamName`) |
| `?` or `#` inside a route path | Accepted, never matches | `RouteError::InvalidPath` (`ForbiddenChar`) |
| `%`, a space or non-ASCII text in a route path | Matches the percent-decoded request path | `RouteError::InvalidPath` (`ForbiddenChar`) |
| A user route at `/openapi.json` | Never reached: the document's route comes first | `RouteError::ReservedPath` |
| More than 25 parameters in one path | Allowed | `RouteError::InvalidPath` (`TooManyParams`) |

In step 1 the cases from "registered twice" down to "`?` or `#`", and a path
with more than 25 parameters, either made `axum` panic or registered a route
that could never match. Step 2 put fastapi-rust's own path template parser and
route registry in front of `axum` (the first two algorithms with Lean models
and proofs), so each of them is now a typed error.
The route methods record these errors and keep chaining; `into_router` and
`serve` report all of them at once. See [step 2](02-openapi.md).

## Testing without a network

The routing tests never open a socket. `into_router()` returns the `axum`
router (or the route errors, since step 2), and a router is a function from
request to response, so a test builds a request, calls the router once and
inspects the response. This is the same
idea as FastAPI's `TestClient`, and it keeps the tests fast and free of port
clashes.

Only the three tests of `serve` use the network, because binding and
listening are exactly what `serve` adds: one checks the error when the port is
taken, one sends a real request over TCP, and one (added in step 2) checks
that invalid routes are reported before anything is bound, by passing an
address that is already taken.
