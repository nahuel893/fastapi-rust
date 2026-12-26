# fastapi-rust 0.2.0: dependencies (`Depends`)

Status: approved by the user on 2026-12-26.

## Intent

A handler should ask for what it needs (a database transaction, the
authenticated user, the config) and get it ready to use, as in FastAPI. Today
every handler of an app with a database repeats that work or passes it through
`axum` by hand, outside the validation and the OpenAPI document.

The user decided (2026-12-22 and 2026-12-26):

- all five parts at once: documented parameters with merged `422`s,
  sub-dependencies, one run per request, cleanup, and overrides for tests;
- a database is the first use; the authenticated user and config come with it;
- approach A below, `#[dependency]` on an `async fn`;
- cleanup runs **before** the response is sent;
- everything else keeps parity with FastAPI, unless Rust makes it impossible.

Goals: the three uses work end to end in one example; mistakes in the wiring
are found at compile time or at startup, not by a request.

Non-goals: reading the body in a dependency; JWT, OAuth2 and the Authorize
button of Swagger UI; `use_cache=False`; dependencies declared on the app or
the route instead of an argument; pools or helpers for a given database.

It must not: slow down a route without dependencies; tie the crate to a
database library; answer a success when the commit failed.

## Approaches

- **A. `#[dependency]` on an `async fn` (chosen).** Reads like FastAPI, and
  like the `#[get]` of step 13. The macro only writes an `impl Dependency`
  that can be written by hand. Cost: a second macro, and the function's name
  also names a type.
- **B. `impl Dependency for User`, one per type.** No macro, but more code for
  each dependency, and one type can only be provided in one way.
- **C. Plain `axum` extractors.** Works today with no new code, but has no
  cache, cleanup or overrides, and each extractor documents itself by hand.

## What the user writes

`Auth` is a `Params` struct with an `authorization` header, as in
`examples/headers_cookies.rs`; `Db` is the application's own type (see
"The example").

```rust
#[dependency]
async fn db(State(pool): State<SqlitePool>, cleanup: Cleanup) -> Result<Db, HttpError> {
    let db = Db::begin(&pool).await?;
    let transaction = db.clone();
    cleanup.add(move |outcome| async move {
        match outcome {
            Outcome::Success => transaction.commit().await,
            Outcome::Failure => transaction.rollback().await,
        }
    });
    Ok(db)
}

#[dependency]
async fn current_user(
    Header(auth): Header<Auth>,
    Depends(db): Depends<db>,
) -> Result<User, StatusError<401>> { /* look the token up */ }

#[post("/notes")]
async fn create_note(
    Depends(user): Depends<current_user>,
    Depends(db): Depends<db>,
    State(config): State<Config>,
    Json(note): Json<NewNote>,
) -> Result<Json<Note>, HttpError> { /* insert */ }

let app = FastApi::new().state(config).state(pool).add_route::<create_note>();

// In a test: no pool, no header.
let app = app.override_dependency::<current_user, _>(|| async {
    Ok::<_, HttpError>(User::named("ada"))
});
```

## Public API

- **`trait Dependency: 'static`**, with `type Value: Clone + Send + 'static`,
  a `describe` (as `OperationInput`) and a `resolve` that reads the request's
  parts. Implemented by the macro or by hand.
- **`trait DependencyFn<T>`**: an async function or closure of up to 16
  arguments that returns `Result<V, E>`. Every argument is
  `FromRequestParts<()> + OperationInput`, so `Json` does not compile there.
  `E: IntoResponse + OperationOutput`. The macro's impl and the overrides both
  go through it, as handlers go through `Endpoint`.
- **`#[dependency]`**: no arguments. It keeps the function and adds a type
  with its name, visibility, `cfg` and `deprecated` attributes, and the
  `impl`. It refuses what `#[get]` refuses on a function, with messages that
  say "dependency". A return type other than a `Result` is a compile error
  that says to wrap it in `Ok`.
- **`struct Depends<D: Dependency>(pub D::Value)`**: an argument of handlers
  and dependencies, in any position a non-body argument can take.
- **`struct State<T>(pub T)`** and **`FastApi::state(value)`**, with
  `T: Clone + Send + Sync + 'static`: one value per type, usable in handlers
  and dependencies. A second value of the same type replaces the first. Large
  values go in an `Arc`.
- **`Cleanup`**, an argument, with `add(f)`, where `f` is an async
  `FnOnce(Outcome) -> Result<(), E>` and `E: IntoResponse`,
  answered as a `500` when its status is not a `4xx` or `5xx`; and
  **`enum Outcome { Success, Failure }`**.
- **`FastApi::override_dependency::<D, _>(f)`**, where `f` is a `DependencyFn`
  whose value is `D::Value`. The last override of `D` wins.

`state`, `override_dependency` and the routes can be called in any order: they
take effect in `into_router`.

## Behaviour

### Resolution

As in FastAPI, the dependencies of a function are resolved first, in order and
depth first, and then its other arguments are read, in order, the body last. A
function without dependencies is read as today.

- **A dependency with a rejected argument does not run.** Its validation
  errors join the handler's, in the order they are read, in one `422`. The rest is
  still read, dependencies included.
- **Any other rejection ends the request there**: an error a dependency
  returns, or a `401` from an extractor. It wins over the validation errors
  kept so far. FastAPI does the same.
- **Two readers of one invalid parameter report it twice**, as FastAPI does.
  A shared dependency whose arguments are rejected is read again by its second
  user, so its errors repeat too, as in FastAPI.
- **One run per request.** The first success is kept and later uses get a
  clone, through any path of dependencies. The key is the dependency, not the
  type of its value: two dependencies that return `Db` run once each.
- **An error a dependency returns always ends the request**, even a
  `ValidationError`; only rejected arguments are merged. The docs of
  `Endpoint` gain this exception. So a dependency's function never runs twice.
- **Cycles do not compile**: the compiler refuses the infinite future. That
  holds only while `resolve` is not boxed, so it must not be on that path. A
  cycle made by an override, one that asks for the dependency it replaces
  included, is a startup error (see "Wiring errors").

### Cleanup

Cleanups run once the handler's response is built, before any of it is sent.

- **Order:** the last added runs first, one at a time, each exactly once. The
  values the framework kept for the request are dropped before.
- **Outcome:** as in FastAPI, `Failure` when an error was *raised* and
  `Success` otherwise. Raising is: the handler or a dependency returned `Err`,
  whatever the status; an argument was rejected (`401`, `422`); the handler
  panicked. A handler that returns `Ok` with a `404` response is a `Success`:
  that is how to answer an error and still commit. A client that leaves before
  the response is ready is a `Failure` too.
- **A cleanup that fails** (an error, or a panic, which is a `500`) turns the
  outcome of the remaining ones into `Failure`. If the outcome was a success,
  the client gets the first cleanup error instead of the response; if it was
  already a failure, that error stays. FastAPI sends the `200` first and loses this error.
- **A client that leaves** does not stop them: cleanups run on a task of their
  own, so a commit that has started also finishes. At shutdown of the runtime
  they may not run: a resource should also release itself when dropped, as a
  `sqlx` transaction does.
- **An error no client can receive** is dropped: one after the client left, on
  top of an error response, or after another cleanup error. The crate has no
  log; a cleanup that must report it does so itself. The guide says so.
- **A cleanup added late**, from a task or a stream that kept the `Cleanup`
  after the response was built, runs at once on its own task with `Failure`.
- **Streamed bodies** are produced after the cleanups, so they cannot use what
  a cleanup closes. The guide says so.

### OpenAPI

- The parameters of a dependency are listed in every route that uses it, at
  the position of its first use, and its typed errors (`StatusError<401>`) are
  documented there. A dependency is described once per route.
- The same parameter read by a dependency and by another reader is listed once
  if both describe it identically. If they differ, the route is a startup
  error that names the parameter. (FastAPI documents one of them silently.)
  Twice among the handler's own arguments is still the error of today.
- `Path` keeps its rule: it takes every parameter of the template. A
  dependency and the handler may both use it, with the same schemas.
- An override never changes the document.

The differences from FastAPI that stay: when a cleanup runs and what its
failure answers (the user's decision); a dependency returns a `Result`;
invalid JSON is found when the body is read, after the dependencies, so a
missing token wins over it; two different descriptions of one parameter are an
error; the order of the parameters in the document.

### Wiring errors

`into_router` reports, with the other route errors, one
`RouteError::MissingState { method, path, type_name }` for each route and type
of state it needs and does not have. An overridden dependency does not need
its state, nor that of its dependencies unless something else uses them; its
replacement does. So a test that overrides `db` needs no pool.

An override that closes a cycle is one `RouteError::DependencyCycle
{ method, path, dependencies }` for each route that reaches it, with the names
in order. Without it, the first request would overflow the stack.

`Endpoint::call` used outside a `FastApi` has no state: these arguments answer
`500`, as `Path` does without a router.

## Internals

- `Depends`, `State` and `Cleanup` find the request's context in its
  extensions. Only routes whose description uses one of them create it; the
  others keep today's code path.
- The app's part of the context (state, overrides) is filled in by
  `into_router`, since routes may be added before it.
- The state check walks, for each route, the graph of its dependencies with
  the overrides applied.
- The rest is the builder's: module names, data structures, how a panic of a
  cleanup is caught.

New variants in public error enums make this **0.2.0**.

## The example

`examples/database/`: notes with `sqlx` and in-memory SQLite, with a
transaction per request, a user looked up by token and a config. `Db` wraps
`Arc<Mutex<Option<Transaction>>>`, because the handler and the cleanup share
it and a commit consumes it. It is a crate of its own, outside the workspace:
`sqlx` 0.9 needs Rust 1.94 and the library keeps 1.85. CI builds and tests it.

## Proofs and tests

Lean, in `proofs/`, each with a property test on the Rust code:

- **C11, resolution:** each dependency runs at most once and after the ones it
  uses; the errors are those of reading in order.
- **C12, cleanup:** each cleanup added before the response is built runs exactly once, in reverse order;
  the answer is a success only if every cleanup succeeded.

Tests: every rule above has one, including a client that disconnects during
the handler and during a cleanup, a panic, and overrides without state;
compile-fail cases for the macro. The behaviour that matches FastAPI is
compared against FastAPI itself.

Done when: the four gates and `lake build` pass; the 599 conformance cases do
not change; the existing benchmark shows no loss on routes without
dependencies; `docs/guide/16-dependencies.md`, the README and the landing page
describe it; an adversarial review finds nothing open.
