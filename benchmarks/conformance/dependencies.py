"""Compares how dependencies behave in FastAPI and in fastapi-rust.

The app below is also written in ``src/bin/dependencies.rs``. Each request is
sent to both, and three things must be equal: the status, the body and the
log of what ran, cleanups included. Then the parameters of every route in the
two OpenAPI documents, in any order.

    cargo build --release --bin dependencies   # in benchmarks/
    fastapi/.venv/bin/python conformance/dependencies.py

Known differences, which no request here shows (see
``docs/guide/16-dependencies.md``): fastapi-rust runs the cleanups before it
sends the answer, and a cleanup that fails changes it; it resolves the
dependencies before it finds that the body is not JSON.
"""

import asyncio
import contextlib
import http.client
import json
import pathlib
import socket
import subprocess
import sys
import time
from typing import Annotated

from fastapi import Depends, FastAPI, Header, HTTPException, Query
from fastapi.responses import JSONResponse
from pydantic import BaseModel

app = FastAPI()
LOG: list[str] = []


async def db():
    LOG.append("db open")
    try:
        yield 7
    except Exception:
        LOG.append("db rollback")
        raise
    LOG.append("db commit")


async def user(db: Annotated[int, Depends(db)], x_token: Annotated[str | None, Header()] = None):
    LOG.append("user open")
    try:
        if x_token != "secret":
            raise HTTPException(401, "Invalid token")
        yield db + 1
    except Exception:
        LOG.append("user rollback")
        raise
    LOG.append("user commit")


async def q(q: int):
    LOG.append("q")
    return q


async def a(q: Annotated[int, Depends(q)]):
    LOG.append("a")
    return q


async def b(q: Annotated[int, Depends(q)]):
    LOG.append("b")
    return q + 1


async def d1(dq: int, dh: Annotated[int, Header()]):
    return dq + dh


async def d2(eq: int, d1: Annotated[int, Depends(d1)]):
    return eq + d1


async def item(id: int):
    return id * 2


class Item(BaseModel):
    a: int


@app.get("/me")
async def me(user: Annotated[int, Depends(user)], db: Annotated[int, Depends(db)]) -> list[int]:
    return [user, db]


@app.get("/guarded")
async def guarded(q: int, user: Annotated[int, Depends(user)]) -> int:
    return q + user


@app.get("/shared")
async def shared(a: Annotated[int, Depends(a)], b: Annotated[int, Depends(b)]) -> list[int]:
    return [a, b]


@app.get("/same")
async def same(own: Annotated[int, Query(alias="q")], q: Annotated[int, Depends(q)]) -> list[int]:
    return [own, q]


@app.post("/order/{p}")
async def order(
    p: int, q: int, h: Annotated[int, Header()], d2: Annotated[int, Depends(d2)], item: Item
) -> list[int]:
    return [p, q, h, d2, item.a]


@app.get("/items/{id}")
async def read_item(id: int, item: Annotated[int, Depends(item)]) -> list[int]:
    return [id, item]


@app.get("/raise/{code}")
async def raise_(code: int, _: Annotated[int, Depends(db)]) -> int:
    raise HTTPException(code, "raised")


@app.get("/give/{code}")
async def give(code: int, _: Annotated[int, Depends(db)]):
    return JSONResponse("given", code)


JSON = {"content-type": "application/json"}
TOKEN = {"x-token": "secret"}
REQUESTS = [
    ("GET", "/me", TOKEN, ""),
    ("GET", "/me", {}, ""),
    ("GET", "/guarded?q=1", TOKEN, ""),
    ("GET", "/guarded?q=x", TOKEN, ""),
    ("GET", "/guarded?q=x", {}, ""),
    ("GET", "/guarded", {}, ""),
    ("GET", "/shared?q=1", {}, ""),
    ("GET", "/shared?q=x", {}, ""),
    ("GET", "/shared", {}, ""),
    ("GET", "/same?q=1", {}, ""),
    ("GET", "/same?q=x", {}, ""),
    ("POST", "/order/1?q=2&dq=3&eq=4", {"h": "5", "dh": "6", **JSON}, '{"a": 7}'),
    ("POST", "/order/x?q=x&dq=x&eq=x", {"h": "x", "dh": "x", **JSON}, '{"a": "x"}'),
    ("POST", "/order/1", JSON, "{}"),
    ("POST", "/order/x?dq=1", {"dh": "1", **JSON}, '{"a": 1}'),
    ("GET", "/items/4", {}, ""),
    ("GET", "/items/x", {}, ""),
    *[("GET", f"/raise/{code}", {}, "") for code in (307, 400, 404, 500)],
    *[("GET", f"/give/{code}", {}, "") for code in (200, 302, 404, 500)],
    ("GET", "/give/x", {}, ""),
]


def ask_fastapi(method: str, target: str, headers: dict, body: str, app=app, log=LOG):
    """Runs one request through the ASGI app, its cleanups included."""
    path, _, query = target.partition("?")
    sent = []

    async def receive():
        return {"type": "http.request", "body": body.encode(), "more_body": False}

    async def send(message):
        sent.append(message)

    scope = {
        "type": "http",
        "http_version": "1.1",
        "method": method,
        "path": path,
        "raw_path": path.encode(),
        "query_string": query.encode(),
        "headers": [(k.encode(), v.encode()) for k, v in headers.items()],
        "scheme": "http",
        "server": ("test", 80),
        "client": ("test", 1),
        "root_path": "",
    }
    log.clear()
    asyncio.run(app(scope, receive, send))
    content = b"".join(message.get("body", b"") for message in sent)
    return sent[0]["status"], json.loads(content or b"null"), list(log)


def ask_rust(port: int, method: str, target: str, headers: dict, body: str):
    def send(*request):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        connection.request(*request)
        response = connection.getresponse()
        return response.status, json.loads(response.read() or b"null")

    status, content = send(method, target, body or None, headers)
    return status, content, send("GET", "/log")[1]


def parameters(document: dict) -> dict:
    """The location, name, type and need of the parameters of every operation.

    Left out, because no dependency changes them: titles and bounds, and the
    ``null`` that FastAPI adds to the type of an optional parameter.
    """

    def kind(schema: dict) -> str:
        return schema.get("type") or schema["anyOf"][0]["type"]

    return {
        path: sorted(
            (p["in"], p["name"], p["required"], kind(p["schema"]))
            for operation in operations.values()
            for p in operation.get("parameters", [])
        )
        for path, operations in document["paths"].items()
        if path != "/log"
    }


@contextlib.contextmanager
def rust_server(name: str):
    """Runs the app `name` of `benchmarks/src/bin`: its port and document."""
    binary = pathlib.Path(__file__).parents[1] / "target/release" / name
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    server = subprocess.Popen([binary, str(port)])
    try:
        for _ in range(100):
            try:
                document = ask_rust(port, "GET", "/openapi.json", {}, "")[1]
                break
            except ConnectionError:
                time.sleep(0.05)
        yield port, document
    finally:
        server.kill()


def report(pairs) -> int:
    """Prints the (what, expected, found) that differ, and counts."""
    pairs = list(pairs)
    different = [pair for pair in pairs if pair[1] != pair[2]]
    for what, expected, found in different:
        print(f"{what}\n  FastAPI:      {expected}\n  fastapi-rust: {found}")
    print(f"{len(pairs) - len(different)} of {len(pairs)} identical")
    return 1 if different else 0


def main() -> int:
    with rust_server("dependencies") as (port, document):
        pairs = [(r, ask_fastapi(*r), ask_rust(port, *r)) for r in REQUESTS]
    expected, found = parameters(app.openapi()), parameters(document)
    return report(pairs + [(path, expected[path], found[path]) for path in expected])


if __name__ == "__main__":
    sys.exit(main())
