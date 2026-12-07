"""Reliability benchmark: how fastapi-rust and FastAPI behave when the input
is hostile and the load does not stop.

Run with `uv run --project benchmarks/fastapi python benchmarks/reliability.py`.
It starts the conformance app (`conformance/app.py` for FastAPI,
`src/bin/conformance.rs` for fastapi-rust) and runs four stages against each:

1. hostile requests: well-formed HTTP whose path, query, headers or body were
   damaged by a seeded generator. A server must answer every one, and never
   with a 5xx.
2. broken protocol: byte sequences that are not HTTP. A server may answer 4xx
   or close the connection; it must not answer 5xx, hang or die.
3. abandoned connections: clients that send part of a request and leave. The
   server must release every one of them.
4. soak: constant load on one route that succeeds and one that answers 422,
   while memory is sampled. Every answer must have the expected status, and
   memory must stop growing.

After each stage the app's ordinary requests are sent again; all must still
succeed. Results go to `docs/reliability.md` and, as JSON, to
`benchmarks/results/reliability.json`.
"""

from __future__ import annotations

import contextlib
import datetime
import json
import os
import random
import socket
import sys
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

import run as harness
from conformance import cases
from run import HOST, BenchmarkError, Scenario, Server

SEED = harness._env_number("RELIABILITY_SEED", 20261207)
HOSTILE_REQUESTS = harness._env_number("RELIABILITY_HOSTILE_REQUESTS", 20000)
ABANDONED_CONNECTIONS = harness._env_number("RELIABILITY_ABANDONED_CONNECTIONS", 2000)
SOAK_SECONDS = harness._env_number("RELIABILITY_SOAK_SECONDS", 60)
# One answer may take this long before the request counts as a timeout.
ANSWER_TIMEOUT_SECONDS = 10.0
# Workers of the server under test: one, so that memory and descriptors are
# those of a single process on both sides.
PARALLELISM = 1
FIRST_PORT = harness.FIRST_PORT + 500

CONFORMANCE_DIR = harness.BENCH_DIR / "conformance"
CONFORMANCE_BINARY = "conformance"
REPORT_PATH = Path(
    os.environ.get("RELIABILITY_REPORT_PATH") or harness.REPO_ROOT / "docs" / "reliability.md"
).resolve()
JSON_PATH = harness.RESULTS_DIR / "reliability.json"

APPS = ["fastapi-rust", "FastAPI"]


def server_command(app: str, port: int, binaries: dict[str, Path]) -> tuple[list[str], Path]:
    if app == "FastAPI":
        return (
            [
                sys.executable, "-m", "uvicorn", "app:app", "--host", HOST, "--port", str(port),
                "--loop", "uvloop", "--http", "httptools", "--no-access-log",
                "--workers", str(PARALLELISM),
            ],
            CONFORMANCE_DIR,
        )  # fmt: skip
    return (
        [str(binaries[CONFORMANCE_BINARY]), "--port", str(port), "--threads", str(PARALLELISM)],
        harness.BENCH_DIR,
    )


# --- One request over one connection --------------------------------------


@dataclass(frozen=True)
class Request:
    method: str
    target: bytes
    headers: tuple[tuple[bytes, bytes], ...] = ()
    body: bytes | None = None

    def encode(self) -> bytes:
        lines = [self.method.encode() + b" " + self.target + b" HTTP/1.1", b"Host: " + HOST.encode()]
        lines += [name + b": " + value for name, value in self.headers]
        if self.body is not None:
            lines.append(b"Content-Length: " + str(len(self.body)).encode())
        lines.append(b"Connection: close")
        return b"\r\n".join(lines) + b"\r\n\r\n" + (self.body or b"")


def exchange(port: int, payload: bytes) -> str:
    """Sends the bytes on a new connection and names what came back: the
    status code as text, `closed` (the server closed without answering),
    `timeout`, or `refused` (nothing listens any more)."""
    try:
        connection = socket.create_connection((HOST, port), timeout=ANSWER_TIMEOUT_SECONDS)
    except OSError:
        return "refused"
    with connection:
        try:
            with contextlib.suppress(BrokenPipeError, ConnectionResetError):
                connection.sendall(payload)
            head = b""
            while b"\r\n" not in head:
                chunk = connection.recv(4096)
                if not chunk:
                    return "closed"
                head += chunk
        except TimeoutError:
            return "timeout"
        except ConnectionResetError:
            return "closed"
    parts = head.split(b"\r\n", 1)[0].split()
    if len(parts) >= 2 and parts[0].startswith(b"HTTP/") and parts[1].isdigit():
        return parts[1].decode()
    return "garbage"


def from_case(case: dict[str, object]) -> Request:
    headers = tuple(
        (name.encode(), value.encode()) for name, value in (case.get("headers") or {}).items()
    )
    body = case.get("body")
    return Request(
        str(case["method"]),
        str(case["path"]).encode(),
        headers,
        None if body is None else str(body).encode(),
    )


# --- Stage 1: hostile requests -------------------------------------------


def random_json(rng: random.Random, depth: int = 0) -> object:
    kind = rng.randrange(9 if depth < 5 else 7)
    if kind == 0:
        return None
    if kind == 1:
        return rng.random() < 0.5
    if kind == 2:
        return rng.choice([0, -1, 2**31, 2**63, 2**64, -(2**63) - 1, 10**40, rng.randrange(10**6)])
    if kind == 3:
        return rng.choice([0.5, -0.0, 1e308, 5e-324, 1e-7, rng.uniform(-1e6, 1e6)])
    if kind in (4, 5, 6):
        length = rng.choice([0, 1, 5, 20, 21, 300])
        alphabet = rng.choice(["abc", "ñé", "👍🏽", "\u0000\u001f\"\\", "日本語 "])
        return "".join(rng.choice(alphabet) for _ in range(length))
    if kind == 7:
        return [random_json(rng, depth + 1) for _ in range(rng.randrange(5))]
    keys = ["name", "price", "tags", "quantity", "description", "extra", ""]
    return {rng.choice(keys): random_json(rng, depth + 1) for _ in range(rng.randrange(6))}


def percent_noise(rng: random.Random, length: int) -> bytes:
    """Random bytes, each percent-encoded, so the request line stays valid."""
    return b"".join(b"%%%02X" % rng.randrange(256) for _ in range(length))


def hostile(rng: random.Random, base: Request) -> Request:
    """One damaged copy of a request that the app understands."""
    kind = rng.randrange(10)
    body = base.body
    json_headers = ((b"Content-Type", b"application/json"),)
    if kind == 0 and body:
        start = rng.randrange(len(body))
        noise = bytes(rng.randrange(256) for _ in range(rng.randrange(1, 9)))
        return Request(base.method, base.target, base.headers, body[:start] + noise + body[start + 1 :])
    if kind == 1 and body:
        return Request(base.method, base.target, base.headers, body[: rng.randrange(len(body))])
    if kind == 2:
        value = json.dumps(random_json(rng), ensure_ascii=rng.random() < 0.5).encode()
        method = base.method if body is not None else "POST"
        return Request(method, base.target, json_headers, value)
    if kind == 3:
        depth = rng.choice([100, 1000, 10000, 100000])
        opener, closer = rng.choice([(b"[", b"]"), (b'{"a":', b"}")])
        value = opener * depth + (closer * depth if rng.random() < 0.5 else b"")
        return Request("POST", rng.choice([b"/items", b"/products"]), json_headers, value)
    if kind == 4:
        path = base.target.split(b"?", 1)[0]
        pairs = [
            rng.choice([b"q", b"skip", b"limit", b"ratio", b"x"]) + b"=" + percent_noise(rng, rng.randrange(6))
            for _ in range(rng.randrange(1, 6))
        ]
        return Request(base.method, path + b"?" + b"&".join(pairs), base.headers, body)
    if kind == 5:
        root = rng.choice([b"/items/", b"/users/", b"/orders/", b"/flags/"])
        return Request(base.method, root + percent_noise(rng, rng.randrange(1, 9)), base.headers, body)
    if kind == 6:
        value = bytes(rng.choice(b"abc=;, \t\"%\x80\xff\xc3\xa9") for _ in range(rng.randrange(40)))
        name = rng.choice([b"X-Token", b"Cookie", b"Content-Type", b"X-Trace", b"Accept"])
        return Request(base.method, base.target, (*base.headers, (name, value.strip())), body)
    if kind == 7:
        size = rng.choice([64 * 1024, 1024 * 1024, 3 * 1024 * 1024]) if rng.random() < 0.05 else 4096
        value = b'{"name":"' + b"x" * size + b'","price":1}'
        return Request("POST", rng.choice([b"/items", b"/products"]), json_headers, value)
    if kind == 8:
        method = rng.choice(["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "FOO"])
        return Request(method, base.target, base.headers, body)
    headers = tuple((b"X-Pad-%d" % index, b"v" * rng.choice([1, 100, 1000])) for index in range(rng.choice([1, 20, 80])))
    return Request(base.method, base.target, base.headers + headers, body)


def hostile_stage(port: int, bases: list[Request]) -> dict[str, int]:
    rng = random.Random(SEED)
    outcomes: dict[str, int] = {}
    for _ in range(HOSTILE_REQUESTS):
        outcome = exchange(port, hostile(rng, rng.choice(bases)).encode())
        outcomes[outcome] = outcomes.get(outcome, 0) + 1
    return outcomes


# --- Stage 2: broken protocol -------------------------------------------

BROKEN = [
    ("lowercase method and no target", b"get\r\n\r\n"),
    ("no HTTP version", b"GET /\r\n\r\n"),
    ("unknown HTTP version", b"GET / HTTP/9.9\r\nHost: x\r\n\r\n"),
    ("binary garbage", bytes(range(256)) * 4),
    ("space in the target", b"GET /items/1 2 HTTP/1.1\r\nHost: x\r\n\r\n"),
    ("NUL in the target", b"GET /items/\x00 HTTP/1.1\r\nHost: x\r\n\r\n"),
    ("header without a colon", b"GET / HTTP/1.1\r\nHost x\r\n\r\n"),
    ("NUL in a header value", b"GET /me HTTP/1.1\r\nHost: x\r\nX-Token: a\x00b\r\n\r\n"),
    ("bare LF line endings", b"GET / HTTP/1.1\nHost: x\n\n"),
    ("target of 100 kB", b"GET /" + b"a" * 100_000 + b" HTTP/1.1\r\nHost: x\r\n\r\n"),
    ("header of 100 kB", b"GET / HTTP/1.1\r\nHost: x\r\nX-Big: " + b"a" * 100_000 + b"\r\n\r\n"),
    ("2000 headers", b"GET / HTTP/1.1\r\nHost: x\r\n" + b"X-H: v\r\n" * 2000 + b"\r\n"),
    ("negative Content-Length", b"POST /items HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n{}"),
    ("text Content-Length", b"POST /items HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n{}"),
    ("two Content-Length values", b"POST /items HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nContent-Length: 5\r\n\r\n{}"),
    ("invalid chunk size", b"POST /items HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n{}\r\n0\r\n\r\n"),
    ("unknown transfer encoding", b"POST /items HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: bogus\r\n\r\n{}"),
    ("TLS client hello", b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03" + b"\x00" * 64),
    ("HTTP/2 preface", b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"),
]  # fmt: skip


def broken_stage(port: int) -> list[tuple[str, str]]:
    return [(name, exchange(port, payload)) for name, payload in BROKEN]


# --- Stage 3: abandoned connections --------------------------------------

ABANDONED = [
    b"GET /items/1 HTTP/1.1\r\nHost: x\r\n",
    b"POST /items HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n{\"name\":",
    b"POST /items HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"nam",
    b"GET",
    b"",
]


def open_descriptors(root: int) -> int:
    total = 0
    for pid in harness.process_tree(root):
        with contextlib.suppress(OSError):
            total += len(os.listdir(f"/proc/{pid}/fd"))
    return total


def abandoned_stage(server: Server) -> dict[str, int]:
    """Half of the connections are closed politely, half are reset."""
    before = open_descriptors(server.process.pid)
    for index in range(ABANDONED_CONNECTIONS):
        with contextlib.suppress(OSError), socket.create_connection((HOST, server.port), timeout=5) as connection:
            connection.sendall(ABANDONED[index % len(ABANDONED)])
            if index % 2:
                # SO_LINGER with a zero timeout makes close() send a reset.
                connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, b"\x01\x00\x00\x00\x00\x00\x00\x00")
    after = before
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        after = open_descriptors(server.process.pid)
        if after <= before:
            break
        time.sleep(0.2)
    return {"descriptors_before": before, "descriptors_after": after}


# --- Stage 4: soak -------------------------------------------------------

SOAK = [
    Scenario("soak-ok", "GET", "/catalog?q=rust&limit=25", "a request that succeeds"),
    Scenario("soak-422", "GET", "/catalog?q=&limit=0", "a request that fails validation", expected_status=422),
    Scenario("soak-404", "GET", "/orders/101", "a request the handler answers with an error", expected_status=404),
]


@dataclass
class Soak:
    scenario: str
    requests: int = 0
    unexpected_statuses: int = 0
    transport_errors: int = 0
    requests_per_second: float = 0.0
    p99_ms: float = 0.0
    memory_early_bytes: int = 0
    memory_end_bytes: int = 0


def soak_stage(server: Server, oha: str) -> list[Soak]:
    results = []
    for scenario in SOAK:
        output = harness.RESULTS_DIR / f"{server.label}-{scenario.name}.json"
        samples: list[int] = []
        process = harness.subprocess.Popen(
            harness.oha_command(oha, scenario, server.port, SOAK_SECONDS, output),
            stdout=harness.subprocess.DEVNULL,
            stderr=harness.subprocess.DEVNULL,
        )
        try:
            deadline = time.monotonic() + SOAK_SECONDS + 30
            while process.poll() is None:
                if time.monotonic() > deadline:
                    raise BenchmarkError(f"{server.label}: oha did not finish the soak run")
                samples.append(harness.tree_resident_bytes(server.process.pid))
                time.sleep(0.5)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        if process.returncode != 0:
            raise BenchmarkError(f"{server.label}: oha failed with exit code {process.returncode}")
        report = json.loads(output.read_text())
        statuses = {int(code): count for code, count in (report.get("statusCodeDistribution") or {}).items()}
        errors = sum((report.get("errorDistribution") or {}).values())
        # The early sample is taken after a fifth of the run, when buffers
        # and connection state have reached their working size.
        early = samples[len(samples) // 5] if samples else 0
        results.append(
            Soak(
                scenario=scenario.name,
                requests=sum(statuses.values()),
                unexpected_statuses=sum(n for code, n in statuses.items() if code != scenario.expected_status),
                transport_errors=errors,
                requests_per_second=report["summary"]["requestsPerSec"],
                p99_ms=report["latencyPercentiles"]["p99"] * 1000,
                memory_early_bytes=early,
                memory_end_bytes=samples[-1] if samples else 0,
            )
        )
    return results


# --- The run -------------------------------------------------------------


@dataclass
class Result:
    app: str
    hostile: dict[str, int] = field(default_factory=dict)
    broken: list[tuple[str, str]] = field(default_factory=list)
    abandoned: dict[str, int] = field(default_factory=dict)
    soak: list[Soak] = field(default_factory=list)
    # Ordinary requests answered wrongly after each stage, by stage name.
    health: dict[str, int] = field(default_factory=dict)
    survived: bool = True


def healthy(port: int, ordinary: list[Request]) -> int:
    """How many of the app's ordinary requests are not answered 2xx."""
    return sum(1 for request in ordinary if not exchange(port, request.encode()).startswith("2"))


def measure(app: str, port: int, binaries: dict[str, Path], oha: str) -> Result:
    all_cases = cases.build()
    bases = [from_case(case) for case in all_cases]
    ordinary = [from_case(case) for case in all_cases if str(case["name"]).startswith("ok-")]
    command, cwd = server_command(app, port, binaries)
    result = Result(app)
    with Server(f"reliability-{app}", port, command, cwd) as server:
        server.wait_until_ready(Scenario("ready", "GET", "/", ""))
        print(f"{app}: hostile requests", flush=True)
        result.hostile = hostile_stage(port, bases)
        result.health["hostile"] = healthy(port, ordinary)
        print(f"{app}: broken protocol", flush=True)
        result.broken = broken_stage(port)
        result.health["broken"] = healthy(port, ordinary)
        print(f"{app}: abandoned connections", flush=True)
        result.abandoned = abandoned_stage(server)
        result.health["abandoned"] = healthy(port, ordinary)
        print(f"{app}: soak", flush=True)
        result.soak = soak_stage(server, oha)
        result.health["soak"] = healthy(port, ordinary)
        result.survived = server.process.poll() is None
    return result


def megabytes(count: int) -> str:
    return f"{count / (1024 * 1024):.1f}"


def server_errors(outcomes: dict[str, int]) -> int:
    return sum(count for outcome, count in outcomes.items() if outcome.startswith("5"))


def report(results: list[Result], oha: str) -> str:
    out = [
        "# Reliability",
        "",
        "Generated by `benchmarks/reliability.py`; do not edit by hand. The method is in",
        "the docstring of that script and in the reliability section of the `README.md`.",
        "",
        f"Run on {datetime.datetime.now(datetime.UTC):%Y-%m-%d}, seed {SEED}, one server process per app.",
        "",
        harness.environment_tables(oha),
        "",
        "## Hostile requests",
        "",
        f"{HOSTILE_REQUESTS} damaged requests, each on its own connection. A 5xx, a timeout or a",
        "connection closed without an answer is a failure of the server.",
        "",
        "| App | 2xx | 3xx | 4xx | 5xx | Closed without answer | Timeout | Ordinary requests failing afterwards |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for result in results:
        by_class = {digit: 0 for digit in "2345"}
        for outcome, count in result.hostile.items():
            if outcome[0] in by_class and outcome.isdigit():
                by_class[outcome[0]] += count
        out.append(
            f"| {result.app} | {by_class['2']} | {by_class['3']} | {by_class['4']} | {by_class['5']} "
            f"| {result.hostile.get('closed', 0)} | {result.hostile.get('timeout', 0)} | {result.health['hostile']} |"
        )
    out += ["", "Status codes received:", ""]
    for result in results:
        codes = ", ".join(f"{code}: {count}" for code, count in sorted(result.hostile.items()))
        out.append(f"- {result.app}: {codes}")
    out += [
        "",
        "## Broken protocol",
        "",
        "Bytes that are not HTTP. `closed` means the server closed the connection without answering,",
        "which is a valid reaction; a 5xx or a timeout is not.",
        "",
        "| Input | " + " | ".join(result.app for result in results) + " |",
        "|---|" + "---|" * len(results),
    ]
    for index, (name, _) in enumerate(BROKEN):
        out.append(f"| {name} | " + " | ".join(result.broken[index][1] for result in results) + " |")
    out += [
        "",
        "## Abandoned connections",
        "",
        f"{ABANDONED_CONNECTIONS} clients send part of a request and leave, half of them with a reset.",
        "",
        "| App | Open descriptors before | Open descriptors after | Ordinary requests failing afterwards |",
        "|---|---|---|---|",
    ]
    for result in results:
        out.append(
            f"| {result.app} | {result.abandoned['descriptors_before']} | {result.abandoned['descriptors_after']} "
            f"| {result.health['abandoned']} |"
        )
    out += [
        "",
        "## Soak",
        "",
        f"{SOAK_SECONDS} s of constant load per route with {harness.CONNECTIONS} connections. Memory is the resident",
        "set of the server: after a fifth of the run, and at its end.",
        "",
        "| App | Route | Requests | Wrong status | Transport errors | Requests/s | p99 (ms) | Memory early (MB) | Memory end (MB) |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    for result in results:
        for soak in result.soak:
            scenario = next(s for s in SOAK if s.name == soak.scenario)
            out.append(
                f"| {result.app} | `{scenario.method} {scenario.path}` ({scenario.expected_status}) | {soak.requests} "
                f"| {soak.unexpected_statuses} | {soak.transport_errors} | {soak.requests_per_second:,.0f} "
                f"| {soak.p99_ms:.2f} | {megabytes(soak.memory_early_bytes)} | {megabytes(soak.memory_end_bytes)} |"
            )
    out += ["", "## Summary", "", "| App | Server errors (5xx) | Timeouts | Process survived |", "|---|---|---|---|"]
    for result in results:
        broken_5xx = sum(1 for _, outcome in result.broken if outcome.startswith("5"))
        timeouts = result.hostile.get("timeout", 0) + sum(1 for _, outcome in result.broken if outcome == "timeout")
        out.append(
            f"| {result.app} | {server_errors(result.hostile) + broken_5xx} | {timeouts} "
            f"| {'yes' if result.survived else 'no'} |"
        )
    return "\n".join(out) + "\n"


def main() -> int:
    try:
        oha = harness.find_oha()
        harness.RESULTS_DIR.mkdir(exist_ok=True)
        binaries = harness.build_rust_servers()
        ports = harness.PortAllocator(FIRST_PORT)
        results = [measure(app, ports.take(), binaries, oha) for app in APPS]
        JSON_PATH.write_text(json.dumps([asdict(result) for result in results], indent=2) + "\n")
        REPORT_PATH.write_text(report(results, oha))
        print(f"Wrote {REPORT_PATH}", flush=True)
    except BenchmarkError as error:
        print(f"\nerror: {error}", file=sys.stderr)
        return 1
    finally:
        harness.kill_leftover_processes()
    return 0


if __name__ == "__main__":
    sys.exit(main())
