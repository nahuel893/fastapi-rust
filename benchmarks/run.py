"""Run every benchmark scenario against RastApi, plain axum and FastAPI.

Run it from the repository root:

    uv run --project benchmarks/fastapi python benchmarks/run.py

It builds the Rust servers, checks that the three apps answer every scenario
identically, measures each scenario in two modes (one core, all cores), and
rewrites ``docs/benchmarks.md``. Raw ``oha`` output goes to
``benchmarks/results/``. Any failure stops the run with a message and leaves
``docs/benchmarks.md`` untouched; a partial or zero result is never written.

Only the Python standard library is used, and the memory sampling reads
``/proc``, so the harness runs on Linux.

Adding a scenario: append one ``Scenario`` to ``SCENARIOS`` and add one route
with the same behavior to ``src/bin/bench_rastapi.rs``,
``src/bin/bench_axum.rs`` and ``fastapi/app.py``.
"""

from __future__ import annotations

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
from dataclasses import dataclass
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
MEMORY_SAMPLE_INTERVAL_SECONDS = 0.1
HOST = "127.0.0.1"

REPO_ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = REPO_ROOT / "benchmarks"
FASTAPI_DIR = BENCH_DIR / "fastapi"
RESULTS_DIR = BENCH_DIR / "results"
RELEASE_DIR = BENCH_DIR / "target" / "release"
REPORT_PATH = REPO_ROOT / "docs" / "benchmarks.md"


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


SCENARIOS = [
    Scenario(
        name="plain-json",
        method="GET",
        path="/",
        description='`GET /` returning `{"message":"Hello World"}`.',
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

    def command(self, port: int, parallelism: int) -> tuple[list[str], Path]:
        """Returns the command line and working directory of the server."""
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
        binary = RELEASE_DIR / ("bench-rastapi" if self.name == "RastApi" else "bench-axum")
        return (
            [str(binary), "--port", str(port), "--threads", str(parallelism)],
            BENCH_DIR,
        )


APPS = [App("RastApi"), App("axum"), App("FastAPI")]
BASELINE_APP = "FastAPI"


@dataclass(frozen=True)
class Response:
    """What the equality check compares: the status and the JSON value."""

    status: int
    json: object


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

    def __init__(self, app: App, parallelism: int, port: int, label: str) -> None:
        self.app = app
        self.port = port
        self.label = label
        self.log_path = RESULTS_DIR / f"{label}.log"
        command, cwd = app.command(port, parallelism)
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
        """Stops the whole process group: politely first, then by force."""
        try:
            self._signal_group(signal.SIGTERM)
            try:
                self.process.wait(STOP_TIMEOUT_SECONDS)
            except subprocess.TimeoutExpired:
                self._signal_group(signal.SIGKILL)
                self.process.wait(STOP_TIMEOUT_SECONDS)
            # A worker can outlive the process that started it; the group id
            # stays valid while any member is alive.
            self._signal_group(signal.SIGKILL)
        finally:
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
    """Sends the scenario's request once and parses the JSON answer."""
    connection = http.client.HTTPConnection(HOST, port, timeout=2)
    try:
        headers = {}
        if scenario.content_type is not None:
            headers["Content-Type"] = scenario.content_type
        connection.request(scenario.method, scenario.path, scenario.body, headers)
        answer = connection.getresponse()
        raw = answer.read()
    finally:
        connection.close()
    try:
        value = json.loads(raw)
    except ValueError:
        value = {"<not JSON>": raw.decode(errors="replace")}
    return Response(answer.status, value)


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


# --- Memory --------------------------------------------------------------


def process_tree(root: int) -> list[int]:
    """The pids of `root` and all of its descendants, read from /proc."""
    children: dict[int, list[int]] = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        try:
            stat = Path(f"/proc/{entry}/stat").read_text()
        except OSError:
            continue
        # The command name in field 2 may contain spaces and parentheses; the
        # fields after its closing parenthesis are fixed: state, then ppid.
        parent = int(stat.rsplit(")", 1)[1].split()[1])
        children.setdefault(parent, []).append(int(entry))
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
    return command + [f"http://{HOST}:{port}{scenario.path}"]


def run_oha(
    server: Server, scenario: Scenario, oha: str, seconds: int, output: Path
) -> tuple[dict, int]:
    """Runs `oha` against the server, sampling the server's memory while it
    runs. Returns the parsed `oha` report and the peak memory in bytes."""
    process = subprocess.Popen(
        oha_command(oha, scenario, server.port, seconds, output),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    peak = 0
    try:
        while process.poll() is None:
            peak = max(peak, tree_resident_bytes(server.process.pid))
            time.sleep(MEMORY_SAMPLE_INTERVAL_SECONDS)
    finally:
        if process.poll() is None:
            process.kill()
        _, stderr = process.communicate()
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


def build_rust_servers() -> None:
    print("Building the Rust servers (release)...", flush=True)
    result = subprocess.run(
        ["cargo", "build", "--release", "--manifest-path", str(BENCH_DIR / "Cargo.toml")],
        check=False,
    )
    if result.returncode != 0:
        raise BenchmarkError(
            f"`cargo build --release` failed with exit code {result.returncode}; "
            "see the compiler output above."
        )


def check_equivalence(scenario: Scenario, ports: PortAllocator) -> Response:
    """Starts each app once and fails unless all answer the scenario with the
    same status and the same JSON value. Returns that common answer."""
    answers: dict[str, Response] = {}
    for app in APPS:
        label = f"{scenario.name}-check-{app.name}"
        with Server(app, 1, ports.take(), label) as server:
            _, answers[app.name] = server.wait_until_ready(scenario)
    reference = answers[BASELINE_APP]
    if reference.status != scenario.expected_status:
        raise BenchmarkError(
            f"scenario {scenario.name}: {BASELINE_APP} answered status "
            f"{reference.status}, the scenario expects {scenario.expected_status}"
        )
    mismatches = [name for name, answer in answers.items() if answer != reference]
    if mismatches:
        lines = "\n".join(
            f"    {name}: status {answer.status}, body {json.dumps(answer.json)}"
            for name, answer in answers.items()
        )
        raise BenchmarkError(
            f"scenario {scenario.name}: the apps do not answer identically "
            f"({', '.join(mismatches)} differ from {BASELINE_APP}):\n{lines}"
        )
    print(f"[{scenario.name}] the three apps answer identically", flush=True)
    return reference


def measure(
    app: App, scenario: Scenario, mode: Mode, reference: Response, oha: str, ports: PortAllocator
) -> Measurement:
    label = f"{scenario.name}-{mode.name}-{app.name}"
    with Server(app, mode.parallelism, ports.take(), label) as server:
        startup_ms, first = server.wait_until_ready(scenario)
        if first != reference:
            raise BenchmarkError(
                f"{label}: answered status {first.status}, body "
                f"{json.dumps(first.json)}; expected status {reference.status}, "
                f"body {json.dumps(reference.json)}"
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
    report = str(REPORT_PATH.relative_to(REPO_ROOT))
    dirty = command_output(
        ["git", "-C", str(REPO_ROOT), "status", "--porcelain", "--", ".", f":!{report}"]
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
        ("RastApi commit", commit),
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
    build_rust_servers()
    ports = PortAllocator(FIRST_PORT)
    references = {scenario.name: check_equivalence(scenario, ports) for scenario in SCENARIOS}
    results: dict[tuple[str, str], dict[str, Measurement]] = {}
    for scenario in SCENARIOS:
        for mode in MODES:
            results[(scenario.name, mode.name)] = {
                app.name: measure(app, scenario, mode, references[scenario.name], oha, ports)
                for app in APPS
            }
    write_report(oha, results)
    print(f"Wrote {REPORT_PATH.relative_to(REPO_ROOT)}", flush=True)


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
            f"\nerror: {error}\nThe run was stopped; docs/benchmarks.md was not changed.",
            file=sys.stderr,
        )
        return 1
    except KeyboardInterrupt:
        print("\ninterrupted; docs/benchmarks.md was not changed.", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
