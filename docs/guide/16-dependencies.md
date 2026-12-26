# Step 16: dependencies

A handler often needs something that is not in the request as such: a
database transaction, the user behind a token, the config. FastAPI's answer is
`Depends`: the handler names a function, and gets what the function returns.
Version 0.2.0 brings it to fastapi-rust.

```rust
#[dependency]
async fn db(State(pool): State<SqlitePool>, cleanup: Cleanup) -> Result<Db, HttpError> {
    // Open a transaction, and say how to close it.
}

#[dependency]
async fn current_user(
    Header(token): Header<Token>,
    Depends(db): Depends<db>,
) -> Result<User, StatusError<401>> {
    // Look the token up.
}

#[post("/notes")]
async fn create_note(
    Depends(user): Depends<current_user>,
    Depends(db): Depends<db>,
    State(config): State<Config>,
    Json(note): Json<NewNote>,
) -> Result<Json<Note>, HttpError> {
    // Insert the note.
}

FastApi::new().state(config).state(pool).add_route::<create_note>()
```

`examples/database/` is this app, complete, with SQLite and its tests. It is a
crate of its own because `sqlx` needs Rust 1.94:

```bash
cd examples/database && cargo run
```

## What it does

- **Arguments.** A dependency takes what a handler takes, except the body.
  Its parameters and its typed errors are in the document of every route that
  uses it, and its validation errors join the handler's in one `422`.
- **Sub-dependencies.** A dependency can ask for others.
- **One run per request.** `create_note` and `current_user` both ask for `db`
  and share one transaction. Each gets a clone of the value, so a value that
  must be shared goes behind an `Arc`.
- **State.** `FastApi::state(value)` shares one value per type with every
  request; `State<T>` reads a clone. A route that needs a `State` nobody
  added is an error of `into_router`, not of a request.
- **Cleanup.** `Cleanup::add` takes what to run when the handler is done.
- **Overrides.** `override_dependency` replaces a dependency in a test:

```rust
let app = app.override_dependency::<current_user, _>(|| async {
    Ok::<_, HttpError>(User { id: 1 })
});
```

A replaced dependency needs neither its state nor its own dependencies, so
that test needs no pool if nothing else asks for one.

## From a function to a type

`Depends<db>` needs a type, and `db` is a function. In Python that is no
problem: a function is a value and `Depends(db)` takes it. In Rust every
function does have a type of its own, but one that cannot be written.

`#[dependency]` solves it as `#[get]` does: next to the function it writes a
type with the same name, which Rust allows because functions and types live in
different namespaces. The type implements the trait `Dependency`, in a few
lines that can also be written by hand.

It has to return a `Result`, even when it cannot fail: `Ok::<_, HttpError>(…)`.
Python needs nothing because an exception is not part of a signature.

## The order

1. The dependencies of the handler, in the order of its arguments. Each one
   resolves its own dependencies first.
2. The other arguments, in order, the body last.
3. The handler.
4. The cleanups, the last added first.
5. The answer is sent.

A dependency whose arguments were rejected does not run; the rest is still
read, to report every error at once. A dependency that returns an error ends
the request there, and its error is the answer.

## Success or failure

A cleanup receives an `Outcome`. It is `Failure` when an error was *raised*:
the handler or a dependency returned `Err`, whatever its status, an argument
was rejected, the handler panicked, or the client left before the answer was
ready. Otherwise it is `Success`.

So a handler that returns a `404` response inside `Ok` still commits. That is
FastAPI's rule too: `return JSONResponse(…, 404)` commits and
`raise HTTPException(404)` rolls back. `Undocumented<T>` hides which one it
was, so any `4xx` or `5xx` from it is a failure.

**The cleanups run before the answer is sent.** FastAPI sends it first, so when
the commit fails the client was already told `200`. Here the client gets the
cleanup's error instead. A panic in a cleanup is a `500`, and so is an error
whose own status is not a `4xx` or a `5xx`: `axum` answers `200` to a `String`.

After a cleanup fails, the ones left get `Failure`. An error that no client can
receive is dropped: one after another cleanup's, on top of an error answer, or
once the client left. The crate has no log, so a cleanup that must report it
does so itself.

A client that leaves does not stop a cleanup: they run on a task of their own.
When the runtime shuts down they may not run, so a resource should also release
itself when it is dropped, as a `sqlx` transaction does.

**Streamed bodies** are produced after the cleanups. A stream cannot use the
transaction of the request; open what it needs inside the stream.

A cleanup added by another cleanup, or by a task that outlives the handler, runs
at once with `Failure`.

## Mistakes the compiler or the start finds

| Mistake | Found |
|---------|-------|
| Reading the body in a dependency | at compile time |
| A dependency that needs itself | at compile time, or by `into_router` when an override does it |
| `State<T>` without `state(value)` | by `into_router` |
| A `pub` dependency that gives a private type (`E0446`) | at compile time |
| Two readers that describe one parameter differently | by `into_router` |

One mistake nobody finds: a dependency that returns `Err(String)`. As in a
handler, `axum` answers it with `200`, so a refused user would see a success.
Return an `HttpError` or a `StatusError`.

A chain of about 20 dependencies, each asking for the next, does not compile
with the default limits (`E0275`); 12 do.

## A trap with `sqlx`

A function that keeps a `tokio::sync::MappedMutexGuard<Transaction<'static, _>>`
across an `.await` is refused with "implementation of `Send` is not general
enough". It is a limit of the compiler, and a plain `axum` handler has it too.
Keep the guard inside a struct of your own, as `Locked` in the example does.

## The cost

Only a route that uses `Depends`, `State` or `Cleanup` pays for the context of
the request. The others run the code they ran before.

## The proofs (critical algorithms C11 and C12)

`proofs/FastapiRustProofs/Dependencies.lean` models how they are resolved:

| Theorem | What it says |
|---------|--------------|
| `runs_nodup` | No dependency runs twice in a request |
| `runs_after_dependencies` | When a dependency runs, the ones it asks for ran before |
| `errors_in_reading_order` | When nothing ends the request, the errors are those of every argument, in the order they are read: keeping values hides none |
| `stop_ignores_rest` | What comes after the argument that ends the request changes nothing |

`proofs/FastapiRustProofs/Cleanup.lean` models the cleanups:

| Theorem | What it says |
|---------|--------------|
| `runs_each_once_in_reverse` | Every cleanup runs once, the last added first, whatever the others give |
| `answer_response_iff` | A success is answered as such exactly when every cleanup succeeded |
| `answer_first_error` | Otherwise the answer is the error of the first one that failed |
| `raised_keeps_answer` | An error is answered as it was |
| `failure_after_error` | After one that failed, the others get a failure |

Each has a property test of the same name in
`crates/fastapi-rust/tests/resolution.rs`, on the real code: random graphs of
four dependencies, and random lists of cleanups.

## Compared with FastAPI

`benchmarks/conformance/dependencies.py` has the same app in both. It sends the
same 26 requests to each and compares the status, the body and the log of what
ran, cleanups included, and then the parameters of the 8 documented routes. All
34 are equal.

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| When cleanups run | after the answer is sent | before |
| A cleanup that fails after a success | the client already has the `200` | the client gets the error |
| Invalid JSON and a dependency | `422` before any dependency runs | the dependencies run first, so a missing token wins |
| A parameter read twice with different types | one of them is documented | an error of `into_router` |
| `use_cache=False`, dependencies on the app or the route, a body in a dependency | yes | not yet |

## Running it

```bash
cargo test -p fastapi-rust --test state --test depends --test cleanup \
  --test overrides --test resolution
cd benchmarks && cargo build --release --bin dependencies
fastapi/.venv/bin/python conformance/dependencies.py
```
