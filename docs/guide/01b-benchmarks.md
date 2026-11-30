# Step 1b: measuring fastapi-rust against FastAPI

This step adds no feature to the framework. It adds a way to answer one
question honestly: how much faster (or slower) is fastapi-rust than FastAPI, and
what does fastapi-rust's own layer cost on top of `axum`?

Everything lives in `benchmarks/`, and one command runs it from the
repository root:

```sh
uv run --project benchmarks/fastapi python benchmarks/run.py
```

The results go to [`docs/benchmarks.md`](../benchmarks.md), which the script
rewrites from scratch on every successful run.

## Three apps, one behavior

Every scenario is written three times, with identical behavior:

| App | Where | Why it is there |
|-----|-------|-----------------|
| fastapi-rust | `benchmarks/src/bin/bench_fastapi_rust.rs` | The thing being measured |
| Plain `axum` | `benchmarks/src/bin/bench_axum.rs` | The ceiling: fastapi-rust is a layer on `axum`, so the gap between the two is the price of that layer |
| FastAPI | `benchmarks/fastapi/app.py` | The reference the project imitates |

The first scenario, `plain-json`, is FastAPI's first-steps app: `GET /`
returning `{"message":"Hello World"}`.

"Identical" is checked, not assumed. Before measuring anything, the script
starts each app, sends the scenario's request once, and compares three things:
the status code, the media type of the `Content-Type` header (which must be
`application/json`), and the JSON value of the body. If one app answers
differently, the run stops and prints the three answers side by side. A
benchmark that compares two programs doing different work measures nothing.

The JSON comparison is strict about types. Python's `==` says
`True == 1 == 1.0`, so a plain comparison would let an app answering `true`
pass for one answering `1`. The script pairs every value with its JSON type
and tells integers apart from numbers with a fraction, as the JSON text does.
Only the formatting and the order of object keys are ignored. A body that is
not valid JSON fails the check, even when all three apps send the same one.

`benchmarks/` is its own Cargo workspace. The benchmark-only code and its
lockfile stay out of the framework's workspace, so the framework's build and
CI do not change when a benchmark does.

## What is measured, and why

| Metric | What it says |
|--------|--------------|
| Requests per second | Throughput: how much work the server finishes when it is kept busy |
| Latency p50 | The typical request: half of them were faster than this |
| Latency p99 | The slow tail: 1 request in 100 was slower than this |
| Latency max | The single slowest request; a hint of pauses (garbage collection, a worker starting late) |
| Peak memory | The highest resident set size of the server's whole process tree during the measurement |
| Startup time | From starting the process to its first answered request |

Each run follows the same steps:

1. Check that the port is free, then start the server.
2. Poll it every few milliseconds until it answers; that moment is the
   startup time.
3. Warm up for 3 seconds with the load generator, and throw the numbers away.
   A server that has just started still has cold caches, lazily created
   connections and, for Python, code paths that have never run.
4. Measure for 10 seconds with [`oha`](https://github.com/hatoo/oha) at 64
   connections, sampling the memory of the server every 100 ms.
5. Stop the server and every process it started: `SIGTERM` first, so it can
   shut down cleanly, then `SIGKILL` to its whole process group.

The durations and the connection count are constants at the top of
`benchmarks/run.py`. For a quick smoke run, override them:

```sh
BENCH_WARMUP_SECONDS=1 BENCH_DURATION_SECONDS=2 \
    uv run --project benchmarks/fastapi python benchmarks/run.py
```

`BENCH_CONNECTIONS` and `BENCH_FIRST_PORT` (the first of the ports the servers
use, 18000 by default) can be overridden the same way. `BENCH_REPORT_PATH`
writes the report somewhere else, so that a smoke run does not overwrite the
committed `docs/benchmarks.md`.

The Rust servers are run from wherever cargo built them. The script reads the
paths from cargo's build messages, so `CARGO_TARGET_DIR` and other cargo
settings are followed, and a stale binary in another directory is never
measured by mistake.

## How to read p99

An average hides the requests that matter most to users. Imagine 99 requests
that take 1 ms and one that takes 500 ms: the average is about 6 ms, which
describes none of them.

Percentiles do not mix fast and slow requests together. Sort all the
latencies; p50 is the one in the middle, p99 the one 99% of the way along.
So p99 = 12 ms means 99% of requests finished in 12 ms or less, and 1% took
longer.

Why care about 1%? Because a page that makes 20 API calls has a good chance
of hitting at least one of them: 1 − 0.99²⁰ ≈ 18%. The tail of the server
becomes the typical experience of the user.

Two practical rules:

- Compare p99 between apps only at the same throughput setting. A server
  that is pushed harder queues more and its tail grows.
- `max` is a single sample, so it is noisy; use it to spot pauses, not to
  rank servers.

## Fairness rules

These come from the design document and are built into the script:

- **FastAPI in its best realistic setup.** Latest versions from a locked `uv`
  project; `uvicorn` with `uvloop` (a C event loop) and `httptools` (a C HTTP
  parser), Pydantic v2, access log off, and `async def` handlers so they run
  on the event loop like the Rust ones.
- **Two comparisons.** `single-core`: one `tokio` current-thread runtime
  against one `uvicorn` worker. `all-cores`: a multi-thread runtime with one
  thread per CPU against one `uvicorn` worker per CPU.
- **Release builds and warm-up** for every server.
- **Same machine, same load generator, same connection count.** The CPU,
  kernel and every version (rustc, `axum`, Python, FastAPI, `uvicorn`, `oha`,
  and the fastapi-rust commit) are written next to the results.
- **Results that favor FastAPI are published like any other.**

Some limits are worth knowing when reading the numbers:

- The load generator runs on the same machine. In `all-cores` mode it competes
  with the server for CPU, which caps the fastest servers more than the
  slower ones.
- Memory adds the resident size of each process in the tree. `uvicorn` with
  several workers runs one Python process per worker, and pages they share
  (the interpreter's libraries) are counted once per process, so the total
  is an upper bound.
- For FastAPI with several workers, startup ends when the *first* worker
  answers; the warm-up covers the others.
- Other programs on the machine add noise. Run the script on a quiet machine
  before trusting a difference of a few percent.

Benchmarks run locally, not in CI: shared CI machines are too noisy for the
numbers to mean anything.

## When something goes wrong, the run stops

A benchmark that quietly records zeros is worse than no benchmark. The script
stops, prints why, and leaves `docs/benchmarks.md` unchanged when:

- `cargo build --release` fails;
- a port it needs is already taken (otherwise another program could answer in
  place of the server under test);
- a server exits, or does not answer within 30 seconds (its last lines of
  output are printed);
- the three apps answer a scenario differently, or an answer is not JSON;
- `oha` reports any connection error, any request that timed out, or any
  response whose status is not the one the scenario expects. This check reads
  `oha`'s JSON report, because `oha` exits successfully even when every
  request failed;
- `oha` itself does not finish in time.

The last two items matter for a server that accepts connections and then
stops answering. `oha` waits for a response forever by default, so the script
gives it a timeout of 5 seconds per connection and per request; a request
that times out counts as an error and fails the run. On top of that, `oha`
gets an overall deadline (the measurement, plus both timeouts, plus 10
seconds to write its report); past it, the script kills `oha`, stops the
server and fails.

Interrupting the run with Ctrl-C (or `SIGTERM`) stops every server and every
`oha` process it started. The final `SIGKILL` of each server's process group
is sent even when the server ignores `SIGTERM` and a second Ctrl-C arrives
while the script is waiting for it to exit: the script holds further
interrupts back until the cleanup is done.

Each server's output is kept in `benchmarks/results/<run>.log`, next to the raw
`oha` reports. That directory is not committed.

The harness has its own tests in `benchmarks/test_run.py`: the strict JSON
comparison, the reading of `oha` reports and cargo messages, a server that
never answers, an `oha` that never finishes, and a server that ignores
`SIGTERM` while the script receives two interrupts. They start small fake
servers and need no Rust build:

```sh
uv run --project benchmarks/fastapi python -m unittest discover -s benchmarks -v
```

## Why FastAPI is not "pure Python"

It is tempting to expect Rust to be a hundred times faster than Python. For a
web framework it is not that simple, because FastAPI's standard install
already pushes the heaviest work out of Python:

| Job | Done by | Written in |
|-----|---------|------------|
| Event loop, sockets | `uvloop` (wraps `libuv`) | C (Cython) |
| HTTP parsing | `httptools` (wraps `llhttp`) | C |
| Validation and serialization | `pydantic-core` | Rust |
| Routing, resolving parameters, calling the handler, building the response | Starlette and FastAPI | Python |

What remains in Python is the glue in the last row. It runs under the
interpreter, and because of the global interpreter lock one Python process
runs Python code on one core at a time. That is why `uvicorn` scales by
starting one process per core, each with its own copy of the app and its own
memory.

fastapi-rust removes the interpreter from the glue and serves all cores from one
process with shared memory. So the expected gain is largest on small, fast
endpoints like `plain-json`, where the glue is most of the work, and shrinks
when the handler's own work (a database query, for instance) dominates. The
numbers in `docs/benchmarks.md` are the claim; these paragraphs are only the
expectation.

## How to add a scenario

Steps that touch the request path (path parameters, query parameters, JSON
bodies, validation, ...) each add a scenario:

1. Add one `Scenario` to the `SCENARIOS` list in `benchmarks/run.py`: a name,
   the method and path, a one-line description, and, when needed, a body, its
   content type, and the expected status (for example 422 for invalid input).
2. Add one route with the same behavior to each app: `bench_fastapi_rust.rs`,
   `bench_axum.rs` and `fastapi/app.py`.
3. Re-run the script and commit the updated `docs/benchmarks.md`.

The equality check runs on the new scenario automatically. If an existing
scenario drops by more than 10% against the previous results, the pull
request explains or fixes it before merging; the diff of `docs/benchmarks.md`
shows the change.
