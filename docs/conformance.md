# Conformance with FastAPI

How close fastapi-rust answers to FastAPI, request by request, measured with
[rust-anything](https://github.com/erkamyaman/rust-anything) 5.2.0.

## What is compared

fastapi-rust is not a translation of FastAPI's source: it is a new framework on
`axum` with FastAPI's developer experience. So there is no function to port and
compare one by one. What can be compared is behavior over HTTP, and that is the
part of rust-anything used here: `app record --http` records what the original
server answers, `app replay` sends the same requests to the Rust build and
compares status, headers and body byte for byte.

- The original is `benchmarks/conformance/app.py`, a FastAPI app with 13 routes
  covering every feature of v1: path, query, header and cookie parameters, JSON
  bodies, constraints, response models, status codes and HTTP errors.
- The Rust build is `benchmarks/src/bin/conformance.rs`, the same app written
  with fastapi-rust, with the route attributes and `HttpError`.
- The requests are 299 written for this project (`benchmarks/conformance/cases.py`:
  valid requests, and one parameter or body at a time missing, mistyped or at a
  boundary) and 300 "semantic traps" that rust-anything adds on its own
  (non-ASCII text, number edge cases, unknown routes).
- FastAPI replayed against its own recording passes 599 of 599, so no case
  depends on timing or order.

`/openapi.json` is not compared: the two documents describe the same routes but
are not meant to be byte-identical.

## Result

Identical answers: 448 of 599 (74.8%).

| Difference | Cases | Kind | What differs | Example |
|---|---|---|---|---|
| `fastapi-500` | 5 | FastAPI fails | FastAPI answers 500 (a lone surrogate in a JSON string; `inf` or `nan` it accepted as a `float` and then cannot write as JSON). fastapi-rust answers 422. | `body-014` |
| `lax-number-text` | 51 | by design | Pydantic's lax mode accepts number text that fastapi-rust rejects with 422: `1.0` and `-0.0` as integers, digit separators (`1_000`), surrounding spaces, integers outside `i64` (Python integers have no bound), and `1e400`, `inf` and `nan` as floats. | `path-012` |
| `lax-json` | 9 | by design | Pydantic's lax mode and Python's JSON reader accept bodies that fastapi-rust rejects with 422: a string or a boolean where a number is expected, `1.0` for an integer, a repeated key, the non-standard `NaN`, a number that overflows a double, a leading byte order mark. | `body-010` |
| `error-type-names` | 19 | not implemented | Same status and same error locations; the `type` and `msg` of a body type error are `value_error` and serde's message, where Pydantic has one type per case (`string_type`, `float_parsing`, ...). | `body-004` |
| `first-body-error-only` | 23 | not implemented | A body with several missing or mistyped fields: FastAPI lists every one, fastapi-rust lists the first (serde stops at the first error). Constraint violations are all listed. | `body-003` |
| `invalid-json-with-other-errors` | 4 | by design | Invalid JSON together with an invalid parameter: FastAPI reports only the JSON error, fastapi-rust reports both. | `body-064` |
| `json-error-text` | 9 | by design | Invalid JSON: same status, same `json_invalid` type; the parser's message and, by one character, the position differ (Python's `json` and `serde_json` word and count them differently). | `body-002` |
| `nesting-limit` | 1 | by design | JSON nested deeper than 128 levels: `serde_json` refuses it as invalid JSON, Python's reader accepts it and FastAPI reports the type error it would report for a flat value. | `body-016` |
| `content-type-415` | 9 | by design | A JSON route called without `Content-Type: application/json`: FastAPI answers 422, fastapi-rust answers 415 Unsupported Media Type. | `body-017` |
| `head-and-allow` | 6 | by design | A `GET` route also answers `HEAD`, as HTTP asks; FastAPI answers 405 to `HEAD`. So `Allow` lists `HEAD` too. | `route-004` |
| `allow-every-method` | 6 | by design | A path with several routes (`GET`, `PUT` and `DELETE /items/{item_id}`) called with a method it does not have: fastapi-rust lists every method of the path in `Allow`, FastAPI lists only `GET`. | `route-005` |
| `trailing-slash-redirect` | 6 | not implemented | FastAPI redirects (307) a path with an extra trailing slash to the route without it; fastapi-rust answers 404. | `path-024` |
| `encoded-slash` | 2 | by design | `%2F` inside a path segment: Starlette decodes it before routing, so it splits the segment; fastapi-rust keeps it inside the parameter. | `route-014` |
| `header-latin1` | 1 | by design | A header value with non-ASCII bytes: Starlette reads it as Latin-1 (`cafÃ©`), fastapi-rust as UTF-8 (`café`). | `header-008` |

Kinds:

- **FastAPI fails**: FastAPI answers 500 to a request it should refuse.
- **by design**: fastapi-rust is stricter or follows HTTP or JSON more closely.
  These are decisions, recorded in the guide chapter of the feature.
- **not implemented**: FastAPI behavior that fastapi-rust v1 does not have yet.

No difference is a wrong answer to a valid request: the 19 requests every route
must accept (`ok-*`) match byte for byte, and so do the HTTP error routes.
The classifier refuses to explain a difference in any of those 19, or a 5xx
from fastapi-rust.

One difference this comparison found was fixed instead of listed: an unknown
path or method was answered with an empty body, and now gets FastAPI's
`{"detail":"Not Found"}` and `{"detail":"Method Not Allowed"}`.

`benchmarks/conformance/classify.py` assigns every differing case to one row of
the table and fails when a case fits none, so a regression cannot hide among the
known differences.

## Reproduce

```bash
npm install --global rust-anything@5.2.0
cd benchmarks && cargo build --release && cd conformance

# Replay the recorded FastAPI answers against fastapi-rust.
rust-anything app replay . --json \
  --build "../target/release/conformance --port {port} --threads 1" > replay.json
python3 classify.py replay.json

# Record again, after changing app.py or cases.py.
python3 cases.py > inputs.jsonl
rust-anything app record . --http --inputs inputs.jsonl -- \
  uv run --project ../fastapi uvicorn app:app --host 127.0.0.1 --port '{port}' --log-level warning
```

The recorded cases are in `benchmarks/conformance/rust/app-cases/http/`.
