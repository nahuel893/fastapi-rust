"""The benchmark app written with FastAPI.

Every scenario in ``benchmarks/run.py`` has one route here, one in
``src/bin/bench_rastapi.rs`` and one in ``src/bin/bench_axum.rs``, all with the
same behavior. Handlers are ``async def`` so that they run on the event loop,
like the Rust handlers, instead of in a thread pool.
"""

from fastapi import FastAPI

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
