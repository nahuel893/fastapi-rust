# Step 17: routers, route options and enums

An app with forty routes should not repeat `/v1/users`, a tag and a guard
forty times. FastAPI's answer is `APIRouter`. Version 0.3.0 brings it to
fastapi-rust, with the options of the decorators and enums as types.

```rust
/// Lists the users.
///
/// The newest first.
#[get("", tags = ["public"])]
async fn list_users() -> Json<Vec<User>> { /* ... */ }

#[delete("/{id}", summary = "Remove a user", dependencies = [admin])]
async fn delete_user(Path(id): Path<i64>) -> NoContent { /* ... */ }

fn users() -> ApiRouter {
    ApiRouter::new()
        .prefix("/users")
        .tag("users")
        .depends::<current_user>()
        .add_route::<list_users>()
        .add_route::<delete_user>()
}

FastApi::new()
    .depends::<request_id>()
    .include_router(ApiRouter::new().prefix("/v1").include_router(users()))
```

`examples/routers.rs` is a complete app.

## Routers

A router is a value: a function builds it, in its own module, and the app
includes it. What it sets applies to every route in it, those added before the
call included, and to the routers in it.

- **`prefix`** goes before the path of each route. It starts with `/`, does not
  end with it, and may have parameters: `/orgs/{org}`. A route may have the
  path `""`, which is the prefix itself. `""` and `"/"` are two routes.
- **`tag`** groups the routes in `/docs`. The tags of the outer router come
  first and those of the route last. Repeated ones are kept, as in FastAPI.
- **`depends`** runs a dependency before each handler. Its value is dropped: a
  handler that needs it asks for it with `Depends`, and it does not run twice.
- **`deprecated`** marks every route, and **`include_in_schema(false)`** leaves
  them out of the document. A route in the router cannot undo either.

FastAPI's `include_router(users, prefix="/v1", tags=["v1"])` is
`ApiRouter::new().prefix("/v1").tag("v1").include_router(users())`. To include
the same routes twice, call the function twice.

### Dependencies

They run from the outside in: those of the app, of each router, of the route,
and then the handler's own. The rules are those of [step 16](16-dependencies.md):

- arguments that cannot be read are collected in one `422`, with those of the
  handler, which then does not run;
- any other error ends the request at once, so a `401` hides the `422`;
- they do not run when there is no route: not for a `404`, a `405`, the `307`
  of a trailing slash, `/docs` or `/openapi.json`. The same as FastAPI.

Their parameters and errors are documented in every route they guard.

### `NamedPath`

`Path<T>` reads every parameter of the route, in order. A dependency of a
router on `/orgs/{org}` cannot use it, because `/orgs/{org}/users/{id}` has two.
`NamedPath<T>` reads by name, and `T` is a group of fields as for `Query`:

```rust
#[dependency]
async fn member(NamedPath(org): NamedPath<Org>) -> Result<(), HttpError> { /* ... */ }
```

A name the route does not have is an error when the app is built, and so is an
optional or repeated field, or one with a default.

## Options of a route

After the path, in any order: `tags`, `summary`, `description`, `operation_id`,
`deprecated`, `include_in_schema` and `dependencies`. An unknown one is a
compile error that lists them. There is no `status_code` or `response_model`:
the return type says both (`Created<Json<Item>>`).

What is not given comes from the function, as in FastAPI:

| Field | From |
|---|---|
| `summary` | the name: `list_users` is "List Users" |
| `description` | **the doc comment** |
| `operationId` | the name, the whole path and the method: `list_users_v1_users_get` |

**The doc comments of declared handlers are public**, since they are in
`/openapi.json`. Before 0.3.0 they were not. To publish another text, give a
`description`.

An `operation_id` that another route has too is an error when the app is built.
Two derived ones can coincide, for one function on `/a-b` and on `/a_b`. Both
are published, as FastAPI does; a generated client then needs an
`operation_id` in one of them.

A route added with `.get(path, handler)` has none of these fields, because a
closure has no name. `ApiRouter::route` takes a `RouteOptions` for those.

## Enums

```rust
#[derive(Clone, Serialize, Deserialize, Schema)]
#[serde(rename_all = "lowercase")]
enum Color { Red, Green }
```

The document has it once, as `{"type": "string", "enum": ["red", "green"]}`, and
the enum can be used in a body, the path, the query, headers and cookies, with
`Option` and `Vec` too. Any other value is FastAPI's error:

```json
{"type": "enum", "loc": ["query", "color"], "msg": "Input should be 'red' or 'green'",
 "input": "blue", "ctx": {"expected": "'red' or 'green'"}}
```

The derive also writes `FromParam`, and the conversion to `serde_json::Value`
that `Field::default` needs. If an enum of yours has either by hand, remove it.

`rename` and `rename_all` are read. Any other `serde` attribute is a compile
error, and so is a variant with data.

## The proofs (critical algorithms C13 and C14)

`proofs/FastapiRustProofs/Routers.lean`:

| Theorem | What it says |
|---------|--------------|
| `join_parse` | A valid prefix and a valid path give the segments of both, in order; they are refused only for a repeated name or too many parameters |
| `flatten_eq` | Every route comes out once, in order, with the prefixes, tags and dependencies of exactly the routers around it, from the outside in; a refused prefix comes out once, and none of its routes |

`BodyErrors.lean` gains `oneOf_nil_iff`: an enum accepts exactly the texts it
lists. The property tests are in `crates/fastapi-rust/src/router.rs` and
`body_errors.rs`.

## Compared with FastAPI

`benchmarks/conformance/routers.py` has the same app in both, with nested
routers, a dependency at every level and enums in every place. It sends 28
requests to each and compares the status, the body and the log of what ran, and
then the documented fields of the 9 routes and the enum. All 38 are equal.

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Two routes with one given `operation_id` | a warning in the log | an error of `into_router` |
| `{"red": null}` for an enum, in a body | `422` | read as `"red"`, because `serde` does |
| Rust's `#[deprecated]` on a handler | | warns whoever calls it, and does not mark the route |
| `responses`, `response_class`, `callbacks`, `generate_unique_id_function` | yes | not yet |

## Running it

```bash
cargo test -p fastapi-axum --test routers --test router_dependencies \
  --test named_path --test enums
cd benchmarks && cargo build --release --bin routers
fastapi/.venv/bin/python conformance/routers.py
```
