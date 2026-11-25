# Step 1: the app and its routes

This step adds the `RastApi` type. You register a handler for an HTTP method
and a path, and the app answers requests with it.

## The same app in FastAPI and in RastApi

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

RastApi::new().get("/", root).serve("127.0.0.1:8000").await
```

Two differences are visible already:

- **No decorator yet.** `app.get("/", root)` is a normal method call. The
  decorator form `#[get("/")]` arrives in step 13, as a macro that generates
  this call.
- **The return type is explicit.** Python returns a `dict` and FastAPI turns it
  into JSON at run time. In Rust the function says `Json<Value>`, and the
  conversion is chosen at compile time.

## What happens when a request arrives

RastApi does not parse HTTP or match paths itself. It owns an `axum::Router`
and forwards every registration to it.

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
| No route has this path | 404 | The tree lookup found nothing |
| The path exists, the method does not | 405 with an `Allow` header | The path matched, but its slot for this method is empty; `Allow` lists the methods that would work (`GET,HEAD` for a `get` route) |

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
RastApi's own parameter types will both extract a value from the request and
describe themselves for the OpenAPI document.

## The builder style

Each route method takes the app by value and returns it, so calls chain:

```rust
RastApi::new()
    .get("/items", list_items)
    .post("/items", create_item)
```

Registering `get` and `post` on the same path adds two slots to the same
method router; the second call does not replace the first.

## Known differences from FastAPI

| Case | FastAPI | RastApi today |
|------|---------|---------------|
| `/items/` requested, `/items` registered | Redirects (307) to `/items` | 404 |
| `HEAD` on a `get` route | 405 | 200 without body, as HTTP recommends |
| Same method and path registered twice | The first one wins silently | Panics when the app is built |
| Path without a leading `/` | Fails when the app is built | Panics when the app is built |
| `/items/{id}` and `/items/{item_id}` on different methods | Allowed | Panics when the app is built |
| Two parameters in one segment: `/items/{a}-{b}` | Allowed | Panics when the app is built |
| A segment starting with `:` or `*` | Allowed | Panics when the app is built |
| Converter: `/files/{file_path:path}` | Matches the rest of the path | Accepted, but matches one segment only |
| `?` or `#` inside a route path | Accepted, never matches | Accepted, never matches |

The panics happen at startup, never while serving a request, and they come
from `axum`, which RastApi does not check before forwarding. Step 2 puts
RastApi's own path template parser and route registry in front of it (the
first two algorithms proven in Lean), so that every case in this table is
either supported or rejected with a typed error that says what is wrong.

## Testing without a network

The routing tests never open a socket. `into_router()` returns the `axum`
router, and a router is a function from request to response, so a test builds
a request, calls the router once and inspects the response. This is the same
idea as FastAPI's `TestClient`, and it keeps the tests fast and free of port
clashes.

Only the two tests of `serve` use the network, because binding and listening
are exactly what `serve` adds: one checks the error when the port is taken,
the other sends a real request over TCP.
