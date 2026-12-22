# Step 15: every body error, and the trailing slash

Version 0.1.0 answered 448 of the 599 recorded FastAPI requests identically.
Of the rest, 48 were not decisions: they were things FastAPI does and
fastapi-rust did not do yet. This step (version 0.1.1) closes those 48.

## Every error of a body

```bash
curl -X POST http://127.0.0.1:8000/items -H 'content-type: application/json' \
  -d '{"name": 1, "price": "x", "tags": 3}'
```

FastAPI answers with three errors: `string_type` at `name`, `float_parsing` at
`price` and `list_type` at `tags`. Version 0.1.0 answered with one, the first,
as `value_error` with serde's message.

The reason is how serde works. `Deserialize` builds a value of `T` while it
reads, so when a field cannot be built there is nothing to go on with, and it
returns. Pydantic validates a dictionary that is already in memory, so it can
note an error and move to the next field.

### The walk

When serde refuses a body, `Json` already parsed it a second time to say where
it failed. That gives a `Value`, a dictionary in memory like Pydantic's. The
other half was there too: `T::schema()`, which says what every field must be.
`src/body_errors.rs` walks both at once:

- an object: each property of the schema, in the order of the struct. An
  absent required one is `missing`; a present one is walked;
- an array: each item, in order;
- a reference: the named schema, from the type's `Definitions`;
- `null` under a nullable schema: nothing to report;
- anything else: the type, then the constraints, then the range of the type.

Constraints are checked here from the schema, not by `Schema::validate`, which
needs a `T` and there is none. So `{"quantity": 5000, "price": "x"}` gets both
errors, the constraint and the type.

### A valid body pays nothing

The walk runs after serde said no. A valid body is still read once, straight
into `T`, with no `Value` and no schema. The failure path is marked `#[cold]`,
so the compiler keeps it out of the way: reading a valid `Item` takes the same
time as in 0.1.0 (about 265 ns), and refusing one went from about 1.5 to 3.8 µs.

### Where it differs from Pydantic on purpose

- **Lax values.** Pydantic turns `"3"`, `true` and `1.0` into the integer `3`,
  `1` and `1`. fastapi-rust refuses them, so they need an error FastAPI never
  gives. They get `int_type`, "Input should be a valid integer", and not
  `int_parsing`, whose message says the text could not be parsed.
- **A limit.** At most 1000 errors are reported. A 2 MiB body holds a million
  wrong items, and each error takes much more memory than the item. For the
  same reason they take at most 4 MiB together, the first one aside: the
  `input` of a missing field is the whole object without it.
- **serde has the last word.** A `Deserialize` you write by hand can refuse
  what its schema allows (a `String` that must be a color). Its error is added
  unless the walk already reported that value.
- **The schema is the contract.** If you write `Schema` by hand for a type
  that also reads something the schema does not say (a serde `alias`, a number
  sent as text), a request that is refused for another reason may get an error
  for that value too. The derive rejects the attributes that cause this.

`Json::from_bytes` does not ask for `T: Schema`, so it cannot walk, and still
returns serde's first error.

## The trailing slash

`GET /items/` with a route for `/items` was a `404`; Starlette answers `307`
to `/items`. Now fastapi-rust does too, in both directions, and only when the
other form has a route. `307` keeps the method and the body, so a `POST`
arrives as a `POST`.

The work is done in the fallback, which the router calls when nothing matched
(`src/redirect.rs`), so a request that has a route never pays for it. The
`Location` is absolute, as Starlette writes it: scheme, `Host`, path and query
as they were sent. A `Host` that is not a valid host is not copied; the
`Location` is then only the path.

**Behind a proxy that ends TLS**, the app is spoken to in plain HTTP, so the
`Location` says `http://`. Starlette does the same unless it is told to trust
`X-Forwarded-Proto`, which fastapi-rust does not read. Link to the exact path
and no redirect is needed.

Two limits come from `axum`. An app nested two levels deep
(`nest("/a", nest("/b", app))`) gets no redirect, because `axum` does not call
its fallback. And a layer of yours that removes trailing slashes before the
app must not be combined with a route that ends with one: the redirect would
add the slash and the layer would remove it, forever.

## The proofs (critical algorithms C9 and C10)

`proofs/FastapiRustProofs/BodyErrors.lean` models the walk:

| Theorem | What it says |
|---------|--------------|
| `walk_nil_iff_conforms` | The walk reports no error exactly when the body conforms to the schema |
| `walk_loc_real` | Every location leads to the reported `input`, or is a key missing from the object that is the `input` |
| `capped_nil_iff` | Keeping only the first errors never leaves a wrong body without one |

`proofs/FastapiRustProofs/Redirect.lean` models the fallback:

| Theorem | What it says |
|---------|--------------|
| `redirect_source_has_no_route` | A path with a route is never redirected |
| `redirect_target_has_route` | The target of a redirect has a route |
| `redirect_never_chains` | So a redirect never leads to another one, nor to a `404` |
| `redirect_complete` | A `404` means that neither form of the path has a route |

The property tests of the first table compare the walk with the published JSON
Schema. The one of the second (`redirect_never_chains`) sends the requests to
the real router. It found that `axum`'s router takes an empty parameter in the
middle of a path (`//b` for `/{a}/b`), which Starlette does not; nothing is
redirected to such a path.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| `"3"`, `true`, `1.0` for an integer | converted | `422` `int_type` |
| An integer out of the range of its type (`300` for a `u8`) | Python integers have no range | `422` `less_than_equal` with the bound |
| More than 1000 errors, or 4 MiB of them | all of them | the first ones |
| `/items/a%25b/` | redirects to `/items/a%b`, which is no longer the same path | redirects to `/items/a%25b` |

## Running it

```bash
cargo test -p fastapi-rust --test body_errors --test redirect
cd proofs && lake build
```
