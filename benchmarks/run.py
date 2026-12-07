"""Run every benchmark scenario against fastapi-rust, plain axum and FastAPI.

Run it from the repository root:

    uv run --project benchmarks/fastapi python benchmarks/run.py

It builds the Rust servers, checks that the three apps answer every scenario
identically, measures each scenario in two modes (one core, all cores), and
rewrites ``docs/benchmarks.md``. Raw ``oha`` output goes to
``benchmarks/results/``. Any failure stops the run with a message and leaves
``docs/benchmarks.md`` untouched; a partial or zero result is never written.

Only the Python standard library is used, and the memory sampling and the
process cleanup read ``/proc``, so the harness runs on Linux. Its own tests
are in ``test_run.py``:

    uv run --project benchmarks/fastapi python -m unittest discover -s benchmarks -v

Adding a scenario: append one ``Scenario`` to ``SCENARIOS`` and add one route
with the same behavior to ``src/bin/bench_fastapi_rust.rs``,
``src/bin/bench_axum.rs`` and ``fastapi/app.py``.
"""

from __future__ import annotations

import contextlib
import datetime
import http.client
import importlib.metadata
import json
import os
import platform
import shutil
import signal
import socket
import subprocess
import sys
import time
import tomllib
from dataclasses import dataclass, field
from pathlib import Path


def _env_number(name: str, default: int) -> int:
    """Reads a positive integer setting from the environment."""
    raw = os.environ.get(name)
    if raw is None:
        return default
    try:
        value = int(raw)
    except ValueError:
        sys.exit(f"error: {name} must be a whole number, got {raw!r}")
    if value <= 0:
        sys.exit(f"error: {name} must be positive, got {value}")
    return value


# Measurement settings. Override them through the environment for a quick
# smoke run, for example BENCH_WARMUP_SECONDS=1 BENCH_DURATION_SECONDS=2.
WARMUP_SECONDS = _env_number("BENCH_WARMUP_SECONDS", 3)
DURATION_SECONDS = _env_number("BENCH_DURATION_SECONDS", 10)
CONNECTIONS = _env_number("BENCH_CONNECTIONS", 64)
# Each server start takes the next port from here, so a server that is still
# shutting down never collides with the next one.
FIRST_PORT = _env_number("BENCH_FIRST_PORT", 18000)

STARTUP_TIMEOUT_SECONDS = 30.0
STOP_TIMEOUT_SECONDS = 10.0
# How long `oha` waits for one connection, and then for one response, before
# counting it as an error. Without it a server that stops answering makes
# `oha` wait forever.
REQUEST_TIMEOUT_SECONDS = 5
# Extra time `oha` gets, beyond the run and the two timeouts above, to write
# its report and exit; past it, `oha` is killed and the run fails.
OHA_EXIT_GRACE_SECONDS = 10
MEMORY_SAMPLE_INTERVAL_SECONDS = 0.1
HOST = "127.0.0.1"

REPO_ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = REPO_ROOT / "benchmarks"
FASTAPI_DIR = BENCH_DIR / "fastapi"
RESULTS_DIR = BENCH_DIR / "results"
DEFAULT_REPORT = Path("docs") / "benchmarks.md"
# BENCH_REPORT_PATH sends the report elsewhere, so that a smoke run does not
# overwrite the committed results.
REPORT_PATH = Path(os.environ.get("BENCH_REPORT_PATH") or REPO_ROOT / DEFAULT_REPORT).resolve()


class BenchmarkError(Exception):
    """A failure that makes the results meaningless; the run stops on it."""


@dataclass(frozen=True)
class Scenario:
    """One request shape, served identically by the three apps."""

    name: str
    method: str
    path: str
    description: str
    body: bytes | None = None
    content_type: str | None = None
    # The status every response must have. A scenario that measures an error
    # path (an invalid body answered with 422) sets it; any other status, or
    # any connection error, fails the run.
    expected_status: int = 200
    # Request headers sent with every request, in order, as (name, value).
    headers: tuple[tuple[str, str], ...] = ()


SCENARIOS = [
    Scenario(
        name="plain-json",
        method="GET",
        path="/",
        description='`GET /` returning `{"message":"Hello World"}`.',
    ),
    Scenario(
        name="path-param",
        method="GET",
        path="/items/42",
        description=(
            "`GET /items/42` returning `{\"item_id\":42}`: one path parameter, "
            "read and validated as an unsigned 32-bit integer (`Path<u32>` in "
            "fastapi-rust and `axum`, `item_id: int` in FastAPI)."
        ),
    ),
    Scenario(
        name="query-params",
        method="GET",
        path="/search?q=rust&limit=25",
        description=(
            "`GET /search?q=rust&limit=25` returning "
            "`{\"q\":\"rust\",\"skip\":0,\"limit\":25}`: three query parameters, "
            "`q` required, `skip` and `limit` with defaults 0 and 10 (`Query<T>` in "
            "fastapi-rust, `Query<HashMap<String, String>>` converted by hand in `axum`, "
            "`q: str, skip: int = 0, limit: int = 10` in FastAPI)."
        ),
    ),
    Scenario(
        name="json-body",
        method="POST",
        path="/items",
        body=b'{"name":"Widget","price":9.99,"tags":["a","b"]}',
        content_type="application/json",
        description=(
            '`POST /items` with `{"name":"Widget","price":9.99,"tags":["a","b"]}`, '
            "returning the same object: a JSON body deserialized into a struct and "
            "serialized back (`Json<Item>` in fastapi-rust and `axum`, a pydantic `Item` "
            "model as body and return value in FastAPI)."
        ),
    ),
    Scenario(
        name="response-model",
        method="GET",
        path="/users/7",
        description=(
            '`GET /users/7` returning `{"id":7,"name":"Ada Lovelace",'
            '"email":"ada@example.com","tags":["admin","math"]}`: a stored user '
            "that also holds a password, answered through a response model that "
            "leaves the password out (a `User` struct built from the record and "
            "answered as `Json<User>` in fastapi-rust and `axum`, a dict filtered by "
            "`response_model=User` in FastAPI)."
        ),
    ),
    Scenario(
        name="headers-cookies",
        method="GET",
        path="/me",
        headers=(("X-Token", "secret"), ("Cookie", "session=abc123; theme=dark")),
        description=(
            "`GET /me` with `X-Token: secret` and `Cookie: session=abc123; theme=dark`, "
            "returning `{\"token\":\"secret\",\"session\":\"abc123\",\"theme\":\"dark\"}`: "
            "one required header and two required cookies (`Header<T>` and `Cookie<T>` "
            "in fastapi-rust, the header and the `Cookie` lines read by hand in `axum`, "
            "`Header()` and `Cookie()` parameters in FastAPI)."
        ),
    ),
    Scenario(
        name="validation",
        method="GET",
        path="/catalog?q=rust&limit=25",
        description=(
            "`GET /catalog?q=rust&limit=25` returning `{\"q\":\"rust\",\"limit\":25}`: "
            "two constrained query parameters, `q` required with 1 to 50 characters, "
            "`limit` from 1 to 100 with default 10 (`Field` constraints in fastapi-rust, "
            "the same checks written by hand in `axum`, "
            "`Query(min_length=1, max_length=50)` and `Query(ge=1, le=100)` in FastAPI)."
        ),
    ),
    Scenario(
        name="http-error",
        method="GET",
        path="/orders/101",
        expected_status=404,
        description=(
            "`GET /orders/101` answered with 404 and `{\"detail\":\"Order not found\"}`: "
            "the handler refuses the request with an HTTP error (`Err(StatusError::<404>)` "
            "in fastapi-rust, a status and a JSON body returned by hand in `axum`, "
            "`raise HTTPException(status_code=404)` in FastAPI)."
        ),
    ),
]


@dataclass(frozen=True)
class Mode:
    """How much of the machine each server may use."""

    name: str
    description: str
    # Runtime threads for the Rust servers, `uvicorn` workers for FastAPI.
    parallelism: int


CPU_COUNT = os.process_cpu_count() or 1
MODES = [
    Mode("single-core", "one runtime thread, one `uvicorn` worker", 1),
    Mode(
        "all-cores",
        f"{CPU_COUNT} runtime threads, {CPU_COUNT} `uvicorn` workers",
        CPU_COUNT,
    ),
]


@dataclass(frozen=True)
class App:
    """A benchmark server and how to start it."""

    name: str

    def command(
        self, port: int, parallelism: int, binaries: dict[str, Path]
    ) -> tuple[list[str], Path]:
        """Returns the command line and working directory of the server.

        `binaries` maps each Rust binary name to the path cargo built it at.
        """
        if self.name == "FastAPI":
            # `sys.executable` is the Python of the `uv` project this script
            # runs in, so `uvicorn` comes from the same locked environment.
            return (
                [
                    sys.executable,
                    "-m",
                    "uvicorn",
                    "app:app",
                    "--host",
                    HOST,
                    "--port",
                    str(port),
                    "--loop",
                    "uvloop",
                    "--http",
                    "httptools",
                    "--no-access-log",
                    "--workers",
                    str(parallelism),
                ],
                FASTAPI_DIR,
            )
        binary = binaries[RUST_BINARIES[self.name]]
        return (
            [str(binary), "--port", str(port), "--threads", str(parallelism)],
            BENCH_DIR,
        )


APPS = [App("fastapi-rust"), App("axum"), App("FastAPI")]
BASELINE_APP = "FastAPI"
RUST_BINARIES = {"fastapi-rust": "bench-fastapi-rust", "axum": "bench-axum"}
# Every scenario answers JSON, error scenarios included (FastAPI's 422 body
# is JSON too).
JSON_MEDIA_TYPE = "application/json"


@dataclass(frozen=True)
class Response:
    """One answer as received: the status, the media type of its
    `Content-Type` header (without parameters such as `charset`), the body."""

    status: int
    media_type: str
    body: bytes


@dataclass(frozen=True)
class Answer:
    """What the equality check compares: the status, the media type and the
    JSON body in the type-strict form of `strict_json`."""

    status: int
    media_type: str
    json: object
    # The body as text, for error messages only.
    text: str = field(compare=False)

    def describe(self) -> str:
        return f"status {self.status}, {self.media_type}, body {self.text}"


@dataclass(frozen=True)
class Measurement:
    """The numbers reported for one app in one scenario and mode."""

    requests_per_second: float
    p50_ms: float
    p99_ms: float
    max_ms: float
    peak_memory_bytes: int
    startup_ms: float


# --- Servers -------------------------------------------------------------


class Server:
    """A running benchmark server, started in its own process group so that
    stopping it also stops every worker it forked."""

    def __init__(self, label: str, port: int, command: list[str], cwd: Path) -> None:
        self.port = port
        self.label = label
        self.log_path = RESULTS_DIR / f"{label}.log"
        ensure_port_free(port)
        self._log = self.log_path.open("wb")
        self.started_at = time.perf_counter()
        try:
            self.process = subprocess.Popen(
                command,
                cwd=cwd,
                stdin=subprocess.DEVNULL,
                stdout=self._log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        except OSError as error:
            self._log.close()
            raise BenchmarkError(f"{label}: cannot start {command[0]}: {error}") from None
        SERVER_GROUPS.add(self.process.pid)

    def wait_until_ready(self, scenario: Scenario) -> tuple[float, Response]:
        """Waits for the first answer and returns the startup time in
        milliseconds together with that answer."""
        deadline = self.started_at + STARTUP_TIMEOUT_SECONDS
        while True:
            self.check_alive()
            try:
                response = send(scenario, self.port)
            except (OSError, http.client.HTTPException):
                if time.perf_counter() > deadline:
                    raise BenchmarkError(
                        f"{self.label}: no answer on port {self.port} after "
                        f"{STARTUP_TIMEOUT_SECONDS:.0f} s.\n{self.log_tail()}"
                    ) from None
                time.sleep(0.002)
                continue
            startup_ms = (time.perf_counter() - self.started_at) * 1000
            # The port was free a moment ago, but if our server died while
            # another process took the port, that process answered. Check
            # again that ours is the one running.
            self.check_alive()
            return startup_ms, response

    def check_alive(self) -> None:
        """Fails if the server process has exited."""
        code = self.process.poll()
        if code is not None:
            raise BenchmarkError(
                f"{self.label}: the server exited with code {code}.\n{self.log_tail()}"
            )

    def log_tail(self, lines: int = 15) -> str:
        """The last lines of the server's output, for error messages."""
        self._log.flush()
        text = self.log_path.read_text(errors="replace").splitlines()[-lines:]
        if not text:
            return f"(the server printed nothing; log: {self.log_path})"
        body = "\n".join(f"    {line}" for line in text)
        return f"Server output ({self.log_path}):\n{body}"

    def stop(self) -> None:
        """Stops the whole process group: SIGTERM first, so that the server
        can shut down cleanly, then SIGKILL.

        The SIGKILL is sent in all cases: when the server ignores SIGTERM, and
        when another interrupt (a second Ctrl-C, a SIGTERM to this script)
        cuts the polite wait short.
        """
        try:
            self._signal_group(signal.SIGTERM)
            self.process.wait(STOP_TIMEOUT_SECONDS)
        except subprocess.TimeoutExpired:
            pass
        finally:
            with interrupts_deferred():
                # A worker can outlive the process that started it, and any
                # of them can ignore SIGTERM; the group id stays valid while
                # any member is alive.
                self._signal_group(signal.SIGKILL)
                with contextlib.suppress(subprocess.TimeoutExpired):
                    self.process.wait(STOP_TIMEOUT_SECONDS)
                SERVER_GROUPS.discard(self.process.pid)
                self._log.close()

    def _signal_group(self, sig: signal.Signals) -> None:
        try:
            os.killpg(self.process.pid, sig)
        except ProcessLookupError:
            pass

    def __enter__(self) -> Server:
        return self

    def __exit__(self, *exc: object) -> None:
        self.stop()


def ensure_port_free(port: int) -> None:
    """Fails if another process listens on `port`.

    Without this check, a server that cannot bind would exit while the
    process already on the port answered in its place, and the run would
    measure the wrong program.
    """
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        # The servers set SO_REUSEADDR too, so connections left in TIME_WAIT
        # by a previous run do not count as "in use"; a listener does.
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind((HOST, port))
        except OSError as error:
            raise BenchmarkError(
                f"port {port} on {HOST} is already in use ({error.strerror}). "
                "Stop the process using it, or choose other ports with "
                "BENCH_FIRST_PORT."
            ) from None


def send(scenario: Scenario, port: int) -> Response:
    """Sends the scenario's request once and returns the answer as received."""
    connection = http.client.HTTPConnection(HOST, port, timeout=2)
    try:
        headers = {}
        if scenario.content_type is not None:
            headers["Content-Type"] = scenario.content_type
        for name, value in scenario.headers:
            headers[name] = value
        connection.request(scenario.method, scenario.path, scenario.body, headers)
        answer = connection.getresponse()
        body = answer.read()
        content_type = answer.getheader("Content-Type") or ""
    finally:
        connection.close()
    media_type = content_type.split(";", 1)[0].strip().lower()
    return Response(answer.status, media_type, body)


def strict_json(raw: bytes) -> object:
    """Parses a JSON body into a value whose `==` is type-strict.

    Python's `==` says `True == 1 == 1.0`, which would let an app answering
    `true` pass for one answering `1`. Here every value is paired with its
    JSON type, and integers are told apart from numbers written with a
    fraction or exponent, as they are in the text. `NaN` and `Infinity` are
    not JSON and are rejected. Object key order does not matter.

    Raises `ValueError` when `raw` is not valid JSON.
    """

    def reject(constant: str) -> object:
        raise ValueError(f"{constant} is not valid JSON")

    return _typed(json.loads(raw, parse_constant=reject))


def _typed(value: object) -> object:
    match value:
        # `bool` first: in Python, `True` is also an `int`.
        case bool():
            return ("boolean", value)
        case int():
            return ("integer", value)
        case float():
            return ("float", value)
        case str():
            return ("string", value)
        case None:
            return ("null", None)
        case list():
            return ("array", [_typed(item) for item in value])
        case dict():
            return ("object", {key: _typed(item) for key, item in value.items()})
    raise TypeError(f"not a JSON value: {value!r}")


def json_answer(response: Response, label: str) -> Answer:
    """Turns a response into the `Answer` the equality check compares.

    Fails when the response is not JSON: a scenario that answers HTML from
    all three apps must not pass as "identical JSON".
    """
    text = response.body.decode(errors="replace")
    if response.media_type != JSON_MEDIA_TYPE:
        raise BenchmarkError(
            f"{label}: answered with Content-Type {response.media_type or '(none)'!r}, "
            f"expected {JSON_MEDIA_TYPE!r}. Body: {text[:200]}"
        )
    try:
        value = strict_json(response.body)
    except ValueError as error:
        raise BenchmarkError(
            f"{label}: the body is not valid JSON ({error}). Body: {text[:200]}"
        ) from None
    return Answer(response.status, response.media_type, value, text)


class PortAllocator:
    """Hands out a fresh port for every server start."""

    def __init__(self, first: int) -> None:
        self._next = first

    def take(self) -> int:
        port = self._next
        if port > 65535:
            raise BenchmarkError("ran out of ports; lower BENCH_FIRST_PORT")
        self._next += 1
        return port


# --- Processes -----------------------------------------------------------

# Process groups of the servers started and not yet stopped. Each server is
# the leader of its own group, so the group id is the server's pid.
SERVER_GROUPS: set[int] = set()


@contextlib.contextmanager
def interrupts_deferred():
    """Holds SIGINT and SIGTERM back until the block ends.

    Cleanup code runs inside it so that a further Ctrl-C cannot stop it
    halfway and leave processes behind; a signal that arrives meanwhile is
    delivered when the block exits. Never start a process inside it: a child
    inherits the blocked signals.
    """
    held = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT, signal.SIGTERM})
    try:
        yield
    finally:
        signal.pthread_sigmask(signal.SIG_SETMASK, held)


def all_processes() -> dict[int, tuple[int, int]]:
    """Every process on the machine: pid to (parent pid, process group id)."""
    processes = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        try:
            stat = Path(f"/proc/{entry}/stat").read_text()
        except OSError:
            continue
        # The command name in field 2 may contain spaces and parentheses; the
        # fields after its closing parenthesis are fixed: state, parent pid,
        # process group.
        fields = stat.rsplit(")", 1)[1].split()
        processes[int(entry)] = (int(fields[1]), int(fields[2]))
    return processes


def kill_leftover_processes() -> None:
    """Kills every process this script started that is still running.

    `Server.stop` and `run_oha` already clean up after themselves; this is
    the last line of defense when the script ends. It also covers a process
    that an interrupt hit between its start and the moment the script kept
    its pid.
    """
    targets = set(SERVER_GROUPS)
    me = os.getpid()
    for pid, (parent, group) in all_processes().items():
        if parent == me:
            # A server leads its own group; `oha` and `cargo` share ours.
            if group == pid:
                targets.add(pid)
            else:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, signal.SIGKILL)
    for group in targets:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(group, signal.SIGKILL)
    SERVER_GROUPS.clear()


# --- Memory --------------------------------------------------------------


def process_tree(root: int) -> list[int]:
    """The pids of `root` and all of its descendants, read from /proc."""
    children: dict[int, list[int]] = {}
    for pid, (parent, _) in all_processes().items():
        children.setdefault(parent, []).append(pid)
    tree, stack = [], [root]
    while stack:
        pid = stack.pop()
        tree.append(pid)
        stack.extend(children.get(pid, []))
    return tree


def resident_bytes(pid: int) -> int:
    """Resident set size of one process; 0 if it has already exited."""
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1]) * 1024
    except OSError:
        pass
    return 0


def tree_resident_bytes(root: int) -> int:
    return sum(resident_bytes(pid) for pid in process_tree(root))


# --- Load generation -----------------------------------------------------


def find_oha() -> str:
    candidates = [os.environ.get("OHA"), shutil.which("oha"), str(Path.home() / ".cargo/bin/oha")]
    for candidate in candidates:
        if candidate and Path(candidate).is_file() and os.access(candidate, os.X_OK):
            return candidate
    raise BenchmarkError(
        "`oha` was not found on PATH nor in ~/.cargo/bin. Install it with "
        "`cargo install oha`, or point the OHA variable at the binary."
    )


def oha_command(oha: str, scenario: Scenario, port: int, seconds: int, output: Path) -> list[str]:
    command = [
        oha,
        "-z",
        f"{seconds}s",
        "-c",
        str(CONNECTIONS),
        # Without -w, requests still in flight at the deadline are counted as
        # errors ("aborted due to deadline").
        "-w",
        # A request that gets no response in time is reported as a "timeout"
        # error, which fails the run; without -t, `oha` would wait forever.
        "-t",
        f"{REQUEST_TIMEOUT_SECONDS}s",
        "--connect-timeout",
        f"{REQUEST_TIMEOUT_SECONDS}s",
        "--no-tui",
        "--output-format",
        "json",
        "-o",
        str(output),
        "-m",
        scenario.method,
    ]
    if scenario.body is not None:
        command += ["-d", scenario.body.decode()]
    if scenario.content_type is not None:
        command += ["-T", scenario.content_type]
    for name, value in scenario.headers:
        command += ["-H", f"{name}: {value}"]
    return command + [f"http://{HOST}:{port}{scenario.path}"]


def run_oha(
    server: Server, scenario: Scenario, oha: str, seconds: int, output: Path
) -> tuple[dict, int]:
    """Runs `oha` against the server, sampling the server's memory while it
    runs. Returns the parsed `oha` report and the peak memory in bytes.

    `oha` gets a deadline: the run, a connection timeout and a request
    timeout for the requests still in flight at the end, and a grace period.
    Past it, `oha` is killed and the run fails.
    """
    limit = seconds + 2 * REQUEST_TIMEOUT_SECONDS + OHA_EXIT_GRACE_SECONDS
    process = subprocess.Popen(
        oha_command(oha, scenario, server.port, seconds, output),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    deadline = time.monotonic() + limit
    peak = 0
    stderr = b""
    try:
        while process.poll() is None:
            if time.monotonic() > deadline:
                raise BenchmarkError(
                    f"{server.label}: oha did not finish a {seconds} s run within "
                    f"{limit} s and was stopped; the server may have stopped answering."
                )
            peak = max(peak, tree_resident_bytes(server.process.pid))
            time.sleep(MEMORY_SAMPLE_INTERVAL_SECONDS)
    finally:
        with interrupts_deferred():
            if process.poll() is None:
                process.kill()
            with contextlib.suppress(subprocess.TimeoutExpired):
                _, stderr = process.communicate(timeout=STOP_TIMEOUT_SECONDS)
    if process.returncode != 0:
        raise BenchmarkError(
            f"{server.label}: oha failed with exit code {process.returncode}: "
            f"{stderr.decode(errors='replace').strip()}"
        )
    server.check_alive()
    report = json.loads(output.read_text())
    check_oha_report(report, scenario, server.label)
    return report, peak


def check_oha_report(report: dict, scenario: Scenario, label: str) -> None:
    """Fails on any connection error, any unexpected status, or no requests.

    `oha` exits with 0 even when every request failed, so its report has to
    be read.
    """
    errors = report.get("errorDistribution") or {}
    if errors:
        raise BenchmarkError(f"{label}: oha reported errors: {errors}")
    statuses = report.get("statusCodeDistribution") or {}
    if not statuses:
        raise BenchmarkError(f"{label}: oha completed no requests")
    if any(int(code) != scenario.expected_status for code in statuses):
        raise BenchmarkError(
            f"{label}: expected every response to have status "
            f"{scenario.expected_status}, got {statuses}"
        )


# --- Runs ----------------------------------------------------------------


def build_rust_servers() -> dict[str, Path]:
    """Builds the Rust servers and returns where cargo put each binary.

    The paths come from cargo's own build messages, so they follow
    `CARGO_TARGET_DIR` and any other cargo configuration; a binary left over
    in another directory is never run by mistake.
    """
    print("Building the Rust servers (release)...", flush=True)
    result = subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--manifest-path",
            str(BENCH_DIR / "Cargo.toml"),
            # JSON messages on stdout; compiler errors still go to the
            # terminal as usual.
            "--message-format=json-render-diagnostics",
        ],
        stdout=subprocess.PIPE,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise BenchmarkError(
            f"`cargo build --release` failed with exit code {result.returncode}; "
            "see the compiler output above."
        )
    binaries = built_binaries(result.stdout)
    missing = sorted(set(RUST_BINARIES.values()) - binaries.keys())
    if missing:
        raise BenchmarkError(f"cargo did not report building {', '.join(missing)}")
    return binaries


def built_binaries(cargo_messages: str) -> dict[str, Path]:
    """Binary name to path, from `cargo build --message-format=json` output.

    Cargo reports every artifact, also the ones that were already up to date.
    """
    binaries = {}
    for line in cargo_messages.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") == "compiler-artifact" and message.get("executable"):
            binaries[message["target"]["name"]] = Path(message["executable"])
    return binaries


def check_equivalence(
    scenario: Scenario, ports: PortAllocator, binaries: dict[str, Path]
) -> Answer:
    """Starts each app once and fails unless all answer the scenario with the
    same status, media type and JSON value. Returns that common answer."""
    answers: dict[str, Answer] = {}
    for app in APPS:
        label = f"{scenario.name}-check-{app.name}"
        port = ports.take()
        command, cwd = app.command(port, 1, binaries)
        with Server(label, port, command, cwd) as server:
            _, response = server.wait_until_ready(scenario)
            answers[app.name] = json_answer(response, label)
    reference = answers[BASELINE_APP]
    if reference.status != scenario.expected_status:
        raise BenchmarkError(
            f"scenario {scenario.name}: {BASELINE_APP} answered status "
            f"{reference.status}, the scenario expects {scenario.expected_status}"
        )
    mismatches = [name for name, answer in answers.items() if answer != reference]
    if mismatches:
        lines = "\n".join(f"    {name}: {answer.describe()}" for name, answer in answers.items())
        raise BenchmarkError(
            f"scenario {scenario.name}: the apps do not answer identically "
            f"({', '.join(mismatches)} differ from {BASELINE_APP}):\n{lines}"
        )
    print(f"[{scenario.name}] the three apps answer identically", flush=True)
    return reference


def measure(
    app: App,
    scenario: Scenario,
    mode: Mode,
    reference: Answer,
    oha: str,
    ports: PortAllocator,
    binaries: dict[str, Path],
) -> Measurement:
    label = f"{scenario.name}-{mode.name}-{app.name}"
    port = ports.take()
    command, cwd = app.command(port, mode.parallelism, binaries)
    with Server(label, port, command, cwd) as server:
        startup_ms, response = server.wait_until_ready(scenario)
        first = json_answer(response, label)
        if first != reference:
            raise BenchmarkError(
                f"{label}: answered {first.describe()}; expected {reference.describe()}"
            )
        warmup_output = RESULTS_DIR / f"{label}-warmup.json"
        run_oha(server, scenario, oha, WARMUP_SECONDS, warmup_output)
        output = RESULTS_DIR / f"{label}.json"
        report, peak = run_oha(server, scenario, oha, DURATION_SECONDS, output)
    summary, percentiles = report["summary"], report["latencyPercentiles"]
    measurement = Measurement(
        requests_per_second=summary["requestsPerSec"],
        p50_ms=percentiles["p50"] * 1000,
        p99_ms=percentiles["p99"] * 1000,
        max_ms=summary["slowest"] * 1000,
        peak_memory_bytes=peak,
        startup_ms=startup_ms,
    )
    print(
        f"[{label}] {measurement.requests_per_second:,.0f} req/s, "
        f"p99 {measurement.p99_ms:.2f} ms, {peak / 2**20:.1f} MiB, "
        f"startup {startup_ms:.0f} ms",
        flush=True,
    )
    return measurement


# --- Report --------------------------------------------------------------


def command_output(command: list[str]) -> str:
    try:
        result = subprocess.run(command, capture_output=True, text=True, check=False)
    except OSError:
        return "unknown"
    return result.stdout.strip() if result.returncode == 0 else "unknown"


def tool_version(command: list[str]) -> str:
    """A tool's `--version` output without the tool's name in front."""
    text = command_output([*command, "--version"])
    name = Path(command[0]).name
    return text.removeprefix(f"{name} ")


def locked_version(package: str) -> str:
    """The version of a crate as resolved in `benchmarks/Cargo.lock`."""
    lock = tomllib.loads((BENCH_DIR / "Cargo.lock").read_text())
    versions = [entry["version"] for entry in lock["package"] if entry["name"] == package]
    return ", ".join(versions) or "unknown"


def cpu_model() -> str:
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or "unknown"


def total_memory() -> str:
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                return f"{int(line.split()[1]) / 2**20:.1f} GiB"
    except OSError:
        pass
    return "unknown"


def environment_tables(oha: str) -> str:
    commit = command_output(["git", "-C", str(REPO_ROOT), "rev-parse", "--short", "HEAD"])
    # The report itself is left out: it is this script's output, so a re-run
    # before committing it does not make the code under test "dirty".
    dirty = command_output(
        ["git", "-C", str(REPO_ROOT), "status", "--porcelain", "--", ".", f":!{DEFAULT_REPORT}"]
    )
    if dirty and dirty != "unknown":
        commit += " (with uncommitted changes)"
    machine = [
        ("CPU", cpu_model()),
        ("Logical CPUs", str(CPU_COUNT)),
        ("Memory", total_memory()),
        ("OS", f"{platform.system()} {platform.release()}"),
    ]
    versions = [
        ("fastapi-rust commit", commit),
        ("rustc", tool_version(["rustc"])),
        ("axum", locked_version("axum")),
        ("tokio", locked_version("tokio")),
        ("Python", platform.python_version()),
        ("FastAPI", importlib.metadata.version("fastapi")),
        ("Pydantic", importlib.metadata.version("pydantic")),
        ("uvicorn", importlib.metadata.version("uvicorn")),
        ("uvloop", importlib.metadata.version("uvloop")),
        ("httptools", importlib.metadata.version("httptools")),
        ("oha", tool_version([oha])),
    ]
    settings = [
        ("Load generator", "`oha`, on the same machine as the server"),
        ("Connections", str(CONNECTIONS)),
        ("Warm-up", f"{WARMUP_SECONDS} s, discarded"),
        ("Measurement", f"{DURATION_SECONDS} s"),
    ]
    return "\n\n".join(
        [
            "## Machine\n\n" + key_value_table(machine),
            "## Versions\n\n" + key_value_table(versions),
            "## Settings\n\n" + key_value_table(settings),
        ]
    )


def key_value_table(rows: list[tuple[str, str]]) -> str:
    lines = ["| | |", "|---|---|"]
    lines += [f"| {key} | {value} |" for key, value in rows]
    return "\n".join(lines)


def results_table(results: dict[str, Measurement]) -> str:
    baseline = results[BASELINE_APP].requests_per_second
    lines = [
        "| App | Requests/s | vs FastAPI | p50 (ms) | p99 (ms) | Max (ms) "
        "| Peak memory (MiB) | Startup (ms) |",
        "|---|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for app in APPS:
        m = results[app.name]
        lines.append(
            f"| {app.name} | {m.requests_per_second:,.0f} | "
            f"{m.requests_per_second / baseline:.2f}x | {m.p50_ms:.3f} | "
            f"{m.p99_ms:.3f} | {m.max_ms:.3f} | {m.peak_memory_bytes / 2**20:.1f} | "
            f"{m.startup_ms:.0f} |"
        )
    return "\n".join(lines)


def write_report(oha: str, results: dict[tuple[str, str], dict[str, Measurement]]) -> None:
    now = datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%d %H:%M UTC")
    sections = [
        "# Benchmarks",
        f"Generated by `benchmarks/run.py` on {now}. Do not edit this file by "
        "hand: re-run `uv run --project benchmarks/fastapi python benchmarks/run.py` "
        "from the repository root. `docs/guide/01b-benchmarks.md` explains what is "
        "measured and how to read it.",
        "The ratio column divides each app's requests per second by FastAPI's in "
        "the same table. Memory is the peak resident set size of the server's whole "
        "process tree during the measurement. Startup is the time from process start "
        "to the first answered request.",
        environment_tables(oha),
    ]
    for scenario in SCENARIOS:
        sections.append(f"## Scenario `{scenario.name}`\n\n{scenario.description}")
        for mode in MODES:
            sections.append(
                f"### {mode.name} ({mode.description})\n\n"
                + results_table(results[(scenario.name, mode.name)])
            )
    REPORT_PATH.write_text("\n\n".join(sections) + "\n")


# --- Entry point ---------------------------------------------------------


def run() -> None:
    oha = find_oha()
    RESULTS_DIR.mkdir(exist_ok=True)
    binaries = build_rust_servers()
    ports = PortAllocator(FIRST_PORT)
    references = {
        scenario.name: check_equivalence(scenario, ports, binaries) for scenario in SCENARIOS
    }
    results: dict[tuple[str, str], dict[str, Measurement]] = {}
    for scenario in SCENARIOS:
        for mode in MODES:
            results[(scenario.name, mode.name)] = {
                app.name: measure(
                    app, scenario, mode, references[scenario.name], oha, ports, binaries
                )
                for app in APPS
            }
    write_report(oha, results)
    print(f"Wrote {REPORT_PATH}", flush=True)


def _stop_on_sigterm(signum: int, frame: object) -> None:
    # Turn SIGTERM into an exception so that every `with Server(...)` block
    # unwinds and stops its server.
    raise SystemExit(f"stopped by signal {signum}")


def main() -> int:
    signal.signal(signal.SIGTERM, _stop_on_sigterm)
    try:
        run()
    except BenchmarkError as error:
        print(
            f"\nerror: {error}\nThe run was stopped; {REPORT_PATH} was not changed.",
            file=sys.stderr,
        )
        return 1
    except KeyboardInterrupt:
        print(f"\ninterrupted; {REPORT_PATH} was not changed.", file=sys.stderr)
        return 130
    finally:
        with interrupts_deferred():
            kill_leftover_processes()
    return 0


if __name__ == "__main__":
    sys.exit(main())
