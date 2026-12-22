"""Tests of `conformance/classify.py`: a real defect must never be filed
under a known difference.

Run with `python3 -m unittest test_conformance -q` from `benchmarks/`. The
failures are in the shape `rust-anything app replay --json` reports them; the
requests are the recorded cases in `conformance/rust/app-cases/http/`.
"""

import unittest

from conformance import classify


def status(case, expected, got):
    return {"case": case, "problems": [{"field": "status", "detail": f"expected {expected}, got {got}\n"}]}


def body(case, wanted, got, *more):
    return {"case": case, "problems": [{"field": "body", "detail": f"- {wanted}\n+ {got}\n"}, *more]}


class Defects(unittest.TestCase):
    """Each of these was once filed under a known difference."""

    def unexplained(self, failure):
        self.assertEqual(classify.classify(failure), "unexplained", failure["case"])

    def test_a_request_every_route_must_accept_has_no_known_difference(self):
        for case, expected in [("ok-001", 200), ("ok-005", 200), ("ok-014", 204)]:
            for got in (415, 422):
                self.unexplained(status(case, expected, got))

    def test_a_server_error_is_never_a_known_difference(self):
        self.unexplained(status("route-011", 307, 500))  # trailing slash
        self.unexplained(status("route-007", 405, 500))  # HEAD
        self.unexplained(status("route-014", 307, 500))  # %2F
        self.unexplained(status("path-012", 200, 500))  # integer outside i64

    def test_where_fastapi_fails_only_a_422_is_accepted(self):
        self.unexplained(status("body-014", 500, 200))
        self.assertEqual(classify.classify(status("body-014", 500, 422)), "fastapi-500")

    def test_a_wrong_body_is_not_the_latin1_header_difference(self):
        self.unexplained(
            body(
                "ok-008",
                '{"token":"secret","session":"abc","theme":"dark"}',
                '{"token":"CORRUPTED"}',
            )
        )
        self.unexplained(
            body(
                "header-008",
                '{"token":"cafÃ©","session":"abc","theme":"dark"}',
                '{"token":"other","session":"abc","theme":"dark"}',
            )
        )

    def test_a_wrong_allow_header_is_not_the_head_difference(self):
        def allow(case, got):
            return {"case": case, "problems": [{"field": "header allow", "detail": f"- GET\n+ {got}\n"}]}

        self.unexplained(allow("route-004", "DELETE"))
        self.unexplained(allow("route-004", "GET,HEAD,POST"))
        self.unexplained(allow("route-005", "GET,HEAD"))
        self.assertEqual(classify.classify(allow("route-004", "GET,HEAD")), "head-and-allow")
        self.assertEqual(classify.classify(allow("route-005", "GET,HEAD,PUT,DELETE")), "allow-every-method")

    def test_what_0_1_1_closed_is_a_difference_no_more(self):
        self.unexplained(status("route-011", 307, 404))  # trailing slash
        name = '{"type":"missing","loc":["body","name"],"msg":"Field required","input":{}}'
        price = name.replace('"name"', '"price"')
        both = '{"detail":[%s,%s]}' % (name, price)
        self.unexplained(body("body-003", both, '{"detail":[%s]}' % name))
        serde = price.replace('"missing"', '"value_error"')
        self.unexplained(body("body-003", both, '{"detail":[%s,%s]}' % (name, serde)))

    def test_dropped_errors_are_a_defect(self):
        missing = '{"type":"missing","loc":["query","q"],"msg":"Field required","input":null}'
        self.unexplained(body("query-010", '{"detail":[%s]}' % missing, '{"detail":[]}'))
        # A body with two missing fields answered with none of them.
        self.unexplained(body("body-003", '{"detail":[]}', '{"detail":[]}'))

    def test_a_415_needs_a_json_route_called_without_the_json_content_type(self):
        self.unexplained(status("ok-001", 200, 415))
        self.unexplained(status("body-002", 422, 415))  # sent with application/json
        self.assertEqual(classify.classify(status("body-017", 422, 415)), "content-type-415")

    def test_a_422_needs_lax_input_at_the_place_the_error_names(self):
        def refused(case, loc):
            error = '{"type":"int_parsing","loc":%s,"msg":"m","input":"x"}' % loc
            failure = body(case, "{}", '{"detail":[%s]}' % error)
            failure["problems"].append({"field": "status", "detail": "expected 200, got 422\n"})
            return failure

        # /search?q=a&limit=1.0: `limit` is lax, `q` is not.
        self.assertEqual(classify.classify(refused("query-046", '["query","limit"]')), "lax-number-text")
        self.unexplained(refused("query-046", '["query","q"]'))
        # /items/42 has nothing lax in it.
        self.unexplained(refused("path-004", '["path","item_id"]'))


class LaxNumbers(unittest.TestCase):
    def test_text_only_a_lax_reader_accepts(self):
        for text in ["1.0", "-0.0", "1_000", " 1", "1 ", "9223372036854775808", "1e400", "nan", "-inf"]:
            self.assertTrue(classify.lax_number(text), text)

    def test_text_both_read_or_both_refuse(self):
        for text in ["1", "-1", "+5", "007", "9223372036854775807", "1.5", "abc", "", "true"]:
            self.assertFalse(classify.lax_number(text), text)


if __name__ == "__main__":
    unittest.main()
