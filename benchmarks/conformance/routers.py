"""Routers, route options and enums, compared with FastAPI's.

The app below is also `src/bin/routers.rs`. Both get the same requests; the
status, the body and the log of the dependencies that ran must be equal, and
so must what the documents say of each route.
"""

import enum
import sys
from typing import Annotated

from dependencies import ask_fastapi, ask_rust, report, rust_server
from fastapi import APIRouter, Cookie, Depends, FastAPI, Header, HTTPException, Query
from pydantic import BaseModel

LOG: list[str] = []


class Color(str, enum.Enum):
    red = "red"
    green = "green"
    other = "it's"


class Item(BaseModel):
    color: Color
    colors: list[Color]
    maybe: Color | None = None
    count: int


def logged(name: str):
    async def run():
        LOG.append(name)

    return run


of_app, of_v1, of_users, of_route = map(logged, ("app", "v1", "users", "route"))


async def key(x_key: Annotated[int, Header()]):
    LOG.append("key")
    if x_key != 1:
        raise HTTPException(401, "Wrong key")


async def needs(need: int):
    LOG.append("needs")
    return need


async def org(org: int):
    LOG.append("org")
    return org


users = APIRouter(prefix="/users", tags=["users"], dependencies=[Depends(of_users)])


@users.get("", tags=["list", "users"])
async def list_users(color: Color = Color.green) -> Color:
    """Lists the users.

    The *newest* first.
    """
    LOG.append("handler")
    return color


@users.get("/", summary="With a slash", include_in_schema=False)
async def slash_users() -> str:
    return "slash"


@users.get("/{id}", dependencies=[Depends(of_route), Depends(needs)])
async def read_user_2x(id: int, need: Annotated[int, Depends(needs)]) -> int:
    """Not used."""
    LOG.append("handler")
    return id + need


@users.post("", summary="Create", description="D", operation_id="create", deprecated=True)
async def create_user(item: Item, q: int) -> Item:
    LOG.append("handler")
    return item


@users.get("/slash/")
async def slash() -> str:
    return "slash"


orgs = APIRouter(prefix="/orgs/{org}", dependencies=[Depends(org)])


@orgs.get("")
async def read_org(value: Annotated[int, Depends(org)]) -> int:
    return value


@orgs.get("/colors/{color}")
async def read_color(org: int, color: Color) -> Color:
    return color


v1 = APIRouter(prefix="/v1", tags=["v1"], dependencies=[Depends(of_v1), Depends(key)])
v1.include_router(users)

app = FastAPI(dependencies=[Depends(of_app)])
app.include_router(v1)
app.include_router(orgs, prefix="/old", tags=["old"], deprecated=True)
app.include_router(orgs)


@app.get("/colors")
async def colors(
    x_color: Annotated[Color, Header()],
    c: Annotated[list[Color], Query()] = [],
    cookie: Annotated[Color | None, Cookie()] = None,
) -> list[Color | None]:
    return [*c, x_color, cookie]


KEY = {"x-key": "1"}
JSON = {"content-type": "application/json"}
ITEM = '{"color": "red", "colors": ["green", "it\'s"], "maybe": null, "count": 1}'
WRONG = '{"color": "Red", "colors": ["green", 1, null, {}], "maybe": "x", "count": "x"}'
REQUESTS = [
    ("GET", "/v1/users", KEY, ""),
    ("GET", "/v1/users?color=it%27s", KEY, ""),
    ("GET", "/v1/users?color=RED", KEY, ""),
    ("GET", "/v1/users?color=", {}, ""),
    ("GET", "/v1/users?color=x", {"x-key": "2"}, ""),
    ("GET", "/v1/users/", KEY, ""),
    ("GET", "/v1/users/3?need=4", KEY, ""),
    ("GET", "/v1/users/x?need=x", {"x-key": "x"}, ""),
    ("GET", "/v1/users/x?need=1", KEY, ""),
    ("GET", "/v1/users/3", KEY, ""),
    ("GET", "/v1/users/3", {}, ""),
    ("GET", "/v1/users/slash", KEY, ""),
    ("GET", "/v1/users/slash/", KEY, ""),
    ("POST", "/v1/users?q=1", {**KEY, **JSON}, ITEM),
    ("POST", "/v1/users?q=1", {**KEY, **JSON}, WRONG),
    ("POST", "/v1/users?q=x", JSON, WRONG),
    ("POST", "/v1/users", {"x-key": "3", **JSON}, WRONG),
    ("DELETE", "/v1/users", {}, ""),
    ("GET", "/v1", {}, ""),
    ("GET", "/v1/nothing", KEY, ""),
    ("GET", "/orgs/4", {}, ""),
    ("GET", "/orgs/x", {}, ""),
    ("GET", "/orgs/4/colors/red", {}, ""),
    ("GET", "/orgs/x/colors/blue", {}, ""),
    ("GET", "/old/orgs/4/colors/green", {}, ""),
    ("GET", "/colors?c=red&c=green", {"x-color": "it's", "cookie": "cookie=red"}, ""),
    ("GET", "/colors?c=red&c=blue&c=", {"x-color": "x", "cookie": "cookie=y"}, ""),
    ("GET", "/colors", {}, ""),
]


def described(document: dict) -> dict:
    """What the document says of each operation, and the enums.

    Left out, because routers do not change them: titles, bounds, the
    responses, and the ``null`` of an optional parameter.
    """

    def kind(schema: dict) -> str:
        schema = schema.get("anyOf", [schema])[0]
        return schema.get("$ref") or schema["type"]

    fields = ("tags", "summary", "description", "operationId", "deprecated")
    operations = {
        f"{method} {path}": (
            {field: operation[field] for field in fields if field in operation},
            sorted(
                (p["in"], p["name"], p["required"], kind(p["schema"]))
                for p in operation.get("parameters", [])
            ),
        )
        for path, methods in document["paths"].items()
        for method, operation in methods.items()
    }
    color = document["components"]["schemas"]["Color"]
    return {**operations, "Color": (color["type"], color["enum"])}


def main() -> int:
    with rust_server("routers") as (port, document):
        pairs = [(r, ask_fastapi(*r, app, LOG), ask_rust(port, *r)) for r in REQUESTS]
    expected, found = described(app.openapi()), described(document)
    names = {**expected, **found}
    return report(pairs + [(n, expected.get(n), found.get(n)) for n in names])


if __name__ == "__main__":
    sys.exit(main())
