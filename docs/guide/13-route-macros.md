# Step 13: route attributes, the decorators

Since step 1 a route has been a method call: `app.get("/items/{id}", read_item)`.
This step adds the FastAPI way of writing it, the path on the handler itself:

```rust
use fastapi_rust::{FastApi, Path, get, post};

#[get("/items/{id}")]
async fn read_item(Path(id): Path<u32>) -> String {
    format!("item {id}")
}

#[post("/items")]
async fn create_item() -> &'static str {
    "created"
}

let app = FastApi::new()
    .add_route::<read_item>()
    .add_route::<create_item>();
```

There is one attribute per method the app has: `get`, `post`, `put`, `patch`
and `delete`. The design chose to build the engine first, as traits and
method calls, and to add the macros last, so that they "only generate calls
into that engine": `#[get("/items/{id}")]` on `read_item` ends in a call to
`ApiRouter::route`, which anyone can write by hand. The route answers exactly
as `app.get("/items/{id}", read_item)` does. Since 0.3.0 it documents more: a
summary, an operation id and a description, which `app.get` cannot know
([step 17](17-routers.md#options-of-a-route)). A test
(`a_declared_route_publishes_the_document_of_the_hand_written_route` in
`tests/macros.rs`) builds one app each way and compares the rest of the two
`/openapi.json` documents, and another compares their answers, `200`s and
`422`s.

## What `@app.get` does in FastAPI

A Python decorator is a function that receives the function below it and
returns what the name will be bound to:

```python
@app.get("/items/{item_id}")
async def read_item(item_id: int):
    return {"item_id": item_id}
```

is

```python
async def read_item(item_id: int):
    return {"item_id": item_id}

read_item = app.get("/items/{item_id}")(read_item)
```

`app.get(path)` returns a decorator that registers the function on the app,
right there, and returns the function unchanged. So the decorator does two
things at once: it says where the route is, and it registers it on one
particular `app`, which must exist before the function is defined.

## What an attribute macro is

An *attribute macro* is the kind of procedural macro written as
`#[name(...)]` on an item. Like the derive of step 7 it runs inside the
compiler, but it receives two token streams, the attribute's arguments
(`"/items/{id}"`) and the item it sits on (the whole function), and its
output *replaces* the item. A derive can only add code next to a type; an
attribute can rewrite the item, drop it, or add code around it.

Rust has nothing like Python's run-time binding: a macro cannot reach an
`app` value, because no value exists while the program is compiled. So the
attribute cannot register the route. It can only describe it, as code, and
let the program register it later. That is what this one does.

## What it expands to

The attribute writes the function back untouched, and adds two items:

```rust
async fn read_item(Path(id): Path<u32>) -> String {
    format!("item {id}")
}

#[doc = "The route `GET /items/{id}`, handled by `read_item`: register it with `FastApi::add_route::<read_item>()`."]
#[allow(non_camel_case_types)]
struct read_item {}

impl ::fastapi_rust::Route for read_item {
    fn register(router: ::fastapi_rust::ApiRouter) -> ::fastapi_rust::ApiRouter {
        ::fastapi_rust::ApiRouter::route(
            router,
            ::fastapi_rust::Method::Get,
            "/items/{id}",
            ::fastapi_rust::RouteOptions::named("read_item"),
            read_item,
        )
    }
}
```

and `ApiRouter::add_route`, which `FastApi::add_route` calls, is one line:

```rust
pub fn add_route<R: Route>(self) -> Self {
    R::register(self)
}
```

A function and a type can share the name `read_item` because Rust keeps
names in separate *namespaces*: functions, constants and local variables
live in the value namespace, types and traits in the type namespace. In
`add_route::<read_item>()` the name is in a type position, so it means the
struct; in `read_item(Path(3))` or `app.get(path, read_item)` it is in a
value position, so it means the function. A unit struct (`struct read_item;`)
would not work: it defines a constant of the same name too, in the value
namespace, and clashes with the function. An empty braced struct
(`struct read_item {}`) does not. Rocket's route attributes use the same
trick.

What this buys:

- **The function stays a function.** It can be called directly in a unit
  test, `read_item(Path(3)).await`, and registered by hand,
  `app.get("/items/{id}", read_item)`.
- **No second registration path.** `register` calls a method a user can call.
  Everything the app checks when a route is registered (a duplicate route, a
  reserved path, a `Path<T>` that does not match the template, schemas that
  clash) is checked the same way and reported by `into_router`.
- **Zero cost.** The struct has no fields and is never built: `add_route`
  takes it as a type parameter only.
- **Forgetting a route warns.** A handler that is declared but never
  registered nor called gets the compiler's usual `function is never used`
  warning.

The struct takes the function's visibility and its `cfg` attributes, so a
handler in a module is registered as `add_route::<handlers::read_item>()`, and a
handler compiled out takes its route with it. It takes the function's
`#[deprecated]` attribute too, so `add_route::<old>()` warns exactly as
`app.get(path, old)` does; the generated `impl Route` carries
`#[allow(deprecated)]`, so declaring a deprecated handler warns about
nothing. The parameter `router` of `register` is hygienic
(`Span::mixed_site()`), so a handler named `router` is still the one
registered. A raw identifier keeps its `r#` in the generated documentation,
so the snippet it shows, `add_route::<r#type>()`, compiles.

Why not `.add_route(read_item)`, the function itself? Its type is a *fn item
type*, a type of its own for each function, which the compiler never lets
code name. An `impl Route for <the type of read_item>` cannot be written, so
nothing can attach the path to the function's type. The companion type is
the nameable stand-in.

## What it checks at compile time

The macro reads tokens, so it checks what tokens can tell, and each error
points at its cause:

| Mistake | Error, at |
|---------|-----------|
| `#[get]` | `` `#[get]` needs the route path, as in `#[get("/items/{id}")]` ``, the attribute |
| `#[get(PATH)]`, `#[get(42)]` | `the route path must be a string literal, ...`, the argument |
| `#[get("/a", "/b")]` | ``expected an option, as in `tags = ["items"]`: the options are ...``, the second argument |
| `#[get("/a", nope = 1)]` | ``unknown option `nope`: the options are ...``, the name |
| `#[get("/items/{id")]` | `` invalid route path: unbalanced or misplaced brace in segment `{id` ``, the literal |
| `fn` without `async` | `` a route handler must be an `async fn`: write `async fn root(..)` ``, the `fn` |
| `const`, `unsafe`, `extern "C"` | what to remove, the keyword |
| a method taking `self` | `` a route handler is a free function, not a method: move it out of the `impl` block ... ``, the receiver |
| `async fn page<T>()` | `` a route handler cannot be generic ... as in `app.get(path, page::<u32>)` ``, the parameters |
| `async fn page(q: impl Trait)` | `` a route handler cannot be generic ... give this argument a concrete type instead of `impl Trait` ``, the `impl` type |

A `where` clause without generic parameters (`async fn page() -> String
where String: Clone`) leaves one concrete function, so it is accepted, and
the route is the one `app.get(path, page)` registers.

For instance:

```text
error: invalid route path: unbalanced or misplaced brace in segment `{id`
 --> src/main.rs:9:7
  |
9 | #[get("/items/{id")]
  |       ^^^^^^^^^^^^
```

The path is checked by the grammar the app applies when the route is
registered (step 2, critical algorithm C1): the macro crate has an identical
copy of `crates/fastapi-rust/src/path_template.rs`, and a test fails while the
two differ. It cannot simply call `fastapi_rust::PathTemplate::parse`:
`fastapi-rust` depends on `fastapi-rust-macros` (to re-export the macros),
so the macro crate cannot depend back on it, and a proc-macro crate can
only export macros, so the parser cannot move there either. Until version
0.2.0 it compiled the other crate's file with `#[path]`, which `cargo package`
cannot pack. Identical files keep one grammar, the one the Lean model of C1 follows; a unit test
runs a table of valid and invalid templates through the macro and checks
that each error is the one `PathTemplate::parse` reports.

A rejected route still expands to the function, after the errors, so the
uses of the function do not fail too and only the real mistake is shown.

The rest needs types, which a macro cannot see, and is left to the
compiler and the app. A handler whose arguments are not extractors gets the
usual `` is not a fastapi-rust handler `` error, at the function's name; a
path parameter missing from the handler is reported by `into_router`, as for
a hand-registered route.

## How it is built

`crates/fastapi-rust-macros/src/route.rs`, in the shape of the derive: two
plain functions over `proc_macro2` tokens. `parse` reads the argument and
the function and reports every problem at once, combined into one
`syn::Error` in source order; `Route::to_tokens` writes the expansion
above. The unit tests in `route/tests.rs` call them on source text and check
the expansion, each error's message, and the text it points at. Reading a
whole function needs `syn`'s `full` feature, which the derive did not.

## Limits

- **Generic handlers** are rejected: a route needs one concrete function.
  Register an instance by hand, `app.get(path, page::<Item>)`. An
  `impl Trait` argument makes the function generic too, and an instance of
  it cannot be named (`impl Trait` takes no turbofish): give the argument a
  concrete type.
- **Closures** cannot carry attributes; register them by hand.
- **Associated functions** (`impl Items { #[get("/")] async fn list() }`):
  the attribute cannot see that it is inside an `impl` block, and the
  compiler rejects the struct and impl it generates there
  (`struct is not supported in traits or impls`). Use a free function.
- **A type named like the handler** in the same module clashes with the
  generated one. Handler names are `snake_case` and type names
  `CamelCase`, so this does not happen by accident.
- **Options.** Since 0.3.0 the attribute also takes `tags`, `summary` and
  others, and publishes the doc comment: see [step 17](17-routers.md). The
  status code and the model are the return type's (step 9).

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|--------------|
| When the route is registered | when the decorator runs, on the `app` it names | when `add_route::<handler>()` is called, on any app |
| One handler on several apps | decorate it again, or call `app.add_api_route` | `add_route::<handler>()` on each |
| Decorator options | many | [the ones of step 17](17-routers.md#options-of-a-route); `status_code` and `response_model` are the return type |
| An invalid path | an error when the app starts | a compile error |

## Running it

```bash
cargo run -p fastapi-axum --example macros
curl http://127.0.0.1:8000/items/3
cargo test -p fastapi-axum --test macros
cargo test -p fastapi-axum-macros
```
