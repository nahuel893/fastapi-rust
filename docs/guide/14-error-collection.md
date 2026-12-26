# Step 14: one `422` for every argument

Until this step, a handler with several arguments answered with the errors
of the first argument that failed. FastAPI reports the errors of every
parameter in one `422`. This step closes that gap, and to do it fastapi-rust stops
borrowing `axum`'s way of calling a handler and writes its own.

## What FastAPI does

FastAPI reads the signature of the function once, when the route is declared,
and keeps a list of what to read: path, query, header and cookie parameters,
then the body. On each request it reads them all, appends every error to one
list, and only calls the function when the list is empty. The function never
sees a half-read request, and the client fixes everything in one round trip.

## What `axum` does

In `axum` each argument is an *extractor*: a type that knows how to build
itself from the request, or how to refuse it. `axum` implements its `Handler`
trait for functions of up to 16 arguments with a macro that expands, for two
arguments, to roughly:

```rust
let (mut parts, body) = request.into_parts();
let a = match A::from_request_parts(&mut parts, state).await {
    Ok(value) => value,
    Err(rejection) => return rejection.into_response(),
};
let b = match B::from_request(Request::from_parts(parts, body), state).await {
    Ok(value) => value,
    Err(rejection) => return rejection.into_response(),
};
handler(a, b).await.into_response()
```

The first `return` is the limit: the rejection of `A` is the whole answer and
`B` is never read. Every extractor has its own rejection type, and all `axum`
asks of it is `IntoResponse`, so by the time the handler machinery sees a
rejection it is an opaque response.

## What fastapi-rust does now

`Endpoint` no longer builds on `axum`'s `Handler`. It has a second method,
`call`, written by the same kind of macro, that reads every argument and
decides the answer at the end:

```rust
pub trait Endpoint<T>: Clone + Send + Sync + Sized + 'static {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError>;
    fn call(self, request: Request) -> impl Future<Output = Response> + Send;
}
```

`FastApi::get` and the other methods hand `axum` a closure that calls it. The
functions accepted are the same as before: the bounds of the implementation
are the ones `axum` uses, written out (`FromRequestParts` for every argument
but the last, `FromRequest` for the last, a `Send` future).

The rule `call` follows:

1. Arguments are read in order, the body last. Since version 0.2.0 the
   dependencies are read before the others ([step 16](16-dependencies.md)).
2. A rejection that is **not** a validation error is the answer, at once. The
   arguments after it are not read. A `401` from an authentication extractor
   or the `415` of `Json` says the request should not be looked at further.
3. A rejection that **is** a validation error is kept, and reading goes on,
   the body included.
4. At the end: no rejection, the handler runs. One, its response is sent as
   the extractor built it. Several, their errors are joined in argument order
   into one `422`.

With the `headers_cookies` example, whose handler reads a `Header` argument
and then a `Cookie` argument, both with a required field:

```bash
cargo run -p fastapi-rust --example headers_cookies
curl -H 'Cookie: theme=dark' http://127.0.0.1:8000/me
# {"detail":[{"type":"missing","loc":["header","x-token"],"msg":"Field required","input":null},
#            {"type":"missing","loc":["cookie","session"],"msg":"Field required","input":null}]}
```

Before this step the answer stopped at the header.

## Telling a validation error from any other rejection

Rejections reach `call` as values of types it knows nothing about:
`PathRejection`, `JsonRejection`, `ValidationError` itself, or the rejection
of an extractor you wrote. Rust has no way to ask "is this type one of those
that wrap a `ValidationError`?" without a trait bound on every rejection, and
that bound would refuse every extractor of `axum` and of other crates.

So the question is asked of the response. `ValidationError::into_response`
now stores the error in the response's *extensions*, the typed map every
`http` request and response carries next to its headers:

```rust
let response = error.clone().into_response();
assert_eq!(response.extensions().get::<ValidationError>(), Some(&error));
```

A rejection is a validation error when its response has status `422` **and**
carries that extension. `PathRejection::Invalid` and `JsonRejection::Invalid`
answer through `ValidationError::into_response`, so they qualify with no code
of their own, and so does your extractor when it does the same:

```rust
impl<S: Send + Sync> FromRequestParts<S> for ApiKey {
    type Rejection = ValidationError;
    // ...
}
```

A response whose status was changed afterwards (the same body sent as `400`)
no longer qualifies: it is answered as it is, like any other rejection.

Extensions never leave the process; nothing changes on the wire. A middleware
can read the error the same way, which is where custom error handling
(step 10) will hook in.

## The cost

Nothing on the path that matters. When every argument is read, `call` does
what `axum`'s `Handler` did: one extraction per argument, then the function.
The collector is an enum that stays `None`. Storing the error in the response
and joining lists only happens for requests that are already being refused.
The six benchmark scenarios, which all go through `call`, are in
`docs/benchmarks.md`.

## The proof (critical algorithm C8)

The rule is small, and a mistake in it would be silent: an error dropped, or a
handler called with an argument that was refused. `proofs/FastapiRustProofs/Collect.lean`
models the loop (`collect`) over what each argument gives (`ok`, `invalid`
with its errors, or `other` with its response) and proves:

| Theorem | What it says |
|---------|--------------|
| `collect_first_other` | The first rejection that is not a validation error is the answer, whatever came before and whatever comes after |
| `collect_run_iff` | The handler runs exactly when every argument was read |
| `collect_joins` | Without such a rejection, the answer is the errors of every rejected argument, joined in argument order |
| `mem_errorsOf` | That list has every error of every rejected argument, and nothing else |

The first three have a property test of the same name in
`crates/fastapi-rust/src/collect.rs`, run against the real `Rejections` type with
real responses.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Order of the errors | by kind: path, query, header, cookie, then body | dependencies first, as FastAPI, then by the order of the handler's arguments |
| A dependency that raises (`401`) while parameters are invalid | the exception is the answer | the same: what comes after it is not read, and the errors found before it are dropped |
| One argument rejected | a `422` built by FastAPI | the response the extractor built, untouched (extra headers survive) |
| Several rejected | one `422` | one `422` built from the joined errors; headers an extractor added to its own `422` are not carried over |

## Running it

```bash
cargo test -p fastapi-rust --test collect
cd proofs && lake build
```
