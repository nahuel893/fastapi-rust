"""Writes the conformance requests as JSONL on standard output.

Each line is one request in the ``--inputs`` format of ``rust-anything app
record --http``: ``{"name", "method", "path", "headers", "body"}``. The list is
built from tables, with no randomness, so two runs print the same bytes.

Groups, in the order they are written:

- ``ok``: requests every route answers with success.
- ``path``, ``query``, ``header``, ``cookie``: one parameter missing, of the
  wrong type or at a boundary of its type or of its constraint.
- ``body``: JSON bodies that are malformed, of the wrong shape, or that break
  a constraint.
- ``error``: the routes that answer with an HTTP error on purpose.
- ``route``: requests no route answers (unknown path, wrong method).
"""

from __future__ import annotations

import json
import sys
from urllib.parse import quote

JSON = {"Content-Type": "application/json"}

# Text a parameter of type `int` may receive. The comment says what is special.
INTEGERS = [
    "0",
    "1",
    "-1",
    "42",
    "007",  # leading zeros
    "+5",  # explicit sign
    "-0",
    "2147483647",  # i32::MAX
    "2147483648",
    "4294967296",  # 2^32
    "9223372036854775807",  # i64::MAX
    "9223372036854775808",
    "-9223372036854775808",  # i64::MIN
    "-9223372036854775809",
    "18446744073709551616",  # 2^64
    "1.0",
    "1.5",
    "1e3",
    "0x10",
    "1_000",
    " 1",
    "1 ",
    "abc",
    "",
    "true",
    "null",
    "١٢٣",  # Arabic-Indic digits
    "１２３",  # full-width digits
    "NaN",
    "Infinity",
]

FLOATS = ["1", "1.5", "-0.0", "1e3", "1e400", "1E-400", ".5", "5.", "nan", "inf", "-inf", "abc", "", "1,5"]

BOOLS = ["true", "false", "True", "FALSE", "1", "0", "yes", "no", "on", "off", "t", "f", "2", "", "maybe"]

# Text a parameter of type `str` may receive.
STRINGS = [
    "rust",
    "",
    " ",
    "a b",
    "a+b",
    "a%2Bb",
    "ñandú",
    "日本語",
    "👍🏽",  # one emoji, two code points, eight UTF-8 bytes
    "é",  # e + combining accent
    "<script>",
    "a&b=c",
    "null",
    "0",
    "\x00",
    "x" * 50,
    "x" * 51,
    "é" * 50,  # 50 code points, 100 bytes
    "é" * 51,
    "👍" * 50,  # 50 code points, 100 UTF-16 units
]


class Cases:
    """Collects requests and numbers them inside their group."""

    def __init__(self) -> None:
        self.lines: list[dict[str, object]] = []
        self._count: dict[str, int] = {}

    def add(
        self,
        group: str,
        method: str,
        path: str,
        headers: dict[str, str] | None = None,
        body: str | None = None,
    ) -> None:
        number = self._count.get(group, 0) + 1
        self._count[group] = number
        case: dict[str, object] = {
            "name": f"{group}-{number:03}",
            "method": method,
            "path": path,
        }
        if headers:
            case["headers"] = headers
        if body is not None:
            case["body"] = body
        self.lines.append(case)

    def json(self, group: str, method: str, path: str, value: object) -> None:
        self.add(group, method, path, JSON, json.dumps(value, ensure_ascii=False))


def segment(text: str) -> str:
    """A path segment or query value, percent-encoded."""
    return quote(text, safe="")


def build() -> list[dict[str, object]]:
    cases = Cases()
    item = {"name": "Widget", "price": 9.5, "tags": ["a", "b"]}
    product = {"name": "Widget", "price": 9.5, "quantity": 3, "description": "A widget"}
    me = {"X-Token": "secret", "Cookie": "session=abc; theme=dark"}

    # ok
    cases.add("ok", "GET", "/")
    cases.add("ok", "GET", "/items/42")
    cases.add("ok", "GET", "/search?q=rust")
    cases.add("ok", "GET", "/search?q=rust&skip=5&limit=20")
    cases.json("ok", "POST", "/items", item)
    cases.json("ok", "POST", "/items", {"name": "Widget", "price": 9})
    cases.add("ok", "GET", "/users/7")
    cases.add("ok", "GET", "/me", me)
    cases.add("ok", "GET", "/catalog?q=rust&limit=25")
    cases.add("ok", "GET", "/catalog?q=rust")
    cases.json("ok", "POST", "/products", product)
    cases.json("ok", "POST", "/products", {"name": "W", "price": 0.01})
    cases.json("ok", "PUT", "/items/3", item)
    cases.add("ok", "DELETE", "/items/3")
    cases.add("ok", "GET", "/orders/5")
    cases.add("ok", "GET", "/optional")
    cases.add("ok", "GET", "/optional?q=x", {"X-Trace": "t-1", "Cookie": "session=abc"})
    cases.add("ok", "GET", "/flags/true")
    cases.add("ok", "GET", "/flags/false?ratio=0.25")

    # path
    for text in INTEGERS:
        cases.add("path", "GET", f"/items/{segment(text)}")
    for text in INTEGERS[:16]:
        cases.add("path", "GET", f"/users/{segment(text)}")
    for text in ["1", "0", "-1", "abc", "1.5"]:
        cases.json("path", "PUT", f"/items/{segment(text)}", item)
    for text in BOOLS:
        cases.add("path", "GET", f"/flags/{segment(text)}")

    # query
    cases.add("query", "GET", "/search")
    cases.add("query", "GET", "/search?skip=1")
    cases.add("query", "GET", "/search?q=a&q=b")
    cases.add("query", "GET", "/search?q=a&skip=1&skip=2")
    cases.add("query", "GET", "/search?q=a&unknown=1")
    cases.add("query", "GET", "/search?q")
    cases.add("query", "GET", "/search?q=")
    cases.add("query", "GET", "/search?q=a&skip=")
    cases.add("query", "GET", "/search?q=a&skip=x&limit=y")
    cases.add("query", "GET", "/search?skip=x&limit=y")
    for text in STRINGS:
        cases.add("query", "GET", f"/search?q={segment(text)}")
    for text in INTEGERS:
        cases.add("query", "GET", f"/search?q=a&limit={segment(text)}")
    for text in STRINGS:
        cases.add("query", "GET", f"/catalog?q={segment(text)}")
    for text in ["0", "1", "100", "101", "-1", "abc", "1.0", "", "9223372036854775808"]:
        cases.add("query", "GET", f"/catalog?q=a&limit={segment(text)}")
    cases.add("query", "GET", "/catalog")
    cases.add("query", "GET", "/catalog?q=&limit=0")
    cases.add("query", "GET", f"/catalog?q={'x' * 51}&limit=101")
    for text in FLOATS:
        cases.add("query", "GET", f"/flags/true?ratio={segment(text)}")

    # header and cookie
    cases.add("header", "GET", "/me")
    cases.add("header", "GET", "/me", {"Cookie": "session=abc; theme=dark"})
    cases.add("header", "GET", "/me", {"X-Token": "secret"})
    cases.add("header", "GET", "/me", {"X-Token": "secret", "Cookie": "session=abc"})
    cases.add("header", "GET", "/me", {"x-token": "lower", "Cookie": "session=abc; theme=dark"})
    cases.add("header", "GET", "/me", {"X_Token": "underscore", "Cookie": "session=abc; theme=dark"})
    cases.add("header", "GET", "/me", {"X-Token": "", "Cookie": "session=abc; theme=dark"})
    cases.add("header", "GET", "/me", {"X-Token": "café", "Cookie": "session=abc; theme=dark"})
    for cookie in [
        "session=abc;theme=dark",
        "theme=dark; session=abc",
        "session=abc; theme=dark; extra=1",
        "session=abc; session=def; theme=dark",
        "session=; theme=dark",
        'session="quoted"; theme=dark',
        "session=a=b; theme=dark",
        "session=a%20b; theme=dark",
        "session; theme=dark",
        " session = abc ; theme = dark ",
        "SESSION=abc; THEME=dark",
        "",
    ]:
        cases.add("cookie", "GET", "/me", {"X-Token": "secret", "Cookie": cookie})
    cases.add("cookie", "GET", "/optional", {"Cookie": "other=1"})

    # body
    for body in [
        "",
        "{",
        "{}",
        "[]",
        "null",
        "1",
        '"text"',
        '{"name": "W", "price": 1,}',
        '{"name": "W", "price": 1} trailing',
        '{"name": "W", "name": "X", "price": 1}',
        "{'name': 'W', 'price': 1}",
        '{"name": "W", "price": NaN}',
        '{"name": "W", "price": 1e400}',
        '{"name": "\\ud800", "price": 1}',
        "﻿" + json.dumps(item),
        "[" * 200 + "]" * 200,
    ]:
        cases.add("body", "POST", "/items", JSON, body)
    cases.add("body", "POST", "/items", None, json.dumps(item))
    cases.add("body", "POST", "/items", {"Content-Type": "text/plain"}, json.dumps(item))
    cases.add("body", "POST", "/items", {"Content-Type": "application/json; charset=utf-8"}, json.dumps(item))
    cases.add("body", "POST", "/items", {"Content-Type": "application/problem+json"}, json.dumps(item))
    cases.add("body", "POST", "/items", {"Content-Type": "application/x-www-form-urlencoded"}, "name=W&price=1")
    for value in [
        {"name": "W"},
        {"price": 1},
        {"name": 1, "price": 1},
        {"name": "W", "price": "1.5"},
        {"name": "W", "price": "abc"},
        {"name": "W", "price": True},
        {"name": "W", "price": None},
        {"name": None, "price": 1},
        {"name": "W", "price": 1, "tags": "a"},
        {"name": "W", "price": 1, "tags": [1, 2]},
        {"name": "W", "price": 1, "tags": ["a", None]},
        {"name": "W", "price": 1, "tags": None},
        {"name": "W", "price": 1, "extra": {"deep": [1, 2, 3]}},
        {"name": "ñandú 👍🏽", "price": -0.0, "tags": []},
        {"name": "W", "price": 1.7976931348623157e308},
        {"name": "W", "price": 12345678901234567890},
        {"name": 1, "price": "x", "tags": 3},
    ]:
        cases.json("body", "POST", "/items", value)
    for value in [
        {"name": "", "price": 1},
        {"name": "x" * 20, "price": 1},
        {"name": "x" * 21, "price": 1},
        {"name": "é" * 20, "price": 1},
        {"name": "👍" * 20, "price": 1},
        {"name": "👍" * 21, "price": 1},
        {"name": "W", "price": 0},
        {"name": "W", "price": -1},
        {"name": "W", "price": 5e-324},
        {"name": "W", "price": 1, "quantity": 0},
        {"name": "W", "price": 1, "quantity": 1000},
        {"name": "W", "price": 1, "quantity": 1001},
        {"name": "W", "price": 1, "quantity": -1},
        {"name": "W", "price": 1, "quantity": 1.0},
        {"name": "W", "price": 1, "quantity": 1.5},
        {"name": "W", "price": 1, "quantity": "3"},
        {"name": "W", "price": 1, "quantity": True},
        {"name": "W", "price": 1, "quantity": None},
        {"name": "W", "price": 1, "description": None},
        {"name": "W", "price": 1, "description": 5},
        {"name": "", "price": 0, "quantity": 1001},
        {},
    ]:
        cases.json("body", "POST", "/products", value)
    cases.json("body", "PUT", "/items/0", {"name": 1})
    cases.json("body", "PUT", "/items/abc", {})
    cases.add("body", "PUT", "/items/1", JSON, "{")
    cases.add("body", "PUT", "/items/0", JSON, "{")

    # error
    for text in ["0", "5", "100", "101", "abc"]:
        cases.add("error", "GET", f"/orders/{text}")
    for text in ["100", "101", "abc"]:
        cases.add("error", "DELETE", f"/items/{text}")

    # route
    cases.add("route", "GET", "/nothing")
    cases.add("route", "GET", "/items")
    cases.add("route", "GET", "/items/1/extra")
    cases.add("route", "POST", "/")
    cases.add("route", "PATCH", "/items/1")
    cases.add("route", "DELETE", "/search")
    cases.add("route", "HEAD", "/")
    cases.add("route", "HEAD", "/items/abc")
    cases.add("route", "OPTIONS", "/items/1")
    cases.add("route", "GET", "/ITEMS/1")
    cases.add("route", "GET", "/items/1/")
    cases.add("route", "GET", "/search/?q=a")
    cases.add("route", "GET", "//items/1")
    cases.add("route", "GET", "/items/%2F")
    cases.add("route", "GET", "/items/a%2Fb")
    return cases.lines


def main() -> None:
    for case in build():
        sys.stdout.write(json.dumps(case, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
