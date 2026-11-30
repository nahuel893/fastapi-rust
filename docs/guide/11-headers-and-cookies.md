# Step 11: headers and cookies

This step adds two extractors of named values, built on the `Params` core of
step 5, and the parser of the `Cookie` header, the last critical algorithm of
the design (C7):

- **`Header<T>`** and **`HeaderSource`**, typed request headers;
- **`Cookie<T>`** and **`CookieSource`**, typed cookies;
- **`fastapi_rust::cookie::parse`** and **`serialize`**, the `Cookie` header
  grammar over bytes, proven in Lean (`proofs/FastapiRustProofs/Cookie.lean`);
- **`cookie::is_name`**, the names a `Cookie` header can carry;
- **`RawParam::from_bytes`**, a raw value from bytes that may not be UTF-8;
- **`OperationError::InvalidHeaderName`** and **`InvalidCookieName`**, for
  field names that cannot be sent.

Neither extractor parses or validates anything itself: each is a
`ParamSource` handed to `params::extract` and `params::describe`, so a header
or a cookie converts, defaults, repeats and fails exactly like a query
parameter.

## The same app in FastAPI and in fastapi-rust

```python
from typing import Annotated
from fastapi import Cookie, FastAPI, Header

app = FastAPI()

@app.get("/me")
async def me(x_token: Annotated[str, Header()],
             session: Annotated[str, Cookie()],
             user_agent: Annotated[str | None, Header()] = None,
             theme: Annotated[str, Cookie()] = "light"):
    return {"token": x_token, "agent": user_agent, "session": session, "theme": theme}
```

```rust
use fastapi_rust::{Cookie, FastApi, Field, Header, Json, ParamValues, Params};
use serde_json::{Value, json};

struct Auth { token: String, agent: Option<String> }

impl Params for Auth {
    type Values = (String, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"), Field::new("user-agent"))
    }

    fn from_values((token, agent): Self::Values) -> Self {
        Self { token, agent }
    }
}

struct Prefs { session: String, theme: String, recent: Vec<String> }

impl Params for Prefs {
    type Values = (String, String, Vec<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("session"), Field::new("theme").default("light".to_owned()),
         Field::new("recent"))
    }

    fn from_values((session, theme, recent): Self::Values) -> Self {
        Self { session, theme, recent }
    }
}

async fn me(Header(auth): Header<Auth>, Cookie(prefs): Cookie<Prefs>) -> Json<Value> {
    Json(json!({"token": auth.token, "agent": auth.agent, "session": prefs.session,
                "theme": prefs.theme, "recent": prefs.recent}))
}

let app = FastApi::new().get("/me", me);
```

FastAPI turns the parameter `x_token` into the header `x-token`
(`convert_underscores`). fastapi-rust has no parameter name to convert: the field
name *is* the header name, written as it is sent, in lowercase.

## Headers

`HeaderSource` gives, for a name, every line of that header in request order.
`axum`'s `HeaderMap` stores names in lowercase and compares them without
regard to case, so `X-TOKEN: secret` fills the field `x-token`.

| Case | Behavior |
|------|----------|
| Required header absent | `{"type":"missing","loc":["header","x-token"],"msg":"Field required","input":null}` |
| Header with a default absent | the default, published as `schema.default` |
| Sent on several lines | a scalar takes the last line; a `Vec` takes one item per line, in order |
| A comma inside one line (`X-Tag: a, b`) | part of the value: lines are not split on commas |
| Spaces, `%20`, `+`, quotes | kept: a header value is taken as sent |
| A value that is not UTF-8 | `string_unicode`, `input` with `\xNN` for each invalid byte |
| Field name `X-Token`, `x token`, `x:token` | the route is rejected: `InvalidHeaderName` |
| Two `Header` arguments with one name | the route is rejected: `DuplicateParameter` (compared without case) |

The field name must be a valid HTTP header name (a token: letters, digits
and ``!#$%&'*+-.^_`|~``) in lowercase, the form the request carries it in and
the form the OpenAPI document shows. The check uses `http`'s own
`HeaderName::from_bytes`: a name is accepted when that function accepts it
and gives it back unchanged. A name with an uppercase letter would be
documented with a case the request never carries, so it is rejected instead
of silently normalized.

## Cookies

`CookieSource` reads every `Cookie` line, parses each one with
`cookie::parse`, and gives, for a name, the values of the pairs with exactly
that name (cookie names are case-sensitive).

| Case | Behavior |
|------|----------|
| Required cookie absent | `{"type":"missing","loc":["cookie","session"],...}` |
| Sent several times, in one line or across lines | a scalar takes the last pair, as Starlette does; a `Vec` takes every pair, in order |
| Several `Cookie` lines | all read, as if joined with `;` |
| A value that is not UTF-8 | `string_unicode`, `input` with `\xNN` for each invalid byte |
| Field name ` a`, `a `, `a=b`, `a;b` | the route is rejected: `InvalidCookieName` |
| Field name `a b`, `Session`, `"q"`, `é` | accepted |

Several `Cookie` lines happen: HTTP/2 lets a client split one cookie header
into several fields (RFC 9113, section 8.2.3). Reading them one after the
other is correct because of a proven fact about the parser,
`parse (a ++ ";" ++ b) = parse a ++ parse b` (Lean theorem `parse_append`):
the pairs of the lines are the pairs of the joined line.

A cookie field name is accepted when `cookie::is_name` holds: not empty, no
`=`, no `;`, no space or tab at either end. These are exactly the names
`parse` can produce, so no field can wait for a cookie the parser would never
give it, and no name a client may send is refused. A property test checks
that `is_name` agrees with the round trip of the Lean theorem below.

`is_name` speaks about the parser, which works on any bytes. HTTP itself is
stricter: a header value cannot hold control characters such as a line feed,
so a field named `bad\nname` is accepted at registration but no request can
ever carry it, and a required field of that name always answers `422`.

One limit of OpenAPI, not of fastapi-rust: the specification tells tools to ignore
header parameters named `Accept`, `Content-Type` and `Authorization`. A
`Header<T>` field with one of those names is read and validated as any other
and is listed in `/openapi.json`, but Swagger UI at `/docs` will not show it
or send it.

## The `Cookie` header grammar (critical algorithm C7)

`cookie::parse(header: &[u8])` returns an iterator of `(name, value)` byte
slices borrowed from the header. It never fails, never allocates and never
panics. The grammar:

1. Split the header on `;`.
2. Trim spaces and horizontal tabs from both ends of each piece (only those:
   CR, LF and other bytes are kept).
3. A piece without `=` is skipped. Otherwise the name is the text before the
   first `=` and the value the text after it, each trimmed again.
4. A piece with an empty name is skipped.
5. A value of at least two bytes that starts and ends with `"` loses that one
   pair of quotes. Nothing else is decoded.
6. Duplicates are kept, in order; the reader decides.

Quotes are removed after splitting, so a quoted value cannot hold `;`:
`a="x;y"` gives the pair `a` = `"x` and skips `y"`.

```rust
use fastapi_rust::cookie;

let pairs: Vec<(&[u8], &[u8])> =
    cookie::parse(b" a = 1 ;; junk; =x; b=\"two words\"; a=3").collect();
// [(a, 1), (b, two words), (a, 3)]
```

`cookie::serialize(pairs)` writes `name=value` pairs joined with `"; "`, with
no encoding.

### What is proven

`proofs/FastapiRustProofs/Cookie.lean` models `parse` and `serialize` over
`List UInt8`, function by function, without Mathlib, and proves:

| Theorem | Statement |
|---------|-----------|
| `parse_valid` | no parsed name is empty or holds `=` or `;`, and no parsed value holds `;` |
| `parse_append` | `parse (a ++ ";" ++ b) = parse a ++ parse b` |
| `parse_serialize` | `parse (serialize ps) = ps` when every pair is well formed |
| `parse_serialize_iff` | `parse (serialize ps) = ps` *exactly* when every pair is well formed |

A pair `(name, value)` is well formed when the name is not empty, holds no
`=` and no `;`, and does not start or end with a space or a tab, and the
value holds no `;`, does not start or end with a space or a tab, and is not
quoted (two bytes or more, starting and ending with `"`). The last theorem
says this predicate is the weakest that works: drop any condition and some
list no longer comes back. The Lean file and the Rust tests both show one
counterexample per condition, such as `(" a", "1")`, which comes back as
`("a", "1")`.

Each theorem has a `proptest` of the same name in
`crates/fastapi-rust/tests/cookie.rs`, and `parse_never_panics` runs the parser on
arbitrary bytes, checking that every name and value points inside the input:
the parser never invents a cookie.

## Bytes that are not UTF-8

Headers and cookies are bytes. `RawParam::from_bytes` makes them a raw value:
`Text` when the bytes are valid UTF-8 (so `café` is read as such), and
otherwise `NotUnicode`, reported as `string_unicode` with the message `Path`
uses. Its `input` keeps the valid text and writes each invalid byte as
`\xNN`, as Python's `backslashreplace` does:

```bash
curl -H $'X-Token: caf\xe9' -H 'Cookie: session=x' http://127.0.0.1:8000/me
# {"detail":[{"type":"string_unicode","loc":["header","x-token"],
#   "msg":"Input should be a valid string, unable to parse raw data as a unicode string",
#   "input":"caf\\xe9"}]}
```

## Registration errors

`params::describe` checks each field name against the location before adding
it: a header field needs a valid lowercase header name, a cookie field a name
`cookie::is_name` accepts. An empty name stays `EmptyParameterName`, as for a
query parameter. `Operation::add_parameter` itself is unchanged, so an
`OperationInput` written by hand may still add any header name.

```text
GET `/`: the handler declares the header parameter `X-Token`, which is not a valid lowercase HTTP header name
GET `/`: the handler declares the cookie parameter `a=b`, which no `Cookie` header can carry
```

## In the OpenAPI document

```json
"parameters": [
  {"name": "x-token", "in": "header", "required": true, "schema": {"type": "string"}},
  {"name": "user-agent", "in": "header", "required": false, "schema": {"type": "string"}},
  {"name": "session", "in": "cookie", "required": true, "schema": {"type": "string"}},
  {"name": "theme", "in": "cookie", "required": false,
   "schema": {"type": "string", "default": "light"}},
  {"name": "recent", "in": "cookie", "required": false,
   "schema": {"type": "array", "items": {"type": "string"}}}
]
```

## Benchmark scenario

`headers-cookies`: `GET /me` with `X-Token: secret` and
`Cookie: session=abc123; theme=dark`, answering
`{"token":"secret","session":"abc123","theme":"dark"}`. fastapi-rust uses
`Header<T>` and `Cookie<T>`; FastAPI `Header()` and `Cookie()` parameters;
`axum` reads the header and splits the `Cookie` lines by hand. The harness
gained request headers per scenario (`Scenario.headers`, sent by `send` and
passed to `oha` as one `-H` each). The numbers are in `docs/benchmarks.md`
once the full measurement is run.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Header name of a field | the parameter name, `_` turned into `-` | the field name, as written; must be lowercase |
| Header bytes that are not UTF-8 | decoded as Latin-1, accepted | `string_unicode` |
| Trimming around cookie names and values | every whitespace character (`str.strip`) | spaces and tabs only |
| Cookie value escapes (`"\073"`) | decoded, as Python's `http.cookies` (`;`) | kept as written (`\073`) |
| A cookie piece without `=` (`b`) | a cookie with the empty name and value `b` | skipped |
| A cookie read as a `list` | not available: Starlette keeps one value per name | `Vec<T>`: every pair |
| Errors of a header *and* a cookie argument | all reported, headers first | all reported, in the order of the handler's arguments ([step 14](14-error-collection.md)) |
| Value constraints (`Header(min_length=4)`, `Cookie(max_length=3)`) | declared on `Header()` / `Cookie()` | declared on the `Field` (`Field::new("x-token").min_length(4)`), checked and published ([step 8](08-validation.md)) |

## Running it

```bash
cargo run -p fastapi-rust --example headers_cookies
curl -H 'X-Token: secret' -H 'User-Agent: curl' \
     -H 'Cookie: session=abc123; theme=dark' -H 'Cookie: recent=a; recent=b' \
     http://127.0.0.1:8000/me
# {"token":"secret","agent":"curl","session":"abc123","theme":"dark","recent":["a","b"]}
curl -H 'Cookie: theme=dark' http://127.0.0.1:8000/me
# {"detail":[{"type":"missing","loc":["header","x-token"],"msg":"Field required","input":null},
#            {"type":"missing","loc":["cookie","session"],"msg":"Field required","input":null}]}
curl http://127.0.0.1:8000/openapi.json
```
