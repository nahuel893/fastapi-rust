"""The benchmark app written with FastAPI.

Every scenario in ``benchmarks/run.py`` has one route here, one in
``src/bin/bench_rastapi.rs`` and one in ``src/bin/bench_axum.rs``, all with the
same behavior. Handlers are ``async def`` so that they run on the event loop,
like the Rust handlers, instead of in a thread pool.
"""

from fastapi import FastAPI
from pydantic import BaseModel

app = FastAPI()


@app.get("/")
async def plain_json():
    """Scenario ``plain-json``."""
    return {"message": "Hello World"}


@app.get("/items/{item_id}")
async def path_param(item_id: int):
    """Scenario ``path-param``."""
    return {"item_id": item_id}


@app.get("/search")
async def query_params(q: str, skip: int = 0, limit: int = 10):
    """Scenario ``query-params``."""
    return {"q": q, "skip": skip, "limit": limit}


class Item(BaseModel):
    """The body of scenario ``json-body``."""

    name: str
    price: float
    tags: list[str] = []


@app.post("/items")
async def json_body(item: Item) -> Item:
    """Scenario ``json-body``."""
    return item


class User(BaseModel):
    """The response model of scenario ``response-model``."""

    id: int
    name: str
    email: str
    tags: list[str]


@app.get("/users/{user_id}", response_model=User)
async def response_model(user_id: int):
    """Scenario ``response-model``: the stored user holds a password, which
    ``response_model`` leaves out of the answer."""
    return {
        "id": user_id,
        "name": "Ada Lovelace",
        "email": "ada@example.com",
        "tags": ["admin", "math"],
        "password": "secret",
    }
