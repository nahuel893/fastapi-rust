"""Sorts every answer that differs from FastAPI's into a named difference.

Input: the JSON report of ``rust-anything app replay --json`` (a path, or
standard input). Output: a Markdown table, one row per difference, with the
number of cases and one example. A case no rule explains is listed under
``unexplained`` and makes the exit code 1, so a new difference cannot join the
known ones unnoticed.

The rules look at the request, at the answer FastAPI gave (the recorded case)
and at the answer fastapi-rust gave (the ``+`` side of the report's diff).
"""

from __future__ import annotations

import json
import sys
import tomllib
from pathlib import Path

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
    "json-error-text": (
        "by design",
        "Invalid JSON: same status, same `json_invalid` type; the parser's message and, by one "
        "character, the position differ (Python's `json` and `serde_json` word and count them "
        "differently).",
    ),
    "invalid-json-with-other-errors": (
        "by design",
        "Invalid JSON together with an invalid parameter: FastAPI reports only the JSON error, "
        "fastapi-rust reports both.",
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
        "`Allow` lists `GET,HEAD` where FastAPI lists `GET`.",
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


def actual_body(failure: dict) -> object | None:
    """The body fastapi-rust answered, when the report shows it as JSON."""
    for problem in failure["problems"]:
        if problem["field"] == "body":
            for line in problem["detail"].splitlines():
                if line.startswith("+ "):
                    try:
                        return json.loads(line[2:])
                    except ValueError:
                        return None
    return None


def details(body: object) -> list[dict] | None:
    if isinstance(body, dict) and isinstance(body.get("detail"), list):
        return body["detail"]
    return None


def locations(errors: list[dict]) -> list[str]:
    return sorted(json.dumps(error.get("loc")) for error in errors)


def classify(failure: dict) -> str:
    name = failure["case"]
    case = tomllib.loads((CASES / f"{name}.toml").read_text())
    request, expected_status = case["request"], case["response"]["status"]
    has_body = "body" in request or "body_base64" in request
    fields = {problem["field"] for problem in failure["problems"]}
    status = next((p["detail"] for p in failure["problems"] if p["field"] == "status"), "")

    if expected_status == 500:
        return "fastapi-500"
    if expected_status == 307:
        return "trailing-slash-redirect" if "%2F" not in request["path"] else "encoded-slash"
    if "415" in status:
        return "content-type-415"
    if request["method"] == "HEAD" or fields == {"header allow"}:
        return "head-and-allow"
    if status:
        if "%2F" in request["path"]:
            return "encoded-slash"
        if "422" in status and expected_status in (200, 201, 204, 404):
            return "lax-json" if has_body and request["method"] == "POST" else "lax-number-text"
        return "unexplained"

    try:
        expected = json.loads((CASES / f"{name}.body").read_text())
    except ValueError:
        return "unexplained"
    actual = actual_body(failure)
    wanted, got = details(expected), details(actual)
    if wanted is None or got is None:
        return "header-latin1" if "X-Token" in request.get("headers", {}) else "unexplained"
    if any(error["type"] == "json_invalid" for error in wanted):
        same = len(wanted) == len(got) and all(error["type"] == "json_invalid" for error in got)
        return "json-error-text" if same else "invalid-json-with-other-errors"
    if any(error["type"] == "json_invalid" and "recursion limit" in str(error.get("ctx")) for error in got):
        return "nesting-limit"
    wanted_at, got_at = locations(wanted), locations(got)
    if wanted_at == got_at:
        return "error-type-names"
    if set(got_at) < set(wanted_at):
        return "first-body-error-only"
    if set(got_at) > set(wanted_at):
        return "lax-number-text"
    # A parameter fastapi-rust rejects and FastAPI accepts changes which
    # error comes first without changing the status.
    if not has_body:
        return "lax-number-text"
    return "unexplained"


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
