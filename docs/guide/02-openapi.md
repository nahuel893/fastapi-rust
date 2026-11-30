# Step 2: route validation and `/openapi.json`

This step puts fastapi-rust's own checks in front of `axum` and publishes the first
OpenAPI document. Three pieces were added:

- a **path template parser** (`PathTemplate`), which splits `/items/{id}` into
  segments and rejects malformed paths with a typed error;
- a **route registry** (`RouteRegistry`), which knows every (method, path)
  pair of the app and rejects the ones that clash;
- an **OpenAPI document**, built once from the registry and served at
  `/openapi.json`.

The parser and the registry are the first two *critical algorithms* of the
design (C1 and C2), so they also come with proofs in Lean.

## What an OpenAPI document is

OpenAPI is a standard JSON format that describes an HTTP API: which paths
exist, which methods each one accepts, what goes in and what comes out. Tools
read it to draw documentation pages (Swagger UI, step 12), generate clients,
or test the API.

For the "hello" example the document is:

```json
{
  "openapi": "3.1.0",
  "info": { "title": "fastapi-rust", "version": "0.1.0" },
  "paths": {
    "/": {
      "get": {
        "responses": { "200": { "description": "Successful Response" } }
      }
    }
  }
}
```

Since step 9 the `200` entry also lists what the handler returns (here,
`"content": {"application/json": {"schema": {}}}`); the document above is the
one this step produced.

It says little yet: every operation answers `200`. Step 4 adds parameters, and
later steps add request bodies, response models and errors. The point of
starting now is that every later step adds a behavior and its documentation
together, so the two cannot drift apart.

Two choices make the document predictable:

- **Sorted output.** Paths are sorted by their text and operations follow a
  fixed method order (`get`, `put`, `post`, `delete`, `patch`). Two apps that
  register the same routes in a different order serve byte-identical
  documents.
- **Built once.** `into_router` builds the document and serializes it to bytes
  a single time. Every request to `/openapi.json` gets those same bytes; the
  handler only clones a reference-counted pointer to them.

Title and version come from the builder:

```rust
FastApi::new().title("Items API").version("2.1.0")
```

### The same thing in FastAPI

FastAPI builds the document the first time `/openapi.json` is requested, from
the routes registered on the app, and keeps it in `app.openapi_schema` for
later requests. `FastAPI(title=..., version=...)` plays the role of
`.title(..)` and `.version(..)`. The default title in FastAPI is `"FastAPI"`;
in fastapi-rust it is `"fastapi-rust"`.

FastAPI registers its `/openapi.json` route when the app is created, before
any user route, so a user route at the same path is silently never reached.
fastapi-rust reports it instead: registering `/openapi.json` gives
`RouteError::ReservedPath`, whatever the method.

The path stays reserved for every method even when a parameter route could
match it. With `post("/{name}", ..)` registered, `POST /other.json` reaches
that handler, but `POST /openapi.json` gets `405 Method Not Allowed` with
`Allow: GET,HEAD`: `axum` prefers the literal path `/openapi.json` over the
parameter, and the document's route only answers `GET` and `HEAD`.

## Path templates

A template starts with `/` and is split on `/` into segments. A segment is
either a parameter, `{name}`, filling the whole segment, or a literal. A
template has at most 25 parameters (`PathTemplate::MAX_PARAMS`). This grammar
is a little stricter than what `axum` accepts, on purpose: it rejects every
path that `axum` 0.8 would panic on, every path that would register but never
match, and it leaves the door open for catch-all parameters later.

| Path | Result |
|------|--------|
| `/`, `/items`, `/items/{id}`, `/a//b`, `/items/` | Accepted |
| `items` | `MissingLeadingSlash` |
| `/items/{id`, `/items/id}`, `/{{id}}` | `UnbalancedBrace` |
| `/items/{}` | `EmptyParamName` |
| `/files/{file_path:path}`, `/{1st}` | `InvalidParamName` |
| `/items/{a}-{b}`, `/items/item-{id}` | `MixedSegment` |
| `/{id}/items/{id}` | `DuplicateParamName` |
| `/x?y`, `/x#y`, `/a%20b`, `/a b`, `/café` | `ForbiddenChar` |
| `/:id`, `/files/*rest` | `ReservedPrefix` |
| `/{p0}/{p1}/.../{p25}` (26 parameters) | `TooManyParams` |

A name is an ASCII letter or `_` followed by ASCII letters, digits or `_`. A
literal may hold ASCII letters, digits and `-._~!$&'()*+,;=:@`: the
characters a URL path segment may contain without percent-encoding, except `%`
itself.

When a path breaks several rules, the error reported is the first one found
in this order:

1. the leading `/`;
2. each segment from left to right, checked completely before the next one:
   its braces first (`UnbalancedBrace`, `MixedSegment`), then the parameter
   name (`EmptyParamName`, `InvalidParamName`) or the literal's first
   character and then its characters (`ReservedPrefix`, `ForbiddenChar`),
   then the name against the names before it (`DuplicateParamName`);
3. the number of parameters (`TooManyParams`).

So `/:{a}` is a `MixedSegment`, not a `ReservedPrefix`, and `/x?y/{a` is a
`ForbiddenChar`, because its first segment is wrong before the second one is
read.

Why at most 25 parameters? The router inside `axum` (`matchit` 0.8) renames
the parameters of each route to the letters `a` to `z` before storing it, and
panics when it would need a 26th letter. The limit applies to each route on
its own, whatever other routes exist. FastAPI has no such limit.

Why reject `%`, spaces and non-ASCII text? A request path arrives
percent-encoded (`/café` is sent as `/caf%C3%A9`), and `axum` compares literal
segments with the encoded text. A route written `/café` would register and
never match. fastapi-rust could encode the route itself, but then `/caf%c3%a9`
(lowercase hexadecimal, the same URL) still would not match. Rejecting the
route with a clear error is the honest choice until there is a real need.

## The registry: shapes

Two templates have the same *shape* when they are equal after erasing the
parameter names: `/items/{id}` and `/items/{item_id}` do; `/items/{id}` and
`/items/all` do not. `axum` treats two routes of the same shape as one route,
so the registry enforces two rules:

- one set of parameter names per shape (`ConflictingParamNames` otherwise,
  whatever the method);
- each method at most once per shape (`DuplicateRoute` otherwise).

Different shapes may name the same position differently: `/{a}/x` and
`/{b}/y` are both fine.

## Errors are collected, not thrown

In step 1 a bad route made `axum` panic, which stops the program with a stack
trace. Now the route methods never fail: a rejected route is left out and its
`RouteError` is recorded, and the builder chain keeps going.
`into_router` and `serve` then return all the errors at once:

```rust
let error = FastApi::new()
    .get("items", list_items)            // no leading slash
    .get("/items/{id}", read_item)
    .delete("/items/{item_id}", remove)  // other name, same shape
    .into_router()
    .unwrap_err();

println!("{error}");
// 2 invalid routes:
// - GET `items`: a path must start with `/`
// - DELETE `/items/{item_id}`: names its parameters differently from the registered `/items/{id}`; use the same names
```

There are three reasons for this design:

1. **One run shows every mistake.** Stopping at the first error makes you fix,
   rebuild and rerun once per mistake.
2. **The builder stays a chain.** If `get` returned `Result`, every call would
   need a `?`, and the FastAPI-like style would be lost.
3. **Errors are values.** `RouteError` is an enum with one variant per cause,
   and each variant carries the method and the path. A test can compare it
   with `assert_eq!`, and a program can decide what to do with it. A panic
   message is only text.

A route reaches `axum` only after fastapi-rust accepted it, and fastapi-rust's rules
cover every case in which `axum` 0.8 panics on a route path. That claim rests
on reading `axum`'s and `matchit`'s source and on tests, not on a proof: a
property test registers about a thousand random route sets on every run (long names, many
segments, parameters up to and past the limit, overlapping literal and
parameter segments) and checks that building the router never panics and that
every accepted route answers a request built from its own template.

`serve` checks the routes before binding the address, so `ServeError::Build`
always means "nothing was started", and `ServeError::Io` means binding or
serving failed.

## What the Lean proofs guarantee

The parser and the registry have models in `proofs/`, a Lean 4 project with
no dependencies. A model is the same algorithm written as Lean functions that
follow the Rust functions one by one (the table at the top of each Lean file
pairs them), so the two can be read side by side. Six theorems are proven
about the models:

| Theorem | In plain words |
|---------|----------------|
| `parse_print` | If a text parses, printing the result gives exactly that text back. |
| `print_parse` | Printing a well-formed template and parsing it gives the same template back. *Well formed* means: at least one segment, valid literals and names, no repeated name, at most 25 parameters. |
| `parse_params_nodup` | A parsed template never has two parameters with the same name. |
| `register_unique` | After any sequence of `register` calls on an empty registry, successful or not, no two of its routes have the same method and shape. |
| `register_error_unchanged` | A `register` call that returns an error, whichever error it is, leaves the registry as it was. |
| `routes_order_independent` | If a list of routes whose templates came from `parse` registers without any error, every reordering of it also registers without any error and gives the same listing. That the listing is in sorted order is checked by tests, not proven. |

A supporting lemma, `parse_wellFormed`, is also proven: every template
`parse` returns is well formed. Together with `parse_print`, it says that
`parse` accepts exactly the texts that are printed well-formed templates.
Every other text is rejected; but no theorem says *which* error it gets.

The OpenAPI document is built from the registry's sorted listing, so
`routes_order_independent` is the proven half of "the document does not
depend on registration order". The other half, turning the listing into JSON,
is not modelled; a test checks that two apps registering the same routes in
different orders serve byte-identical documents.

What the proofs do **not** cover:

- **Which error is returned.** All six theorems describe successful results,
  except `register_error_unchanged`, which holds for any error without naming
  one. That `/items/{a}-{b}` gives `MixedSegment`, that `/:{a}` gives
  `MixedSegment` rather than `ReservedPrefix`, that 26 parameters give
  `TooManyParams { count: 26, max: 25 }`, or that a clash gives
  `ConflictingParamNames` rather than `DuplicateRoute`, is checked only by
  examples: `#guard` lines in Lean and unit tests in Rust.
- **The error messages.** Their wording is checked by Rust unit tests only.
- **That the Rust code equals the model.** Lean checks the model, not the Rust
  source. The link is kept in two other ways: every theorem has a `proptest`
  test of the same name in `crates/fastapi-rust/tests/` that checks the same
  statement on thousands of random inputs, and the same example paths are
  checked on both sides. Tests can miss cases; this link is evidence, not
  proof.
- **That `axum` matches requests the way we expect, or never panics.** Route
  matching is `axum`'s job and is not modelled. The HTTP tests and the
  reachability property test above cover it.

`lake build` in `proofs/` checks every proof. CI runs it, and fails if a file
contains `sorry` (Lean's "trust me, this is proven"), `admit`, a new `axiom`
or `native_decide`.

### One proof, step by step

Lean is a programming language whose type checker can also check proofs. A
theorem is a statement; its proof is a program that Lean checks, built here
with *tactics*: commands that transform the goal until nothing is left to
prove.

Here is a lemma that `parse_print` relies on. The model of Rust's
`str::split('/')` is `splitFrom`, which reads the text one character at a time
and keeps the segment being read in `current`:

```lean
def splitFrom : List Char → List Char → List (List Char)
  | current, [] => [current]
  | current, c :: cs =>
    if c = '/' then current :: splitFrom [] cs else splitFrom (current ++ [c]) cs
```

`c :: cs` is a list whose first element is `c` and whose rest is `cs`; `[]` is
the empty list; `++` appends. `joinSlash` does the opposite: it puts the pieces
back together with a `/` between each two.

The lemma says that joining the pieces of a split gives the text back:

```lean
theorem joinSlash_splitFrom (current s : List Char) :
    joinSlash (splitFrom current s) = current ++ s := by
  induction s generalizing current with
  | nil => simp [splitFrom, joinSlash]
  | cons c cs ih =>
    simp only [splitFrom]
    split
    · next hc =>
      rw [joinSlash_cons_of_ne_nil _ (splitFrom_ne_nil _ _), ih, hc]
      simp
    · rw [ih]
      simp
```

Read it line by line:

- `induction s` proves the statement for every list `s` by proving two cases:
  the empty list (`nil`), and a list `c :: cs` assuming the statement already
  holds for the shorter `cs`. That assumption is named `ih`, the *induction
  hypothesis*. It is the same idea as a recursive function: the proof for a
  list uses the proof for its tail.
- `generalizing current` makes `ih` hold for *every* `current`, not only the
  one we started with. This matters because the recursive call changes
  `current` (to `[]` or to `current ++ [c]`).
- **Empty list.** `splitFrom current []` is `[current]`, joining one piece
  gives `current`, and `current ++ []` is `current`. `simp` unfolds the two
  definitions and simplifies both sides to the same thing.
- **Non-empty list.** `simp only [splitFrom]` unfolds one step of
  `splitFrom`, which exposes its `if`. `split` creates one case per branch.
  - When `c = '/'` (named `hc`), the result is `current :: splitFrom [] cs`.
    The helper lemma `joinSlash_cons_of_ne_nil` turns joining that into
    `current ++ '/' :: joinSlash (splitFrom [] cs)`; `ih` rewrites the inner
    join to `[] ++ cs`; `hc` replaces `'/'` by `c`; `simp` tidies
    `current ++ c :: ([] ++ cs)` into `current ++ c :: cs`.
  - Otherwise the result is `splitFrom (current ++ [c]) cs`, and `ih` (valid
    for any `current`, thanks to `generalizing`) says joining it gives
    `(current ++ [c]) ++ cs`, which `simp` shows equals `current ++ c :: cs`.

With this lemma, `parse_print` is short. A first lemma, `parse_eq_ok`, unpacks
a successful `parse`: the text is `/` followed by some `rest`, and the pieces
of `rest` parsed to the template (the parameter count only decides between
success and `TooManyParams`, so it plays no part here). A second lemma says
each parsed segment prints back to its piece. So printing the template is `/`
followed by joining the pieces, which this lemma turns back into the original
text.

If any step were wrong, `lake build` would stop with the goal it could not
close. That is the whole value of the exercise: the checker does not accept
"it looks right".

## Running it

```bash
cargo run -p fastapi-rust --example hello
curl http://127.0.0.1:8000/openapi.json

cd proofs && lake build
```
