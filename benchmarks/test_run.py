"""Tests of the benchmark harness itself (`run.py`).

Run them from the repository root:

    uv run --project benchmarks/fastapi python -m unittest discover -s benchmarks -v

They start small fake servers on free ports and need no Rust build. The
tests that drive `oha` are skipped when it is not installed.
"""

from __future__ import annotations

import http.server
import os
import signal
import socket
import subprocess
import sys
import tempfile
import textwrap
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

import run

HERE = Path(__file__).resolve().parent
JSON = run.JSON_MEDIA_TYPE
PLAIN_JSON = run.SCENARIOS[0]

# A server that accepts connections and never answers.
STALLED_SERVER = textwrap.dedent(
    """
    import socket, sys
    listener = socket.create_server(("127.0.0.1", int(sys.argv[1])), backlog=1024)
    held = []
    while True:
        held.append(listener.accept()[0])
    """
)

# A server that ignores SIGTERM and starts a worker that ignores it too
# (an ignored signal stays ignored in the child).
STUBBORN_SERVER = textwrap.dedent(
    """
    import signal, subprocess, sys, time
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    subprocess.Popen([sys.executable, "-c", "import time; time.sleep(600)"])
    time.sleep(600)
    """
)

# A harness that starts the stubborn server and waits inside `with Server`,
# as `run.py` does while it measures.
HARNESS_WITH_STUBBORN_SERVER = textwrap.dedent(
    """
    import signal, sys, time
    sys.path.insert(0, sys.argv[1])
    import run
    # A process started in the background may begin with SIGINT ignored;
    # restore Python's default so that SIGINT acts like Ctrl-C.
    signal.signal(signal.SIGINT, signal.default_int_handler)
    signal.signal(signal.SIGTERM, run._stop_on_sigterm)
    run.RESULTS_DIR.mkdir(exist_ok=True)
    server = run.Server(
        "test-cleanup", int(sys.argv[2]), [sys.executable, "-c", sys.argv[3]], run.BENCH_DIR
    )
    print(server.process.pid, flush=True)
    with server:
        time.sleep(600)
    """
)


def setUpModule() -> None:
    run.RESULTS_DIR.mkdir(exist_ok=True)


def free_port() -> int:
    with socket.socket() as probe:
        probe.bind((run.HOST, 0))
        return probe.getsockname()[1]


def wait_for_listener(port: int, timeout: float = 10.0) -> None:
    deadline = time.monotonic() + timeout
    while True:
        try:
            socket.create_connection((run.HOST, port), timeout=1).close()
            return
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.02)


def is_running(pid: int) -> bool:
    """True if the process exists and is not a zombie waiting to be reaped."""
    try:
        state = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0]
    except OSError:
        return False
    return state != "Z"


def live_group_members(group: int) -> list[int]:
    """Processes of a process group that are still running."""
    return [
        pid
        for pid, (_, pgid) in run.all_processes().items()
        if pgid == group and is_running(pid)
    ]


def oha_installed() -> bool:
    try:
        run.find_oha()
    except run.BenchmarkError:
        return False
    return True


def json_response(body: bytes, media_type: str = JSON, status: int = 200) -> run.Response:
    return run.Response(status, media_type, body)


class ScenarioListTests(unittest.TestCase):
    def test_names_are_unique(self) -> None:
        names = [scenario.name for scenario in run.SCENARIOS]
        self.assertEqual(len(names), len(set(names)))

    def test_every_step_scenario_so_far_is_listed(self) -> None:
        paths = {scenario.name: (scenario.method, scenario.path) for scenario in run.SCENARIOS}
        self.assertEqual(paths["plain-json"], ("GET", "/"))
        self.assertEqual(paths["path-param"], ("GET", "/items/42"))
        self.assertEqual(paths["query-params"], ("GET", "/search?q=rust&limit=25"))
        self.assertEqual(paths["json-body"], ("POST", "/items"))
        self.assertEqual(paths["response-model"], ("GET", "/users/7"))
        self.assertEqual(paths["headers-cookies"], ("GET", "/me"))
        self.assertEqual(paths["validation"], ("GET", "/catalog?q=rust&limit=25"))
        self.assertEqual(paths["http-error"], ("GET", "/orders/101"))

    def test_http_error_expects_the_error_status(self) -> None:
        scenario = next(s for s in run.SCENARIOS if s.name == "http-error")
        self.assertEqual(scenario.expected_status, 404)

    def test_headers_cookies_sends_a_header_and_two_cookies(self) -> None:
        scenario = next(s for s in run.SCENARIOS if s.name == "headers-cookies")
        self.assertEqual(
            scenario.headers,
            (("X-Token", "secret"), ("Cookie", "session=abc123; theme=dark")),
        )

    def test_other_scenarios_send_no_extra_header(self) -> None:
        for scenario in run.SCENARIOS:
            if scenario.name != "headers-cookies":
                self.assertEqual(scenario.headers, (), scenario.name)


class StrictJsonTests(unittest.TestCase):
    def test_true_one_and_one_point_zero_are_all_different(self) -> None:
        values = [run.strict_json(raw) for raw in (b"true", b"1", b"1.0")]
        self.assertNotEqual(values[0], values[1])
        self.assertNotEqual(values[1], values[2])
        self.assertNotEqual(values[0], values[2])

    def test_types_are_compared_inside_arrays_and_objects(self) -> None:
        self.assertNotEqual(
            run.strict_json(b'{"a": [1, true]}'), run.strict_json(b'{"a": [1, 1]}')
        )
        self.assertNotEqual(run.strict_json(b'{"a": null}'), run.strict_json(b'{"a": false}'))

    def test_key_order_does_not_matter(self) -> None:
        self.assertEqual(
            run.strict_json(b'{"a": 1, "b": "x"}'), run.strict_json(b'{"b": "x", "a": 1}')
        )

    def test_rejects_what_is_not_json(self) -> None:
        for raw in (b"NaN", b'{"a": Infinity}', b"<html></html>", b"", b"\xff"):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                run.strict_json(raw)


class JsonAnswerTests(unittest.TestCase):
    def test_html_body_fails_a_json_scenario(self) -> None:
        with self.assertRaisesRegex(run.BenchmarkError, "not valid JSON"):
            run.json_answer(json_response(b"<html>hi</html>"), "app")

    def test_other_content_type_fails_even_with_a_json_body(self) -> None:
        for media_type in ("text/html", "text/plain", ""):
            with self.subTest(media_type=media_type):
                with self.assertRaisesRegex(run.BenchmarkError, "Content-Type"):
                    run.json_answer(json_response(b'{"a": 1}', media_type), "app")

    def test_answers_differing_only_in_json_types_are_not_equal(self) -> None:
        boolean = run.json_answer(json_response(b'{"ok": true}'), "a")
        integer = run.json_answer(json_response(b'{"ok": 1}'), "b")
        number = run.json_answer(json_response(b'{"ok": 1.0}'), "c")
        self.assertNotEqual(boolean, integer)
        self.assertNotEqual(integer, number)

    def test_same_answer_with_different_formatting_is_equal(self) -> None:
        compact = run.json_answer(json_response(b'{"message":"Hello World"}'), "a")
        spaced = run.json_answer(json_response(b'{ "message" : "Hello World" }'), "b")
        self.assertEqual(compact, spaced)

    def test_status_is_compared(self) -> None:
        ok = run.json_answer(json_response(b"{}"), "a")
        created = run.json_answer(json_response(b"{}", status=201), "b")
        self.assertNotEqual(ok, created)


class SendTests(unittest.TestCase):
    def test_media_type_drops_parameters_and_case(self) -> None:
        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                body = b'{"message":"Hello World"}'
                self.send_response(200)
                self.send_header("Content-Type", "Application/JSON; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args: object) -> None:
                pass

        server = http.server.HTTPServer((run.HOST, 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            response = run.send(PLAIN_JSON, server.server_address[1])
        finally:
            server.shutdown()
            server.server_close()
        self.assertEqual(
            response, run.Response(200, "application/json", b'{"message":"Hello World"}')
        )


class SendHeadersTests(unittest.TestCase):
    def test_scenario_headers_are_sent_in_order(self) -> None:
        received: list[list[tuple[str, str]]] = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                received.append(
                    [(name, value) for name, value in self.headers.items()
                     if name.lower() in ("x-token", "cookie", "content-type")]
                )
                body = b"{}"
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args: object) -> None:
                pass

        scenario = run.Scenario(
            name="with-headers",
            method="GET",
            path="/me",
            description="",
            headers=(("X-Token", "secret"), ("Cookie", "a=1; b=2")),
        )
        server = http.server.HTTPServer((run.HOST, 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            response = run.send(scenario, server.server_address[1])
        finally:
            server.shutdown()
            server.server_close()
        self.assertEqual(response.status, 200)
        self.assertEqual(received, [[("X-Token", "secret"), ("Cookie", "a=1; b=2")]])


class OhaCommandTests(unittest.TestCase):
    def test_each_scenario_header_is_one_dash_h(self) -> None:
        scenario = run.Scenario(
            name="with-headers",
            method="GET",
            path="/me",
            description="",
            headers=(("X-Token", "secret"), ("Cookie", "a=1; b=2")),
        )
        command = run.oha_command("oha", scenario, 8123, 5, Path("out.json"))

        pairs = [command[i + 1] for i, part in enumerate(command) if part == "-H"]
        self.assertEqual(pairs, ["X-Token: secret", "Cookie: a=1; b=2"])
        self.assertEqual(command[-1], f"http://{run.HOST}:8123/me")

    def test_a_scenario_without_headers_has_no_dash_h(self) -> None:
        command = run.oha_command("oha", PLAIN_JSON, 8123, 5, Path("out.json"))

        self.assertNotIn("-H", command)


class OhaReportTests(unittest.TestCase):
    def test_timeouts_fail_the_run(self) -> None:
        report = {"errorDistribution": {"timeout": 4}, "statusCodeDistribution": {}}
        with self.assertRaisesRegex(run.BenchmarkError, "timeout"):
            run.check_oha_report(report, PLAIN_JSON, "app")

    def test_unexpected_status_fails_the_run(self) -> None:
        report = {"errorDistribution": {}, "statusCodeDistribution": {"200": 9, "500": 1}}
        with self.assertRaisesRegex(run.BenchmarkError, "status"):
            run.check_oha_report(report, PLAIN_JSON, "app")

    def test_no_requests_fails_the_run(self) -> None:
        report = {"errorDistribution": {}, "statusCodeDistribution": {}}
        with self.assertRaisesRegex(run.BenchmarkError, "no requests"):
            run.check_oha_report(report, PLAIN_JSON, "app")

    def test_clean_report_passes(self) -> None:
        report = {"errorDistribution": {}, "statusCodeDistribution": {"200": 10}}
        run.check_oha_report(report, PLAIN_JSON, "app")


class BuiltBinariesTests(unittest.TestCase):
    def test_paths_come_from_cargo_messages(self) -> None:
        messages = "\n".join(
            [
                '{"reason":"compiler-artifact","target":{"name":"fastapi_rust_bench"},'
                '"executable":null}',
                '{"reason":"compiler-artifact","target":{"name":"bench-axum"},'
                '"executable":"/elsewhere/target/release/bench-axum","fresh":true}',
                "not a JSON line",
                '{"reason":"build-finished","success":true}',
            ]
        )
        self.assertEqual(
            run.built_binaries(messages),
            {"bench-axum": Path("/elsewhere/target/release/bench-axum")},
        )


@unittest.skipUnless(oha_installed(), "oha is not installed")
class StalledServerTests(unittest.TestCase):
    def start_stalled_server(self, label: str) -> run.Server:
        port = free_port()
        server = run.Server(label, port, [sys.executable, "-c", STALLED_SERVER, str(port)], HERE)
        wait_for_listener(port)
        return server

    def test_stalled_server_fails_with_timeouts(self) -> None:
        with mock.patch.object(run, "REQUEST_TIMEOUT_SECONDS", 1):
            with self.start_stalled_server("test-stalled") as server:
                started = time.monotonic()
                with self.assertRaisesRegex(run.BenchmarkError, "timeout"):
                    output = run.RESULTS_DIR / "test-stalled.json"
                    run.run_oha(server, PLAIN_JSON, run.find_oha(), 1, output)
                elapsed = time.monotonic() - started
        # One second of load, then one request timeout for the requests in
        # flight; far below the overall deadline.
        self.assertLess(elapsed, 6)

    def test_hung_oha_is_killed_at_its_deadline(self) -> None:
        with tempfile.TemporaryDirectory() as scratch:
            fake_oha = Path(scratch) / "oha"
            fake_oha.write_text("#!/bin/sh\nexec sleep 600\n")
            fake_oha.chmod(0o755)
            with (
                mock.patch.object(run, "REQUEST_TIMEOUT_SECONDS", 1),
                mock.patch.object(run, "OHA_EXIT_GRACE_SECONDS", 1),
                self.start_stalled_server("test-hung-oha") as server,
            ):
                started = time.monotonic()
                with self.assertRaisesRegex(run.BenchmarkError, "did not finish"):
                    run.run_oha(
                        server, PLAIN_JSON, str(fake_oha), 1, Path(scratch) / "out.json"
                    )
                elapsed = time.monotonic() - started
                # The fake `oha` (`sleep`, through `exec`) must be gone.
                me = os.getpid()
                leftover = [
                    pid
                    for pid, (parent, _) in run.all_processes().items()
                    if parent == me and pid != server.process.pid and is_running(pid)
                ]
        # Limit: 1 s run + 2 x 1 s timeouts + 1 s grace.
        self.assertGreaterEqual(elapsed, 4)
        self.assertLess(elapsed, 8)
        self.assertEqual(leftover, [])


class CleanupTests(unittest.TestCase):
    def test_two_interrupts_leave_no_server_process(self) -> None:
        for sig in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(signal=sig.name):
                harness = subprocess.Popen(
                    [
                        sys.executable,
                        "-c",
                        HARNESS_WITH_STUBBORN_SERVER,
                        str(HERE),
                        str(free_port()),
                        STUBBORN_SERVER,
                    ],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                    text=True,
                )
                group = int(harness.stdout.readline())
                try:
                    deadline = time.monotonic() + 10
                    while len(live_group_members(group)) < 2:
                        self.assertLess(time.monotonic(), deadline, "the worker never started")
                        time.sleep(0.05)
                    harness.send_signal(sig)
                    time.sleep(0.3)
                    harness.send_signal(sig)
                    harness.wait(timeout=run.STOP_TIMEOUT_SECONDS + 5)
                    deadline = time.monotonic() + 2
                    while live_group_members(group) and time.monotonic() < deadline:
                        time.sleep(0.05)
                    self.assertEqual(live_group_members(group), [])
                finally:
                    harness.kill()
                    harness.wait()
                    harness.stdout.close()
                    try:
                        os.killpg(group, signal.SIGKILL)
                    except ProcessLookupError:
                        pass


if __name__ == "__main__":
    unittest.main()
