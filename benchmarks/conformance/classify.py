"""Sorts every answer that differs from FastAPI's into a named difference.

Input: the JSON report of ``rust-anything app replay --json`` (a path, or
standard input). Output: a Markdown table, one row per difference, with the
number of cases and one example. A case no rule explains is listed under
``unexplained`` and makes the exit code 1, so a new difference cannot join the
known ones unnoticed.

Every rule checks three things: that the request has the feature the
difference is about (lax number text, a missing ``Content-Type``, ...), the
answer FastAPI gave (the recorded case) and the answer fastapi-rust gave (the
``+`` side of the report's diff). A 5xx from fastapi-rust, and any difference
in a request every route must accept (``ok-*``), is never explained.
"""

from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path
from urllib.parse import parse_qs, unquote

CASES = Path(__file__).resolve().parent / "rust" / "app-cases" / "http"

# name -> (who is closer to HTTP or JSON, description)
DIFFERENCES = {
    "fastapi-500": (
        "FastAPI fails",
        "FastAPI answers 500 (a lone surrogate in a JSON string; `inf` or `nan` it accepted as a "
        "`float` and then cannot write as JSON). fastapi-rust answers 422.",
    ),
    "lax-number-text": (
        "by design",
        "Pydantic's lax mode accepts number text that fastapi-rust rejects with 422: `1.0` and "
        "`-0.0` as integers, digit separators (`1_000`), surrounding spaces, integers outside "
        "`i64` (Python integers have no bound), and `1e400`, `inf` and `nan` as floats.",
    ),
    "lax-json": (
        "by design",
        "Pydantic's lax mode and Python's JSON reader accept bodies that fastapi-rust rejects "
        "with 422: a string or a boolean where a number is expected, `1.0` for an integer, a "
        "repeated key, the non-standard `NaN`, a number that overflows a double, a leading "
        "byte order mark.",
    ),
    "error-type-names": (
        "not implemented",
        "Same status and same error locations; the `type` and `msg` of a body type error are "
        "`value_error` and serde's message, where Pydantic has one type per case "
        "(`string_type`, `float_parsing`, ...).",
    ),
    "first-body-error-only": (
        "not implemented",
        "A body with several missing or mistyped fields: FastAPI lists every one, fastapi-rust "
        "lists the first (serde stops at the first error). Constraint violations are all listed.",
    ),
    "invalid-json-with-other-errors": (
        "by design",
        "Invalid JSON together with an invalid parameter: FastAPI reports only the JSON error, "
        "fastapi-rust reports both.",
    ),
    "json-error-text": (
        "by design",
        "Invalid JSON: same status, same `json_invalid` type; the parser's message and, by one "
        "character, the position differ (Python's `json` and `serde_json` word and count them "
        "differently).",
    ),
    "nesting-limit": (
        "by design",
        "JSON nested deeper than 128 levels: `serde_json` refuses it as invalid JSON, Python's "
        "reader accepts it and FastAPI reports the type error it would report for a flat value.",
    ),
    "content-type-415": (
        "by design",
        "A JSON route called without `Content-Type: application/json`: FastAPI answers 422, "
        "fastapi-rust answers 415 Unsupported Media Type.",
    ),
    "head-and-allow": (
        "by design",
        "A `GET` route also answers `HEAD`, as HTTP asks; FastAPI answers 405 to `HEAD`. So "
        "`Allow` lists `HEAD` too.",
    ),
    "allow-every-method": (
        "by design",
        "A path with several routes (`GET`, `PUT` and `DELETE /items/{item_id}`) called with a "
        "method it does not have: fastapi-rust lists every method of the path in `Allow`, "
        "FastAPI lists only `GET`.",
    ),
    "trailing-slash-redirect": (
        "not implemented",
        "FastAPI redirects (307) a path with an extra trailing slash to the route without it; "
        "fastapi-rust answers 404.",
    ),
    "encoded-slash": (
        "by design",
        "`%2F` inside a path segment: Starlette decodes it before routing, so it splits the "
        "segment; fastapi-rust keeps it inside the parameter.",
    ),
    "header-latin1": (
        "by design",
        "A header value with non-ASCII bytes: Starlette reads it as Latin-1 (`cafÃ©`), "
        "fastapi-rust as UTF-8 (`café`).",
    ),
}


# The routes with a path parameter, to name the value an error points at.
PATH_PARAMETERS = [
    (re.compile(r"^/items/([^/]*)$"), "item_id"),
    (re.compile(r"^/users/([^/]*)$"), "user_id"),
    (re.compile(r"^/orders/([^/]*)$"), "order_id"),
    (re.compile(r"^/flags/([^/]*)$"), "flag"),
]
# The methods each path answers, `HEAD` included wherever `GET` is.
METHODS = [
    (re.compile(r"^/$"), {"GET", "HEAD"}),
    (re.compile(r"^/items$"), {"POST"}),
    (re.compile(r"^/items/[^/]*$"), {"GET", "HEAD", "PUT", "DELETE"}),
    (re.compile(r"^/products$"), {"POST"}),
    (re.compile(r"^/(search|me|catalog|optional)$"), {"GET", "HEAD"}),
    (re.compile(r"^/(users|orders|flags)/[^/]*$"), {"GET", "HEAD"}),
]
I64 = range(-(2**63), 2**63)
JSON_METHODS = ("POST", "PUT")


def methods_of(path: str) -> set[str] | None:
    return next((methods for pattern, methods in METHODS if pattern.match(path)), None)


def lax_number(text: str) -> bool:
    """Number text Pydantic's lax mode reads and fastapi-rust refuses."""
    if text != text.strip() or "_" in text:
        return True
    if re.fullmatch(r"[+-]?\d+\.0+", text):
        return True
    if re.fullmatch(r"[+-]?\d+", text):
        return int(text) not in I64
    try:
        value = float(text)
    except ValueError:
        return False
    return value != value or value in (float("inf"), float("-inf"))


def lax_parameters(request: dict) -> set[tuple[str, str]]:
    """The (location, name) of every parameter whose text is lax number text."""
    path, _, query = request["path"].partition("?")
    found = set()
    for pattern, name in PATH_PARAMETERS:
        match = pattern.match(path)
        if match and lax_number(unquote(match.group(1))):
            found.add(("path", name))
    for name, values in parse_qs(query, keep_blank_values=True).items():
        if any(lax_number(value) for value in values):
            found.add(("query", name))
    return found


def lax_body(request: dict, errors: list[dict]) -> bool:
    """Whether the body is one only a lax reader accepts: the answer says a
    string, a boolean or a float stood where a number was expected, or the
    text itself is not strict JSON for the model."""
    text = request.get("body", "")
    if text.startswith("﻿") or re.search(r"\bNaN\b|\bInfinity\b|\d[eE]\d{3,}", text):
        return True
    pairs: list[bool] = []

    def repeated(items: list[tuple[str, object]]) -> dict:
        pairs.append(len({key for key, _ in items}) != len(items))
        return dict(items)

    try:
        json.loads(text, object_pairs_hook=repeated)
    except ValueError:
        return False
    if any(pairs):
        return True
    coerced = re.compile(r"invalid type: (string|boolean|floating point) .*expected (f64|i64)")
    return bool(errors) and all(coerced.search(error.get("msg", "")) for error in errors)


def answer(failure: dict, field: str) -> tuple[str | None, str | None]:
    """The (FastAPI, fastapi-rust) sides of one compared field, or `None`."""
    for problem in failure["problems"]:
        if problem["field"] == field:
            wanted = got = None
            for line in problem["detail"].splitlines():
                if line.startswith("- "):
                    wanted = line[2:]
                elif line.startswith("+ "):
                    got = line[2:]
            return wanted, got
    return None, None


def statuses(failure: dict, expected: int) -> tuple[int, int]:
    for problem in failure["problems"]:
        if problem["field"] == "status":
            match = re.match(r"expected (\d+), got (\d+)", problem["detail"])
            if not match or int(match.group(1)) != expected:
                return expected, -1
            return expected, int(match.group(2))
    return expected, expected


def details(text: str | None) -> list[dict] | None:
    try:
        body = json.loads(text or "")
    except ValueError:
        return None
    if isinstance(body, dict) and isinstance(body.get("detail"), list):
        if all(isinstance(error, dict) and "loc" in error for error in body["detail"]):
            return body["detail"]
    return None


def at(error: dict) -> tuple:
    return tuple(error["loc"])


def compare_errors(request: dict, wanted: list[dict], got: list[dict]) -> list[str]:
    """One difference name for each error the two answers do not share;
    `unexplained` for one no rule covers."""
    lax = lax_parameters(request)
    has_body = "body" in request
    reasons = []
    invalid_json = [error for error in wanted if error["type"] == "json_invalid"]
    got_invalid_json = [error for error in got if error["type"] == "json_invalid"]
    if invalid_json and got_invalid_json:
        # Same verdict; only the position and the wording may differ.
        if invalid_json != got_invalid_json:
            reasons.append("json-error-text")
        wanted = [error for error in wanted if error["type"] != "json_invalid"]
        got = [error for error in got if error["type"] != "json_invalid"]
    wanted_by, got_by = {at(e): e for e in wanted}, {at(e): e for e in got}
    for loc in wanted_by.keys() | got_by.keys():
        ours, theirs = got_by.get(loc), wanted_by.get(loc)
        if ours == theirs:
            continue
        in_body = loc[0] == "body"
        if loc[:2] in lax and not in_body:
            reasons.append("lax-number-text")
        elif ours and theirs and in_body and ours["type"] == "value_error":
            reasons.append("error-type-names")
        elif theirs and not ours and in_body and has_body and any(l[0] == "body" for l in got_by):
            reasons.append("first-body-error-only")
        elif ours and not theirs and invalid_json and not in_body:
            reasons.append("invalid-json-with-other-errors")
        else:
            reasons.append("unexplained")
    return reasons


def classify(failure: dict) -> str:
    name = failure["case"]
    case = tomllib.loads((CASES / f"{name}.toml").read_text())
    request = case["request"]
    expected, actual = statuses(failure, case["response"]["status"])
    path = request["path"].partition("?")[0]
    headers = {key.lower(): value for key, value in request.get("headers", {}).items()}
    fields = {problem["field"] for problem in failure["problems"]}
    wanted_body, got_body = answer(failure, "body")
    got = details(got_body)

    # A request every route must accept has no acceptable difference.
    if name.startswith("ok-") or actual == -1 or actual >= 500:
        return "unexplained"
    if expected == 500:
        return "fastapi-500" if actual == 422 else "unexplained"
    if "%2F" in path:
        return "encoded-slash" if expected in (307, 404) and actual == 422 else "unexplained"
    if expected == 307:
        return "trailing-slash-redirect" if path.endswith("/") and actual == 404 else "unexplained"
    if request["method"] == "HEAD":
        return "head-and-allow" if expected == 405 and actual in (200, 422) else "unexplained"
    if "header allow" in fields:
        theirs, ours = answer(failure, "header allow")
        if fields != {"header allow"} or not theirs or not ours:
            return "unexplained"
        listed, true_methods = set(theirs.split(", ")), methods_of(path)
        if true_methods is None or set(ours.split(",")) != true_methods:
            return "unexplained"
        if listed | {"HEAD"} == true_methods:
            return "head-and-allow"
        return "allow-every-method" if listed < true_methods else "unexplained"
    if actual == 415:
        json_route = request["method"] in JSON_METHODS and "body" in request
        declared = headers.get("content-type", "").startswith("application/json")
        return "content-type-415" if expected == 422 and json_route and not declared else "unexplained"

    if expected != actual:
        if actual != 422 or expected not in (200, 201, 204, 404) or got is None or not got:
            return "unexplained"
        locations = {at(error)[:2] for error in got}
        if locations <= lax_parameters(request):
            return "lax-number-text"
        in_body = all(location[0] == "body" for location in locations)
        return "lax-json" if in_body and lax_body(request, got) else "unexplained"

    if fields - {"body"}:
        return "unexplained"
    wanted = details(wanted_body) if wanted_body is not None else None
    if wanted is None:
        try:
            wanted = details((CASES / f"{name}.body").read_text())
        except OSError:
            wanted = None
    if wanted is None or got is None:
        return "header-latin1" if latin1_header(headers, wanted_body, got_body) else "unexplained"
    too_deep = request.get("body", "").count("[") > 128 or request.get("body", "").count("{") > 128
    if too_deep and any("recursion limit" in json.dumps(error) for error in got):
        return "nesting-limit"
    reasons = compare_errors(request, wanted, got)
    if not reasons or "unexplained" in reasons:
        return "unexplained"
    return next(name for name in DIFFERENCES if name in reasons)


def latin1_header(headers: dict, wanted_body: str | None, got_body: str | None) -> bool:
    """Whether the only difference is a non-ASCII `X-Token` read as Latin-1
    by FastAPI and as UTF-8 by fastapi-rust."""
    token = headers.get("x-token", "")
    try:
        wanted, got = json.loads(wanted_body or ""), json.loads(got_body or "")
        fixed = wanted["token"].encode("latin-1").decode("utf-8")
    except (ValueError, KeyError, TypeError, AttributeError):
        return False
    return not token.isascii() and got == {**wanted, "token": fixed} and got["token"] == token


def main() -> int:
    source = Path(sys.argv[1]).read_text() if len(sys.argv) > 1 else sys.stdin.read()
    report = json.loads(source)
    groups: dict[str, list[str]] = {}
    for failure in report["failures"]:
        groups.setdefault(classify(failure), []).append(failure["case"])
    total, passed = report["total"], report["passed"]
    print(f"Identical answers: {passed} of {total} ({passed / total:.1%}).")
    print()
    print("| Difference | Cases | Kind | What differs | Example |")
    print("|---|---|---|---|---|")
    for name, (kind, description) in DIFFERENCES.items():
        if name in groups:
            print(f"| `{name}` | {len(groups[name])} | {kind} | {description} | `{groups[name][0]}` |")
    unexplained = groups.get("unexplained", [])
    if unexplained:
        print(f"| `unexplained` | {len(unexplained)} | | No rule explains these. | {', '.join(unexplained)} |")
    return 1 if unexplained else 0


if __name__ == "__main__":
    sys.exit(main())
