"""Tests of the pure parts of `reliability.py`: the request encoder, the
hostile request generator and the report.

Run with `uv run --project fastapi python -m unittest test_reliability -q`
from `benchmarks/`.
"""

import random
import unittest

import reliability
from conformance import cases


class RequestEncoding(unittest.TestCase):
    def test_a_request_without_a_body_has_no_content_length(self):
        encoded = reliability.Request("GET", b"/items/1").encode()
        self.assertEqual(
            encoded, b"GET /items/1 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        )

    def test_a_body_is_sent_with_its_length_in_bytes(self):
        encoded = reliability.Request("POST", b"/items", ((b"A", b"b"),), "é".encode()).encode()
        self.assertEqual(
            encoded,
            b"POST /items HTTP/1.1\r\nHost: 127.0.0.1\r\nA: b\r\nContent-Length: 2\r\n"
            b"Connection: close\r\n\r\n\xc3\xa9",
        )

    def test_an_empty_body_is_sent_as_length_zero(self):
        self.assertIn(b"Content-Length: 0\r\n", reliability.Request("POST", b"/", (), b"").encode())


class Cases(unittest.TestCase):
    def test_names_are_unique_and_the_list_is_stable(self):
        first, second = cases.build(), cases.build()
        self.assertEqual(first, second)
        names = [case["name"] for case in first]
        self.assertEqual(len(names), len(set(names)))

    def test_every_case_becomes_a_request(self):
        for case in cases.build():
            request = reliability.from_case(case)
            self.assertTrue(request.target.startswith(b"/"), case["name"])


class Hostile(unittest.TestCase):
    def setUp(self):
        self.bases = [reliability.from_case(case) for case in cases.build()]

    def generate(self, seed, count=500):
        rng = random.Random(seed)
        return [reliability.hostile(rng, rng.choice(self.bases)) for _ in range(count)]

    def test_the_same_seed_gives_the_same_requests(self):
        self.assertEqual(self.generate(7), self.generate(7))
        self.assertNotEqual(self.generate(7), self.generate(8))

    def test_the_request_line_stays_well_formed(self):
        for request in self.generate(11):
            line = request.encode().split(b"\r\n", 1)[0]
            self.assertEqual(len(line.split(b" ")), 3, line[:80])
            self.assertFalse(any(byte < 0x21 for byte in request.target), request.target[:80])


class Answers(unittest.TestCase):
    def outcome(self, raw, head_request=False):
        return reliability.parse_answer(raw, head_request).outcome

    def test_a_complete_answer_is_its_status(self):
        answer = reliability.parse_answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}", False)
        self.assertEqual((answer.outcome, answer.body), ("200", b"{}"))

    def test_nothing_is_a_closed_connection(self):
        self.assertEqual(self.outcome(b""), "closed")

    def test_a_body_that_disagrees_with_its_length_is_truncated(self):
        self.assertEqual(self.outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\r\nNOT_JSON"), "truncated")
        self.assertEqual(self.outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\nextra"), "truncated")

    def test_an_answer_cut_inside_its_headers_is_garbage(self):
        self.assertEqual(self.outcome(b"HTTP/1.1 200 OK\r\nContent-Le"), "garbage")

    def test_a_status_that_is_not_three_digits_is_garbage(self):
        self.assertEqual(self.outcome(b"HTTP/1.1 2000 OK\r\n\r\n"), "garbage")
        self.assertEqual(self.outcome(b"SSH-2.0-OpenSSH\r\n\r\n"), "garbage")

    def test_a_head_answer_and_a_204_carry_a_length_and_no_body(self):
        self.assertEqual(self.outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 27\r\n\r\n", True), "200")
        self.assertEqual(self.outcome(b"HTTP/1.1 204 No Content\r\n\r\n"), "204")
        self.assertEqual(self.outcome(b"HTTP/1.1 204 No Content\r\n\r\nbody"), "truncated")


class Complete(unittest.TestCase):
    def test_an_answer_is_complete_when_its_length_is_reached(self):
        head = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n"
        self.assertFalse(reliability.complete(head[:20], False))
        self.assertFalse(reliability.complete(head + b"ab", False))
        self.assertTrue(reliability.complete(head + b"abcd", False))

    def test_without_a_length_only_the_end_of_the_stream_completes_it(self):
        self.assertFalse(reliability.complete(b"HTTP/1.1 200 OK\r\n\r\nabc", False))

    def test_a_head_answer_and_a_204_are_complete_at_the_end_of_the_headers(self):
        self.assertTrue(reliability.complete(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n", True))
        self.assertTrue(reliability.complete(b"HTTP/1.1 204 No Content\r\n\r\n", False))


class Verdict(unittest.TestCase):
    def result(self, **changes):
        base = reliability.Result(
            app="app",
            hostile={"200": 5, "422": 3},
            broken=[(name, "400") for name, _ in reliability.BROKEN],
            abandoned={"descriptors_before": 7, "descriptors_after": 7, "refused": 0},
            soak=[reliability.Soak(scenario="soak-ok", requests=10)],
            health={"hostile": 0, "broken": 0, "abandoned": 0, "soak": 0},
        )
        for name, value in changes.items():
            setattr(base, name, value)
        return base

    def test_a_clean_run_has_no_failures(self):
        self.assertEqual(reliability.failures(self.result()), {})

    def test_a_closed_connection_is_allowed_only_for_broken_protocol(self):
        broken = [(name, "closed") for name, _ in reliability.BROKEN]
        self.assertEqual(reliability.failures(self.result(broken=broken)), {})
        self.assertEqual(
            reliability.failures(self.result(hostile={"closed": 2})), {"hostile requests not answered": 2}
        )

    def test_every_way_of_failing_is_counted(self):
        found = reliability.failures(
            self.result(
                hostile={"500": 2, "refused": 3, "garbage": 4, "truncated": 1, "timeout": 1, "101": 1},
                broken=[("a", "500"), ("b", "timeout"), ("c", "garbage")],
                abandoned={"descriptors_before": 7, "descriptors_after": 9, "refused": 5},
                soak=[
                    reliability.Soak(scenario="soak-ok", requests=0, unexpected_statuses=6, transport_errors=7)
                ],
                health={"hostile": 1, "broken": 0, "abandoned": 2, "soak": 0},
                survived=False,
            )
        )
        self.assertEqual(
            found,
            {
                "hostile requests answered 5xx": 2,
                "hostile requests not answered": 10,
                "broken-protocol inputs answered 5xx": 1,
                "broken-protocol inputs not handled": 2,
                "ordinary requests failing after an attack": 3,
                "connections refused while clients abandoned theirs": 5,
                "descriptors leaked": 2,
                "soak requests with the wrong status": 6,
                "soak transport errors": 7,
                "soak routes that answered nothing": 1,
                "server process died": 1,
            },
        )

    def test_the_report_shows_what_the_tables_have_no_column_for(self):
        broken = self.result(hostile={"refused": 10000, "garbage": 9999, "closed": 1})
        text = reliability.report([broken], "true")
        self.assertIn("| app | 0 | 0 | 0 | 0 | 1 | 0 | 19999 | 0 |", text)
        self.assertIn("| app | fail | 20000 hostile requests not answered |", text)
        self.assertIn("| app | pass | none |", reliability.report([self.result()], "true"))


class Health(unittest.TestCase):
    def test_ordinary_requests_come_with_their_recorded_answers(self):
        ordinary = reliability.ordinary_requests()
        self.assertEqual(len(ordinary), 19)
        root = ordinary[0]
        self.assertEqual((root.status, root.body), ("200", b'{"message":"Hello World"}'))
        self.assertEqual({o.status for o in ordinary}, {"200", "201", "204"})

    def test_a_server_that_answers_200_with_a_wrong_body_is_not_healthy(self):
        import socket
        import threading

        listener = socket.create_server(("127.0.0.1", 0))
        port = listener.getsockname()[1]

        def serve():
            while True:
                try:
                    connection, _ = listener.accept()
                except OSError:
                    return
                with connection:
                    connection.recv(65536)
                    connection.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nNOT_JSON")

        threading.Thread(target=serve, daemon=True).start()
        try:
            ordinary = reliability.ordinary_requests()
            self.assertEqual(reliability.healthy(port, ordinary), len(ordinary))
        finally:
            listener.close()


class Report(unittest.TestCase):
    def test_server_errors_counts_only_5xx(self):
        outcomes = {"200": 5, "422": 3, "500": 2, "503": 1, "closed": 4, "timeout": 1}
        self.assertEqual(reliability.server_errors(outcomes), 3)

    def test_megabytes(self):
        self.assertEqual(reliability.megabytes(3 * 1024 * 1024 + 512 * 1024), "3.5")


if __name__ == "__main__":
    unittest.main()
