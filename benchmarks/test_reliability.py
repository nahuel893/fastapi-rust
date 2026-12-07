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


class Report(unittest.TestCase):
    def test_server_errors_counts_only_5xx(self):
        outcomes = {"200": 5, "422": 3, "500": 2, "503": 1, "closed": 4, "timeout": 1}
        self.assertEqual(reliability.server_errors(outcomes), 3)

    def test_megabytes(self):
        self.assertEqual(reliability.megabytes(3 * 1024 * 1024 + 512 * 1024), "3.5")


if __name__ == "__main__":
    unittest.main()
