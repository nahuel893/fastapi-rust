"""The conformance app written with FastAPI: the reference behavior.

``src/bin/conformance.rs`` is the same app written with fastapi-rust. The
requests in ``cases.py`` are recorded against this app and replayed against
the Rust one; every answer that differs is either a bug or a difference listed
in ``docs/reliability.md``.

The first seven routes are the benchmark scenarios of ``fastapi/app.py``; the
rest cover what the benchmarks leave out: status codes, errors, constrained
bodies, optional parameters and the other HTTP methods.
"""

from typing import Annotated

from fastapi import Cookie, FastAPI, Header, HTTPException, Path, Query, Response
from pydantic import BaseModel, Field

app = FastAPI()


@app.get("/")
async def plain_json():
    return {"message": "Hello World"}


@app.get("/items/{item_id}")
async def path_param(item_id: int):
    return {"item_id": item_id}


@app.get("/search")
async def query_params(q: str, skip: int = 0, limit: int = 10):
    return {"q": q, "skip": skip, "limit": limit}


class Item(BaseModel):
    name: str
    price: float
    tags: list[str] = []


@app.post("/items")
async def json_body(item: Item) -> Item:
    return item


class User(BaseModel):
    id: int
    name: str
    email: str
    tags: list[str]


@app.get("/users/{user_id}", response_model=User)
async def response_model(user_id: int):
    return {
        "id": user_id,
        "name": "Ada Lovelace",
        "email": "ada@example.com",
        "tags": ["admin", "math"],
        "password": "secret",
    }


@app.get("/me")
async def headers_cookies(
    x_token: Annotated[str, Header()],
    session: Annotated[str, Cookie()],
    theme: Annotated[str, Cookie()],
):
    return {"token": x_token, "session": session, "theme": theme}


@app.get("/catalog")
async def validation(
    q: Annotated[str, Query(min_length=1, max_length=50)],
    limit: Annotated[int, Query(ge=1, le=100)] = 10,
):
    return {"q": q, "limit": limit}


class Product(BaseModel):
    name: Annotated[str, Field(min_length=1, max_length=20)]
    price: Annotated[float, Field(gt=0)]
    quantity: Annotated[int, Field(ge=0, le=1000)] = 1
    description: str | None = None


@app.post("/products", status_code=201)
async def create_product(product: Product) -> Product:
    return product


class Stored(BaseModel):
    item_id: int
    item: Item


@app.put("/items/{item_id}")
async def replace_item(item_id: Annotated[int, Path(ge=1)], item: Item) -> Stored:
    return Stored(item_id=item_id, item=item)


@app.delete("/items/{item_id}", status_code=204)
async def delete_item(item_id: int) -> Response:
    if item_id > 100:
        raise HTTPException(
            status_code=404, detail="Item not found", headers={"X-Error": "missing"}
        )
    return Response(status_code=204)


@app.get("/orders/{order_id}")
async def read_order(order_id: int):
    if order_id == 0:
        raise HTTPException(status_code=403, detail="Order zero is reserved")
    if order_id > 100:
        raise HTTPException(status_code=404, detail="Order not found")
    return {"order_id": order_id, "status": "shipped"}


@app.get("/optional")
async def optional_parameters(
    q: str | None = None,
    x_trace: Annotated[str | None, Header()] = None,
    session: Annotated[str | None, Cookie()] = None,
):
    return {"q": q, "trace": x_trace, "session": session}


@app.get("/flags/{flag}")
async def bool_path(flag: bool, ratio: float = 1.0):
    return {"flag": flag, "ratio": ratio}
