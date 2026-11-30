# Step 8: value constraints

FastAPI lets a parameter or a model field say more than its type: `limit`
is an integer *between 1 and 100*, `name` is a string *of 1 to 8
characters*. The same declaration is checked on every request and published
in the OpenAPI document. This step adds the six constraints Pydantic calls
`gt`, `ge`, `lt`, `le`, `min_length` and `max_length` to query, header and
cookie parameters and to JSON bodies, with the same `422` bodies as FastAPI
and the same JSON Schema keywords.

## What FastAPI and Pydantic do

The behavior below was captured from FastAPI 0.165.0 with Pydantic 2.14.4
(pydantic-core 2.50.5). The app:

```python
@app.get("/items")
def items(limit: Annotated[int, Query(ge=1, le=100)] = 10,
          q: Annotated[Optional[str], Query(min_length=3, max_length=5)] = None): ...

@app.get("/floats")
def floats(x: Annotated[float, Query(gt=5)], y: Annotated[float, Query(lt=2.5)] = 0.0): ...

@app.get("/both")
def both(n: Annotated[int, Query(le=10, lt=5)]): ...

@app.get("/defaults")
def defaults(n: Annotated[int, Query(ge=10)] = 1): ...

@app.get("/hdr")
def hdr(x_token: Annotated[str, Header(min_length=4)],
        session: Annotated[str, Cookie(max_length=3)]): ...

class Item(BaseModel):
    name: str = Field(min_length=1, max_length=8)
    price: float = Field(gt=0)
    qty: int = Field(ge=1, le=10)
    note: Optional[str] = Field(default=None, max_length=3)

class Order(BaseModel):
    items: list[Item]
    code: str = Field(min_length=2)

@app.post("/orders")
def orders(order: Order): ...
```

What it answers (one line per request):

```text
GET /items?limit=0 -> 422 {"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}}]}
GET /items?q=ab -> 422 {"detail":[{"type":"string_too_short","loc":["query","q"],"msg":"String should have at least 3 characters","input":"ab","ctx":{"min_length":3}}]}
GET /items?q=😀😀😀 -> 200 {"limit":10,"q":"😀😀😀"}
GET /items?q=😀😀😀😀😀😀 -> 422 {"detail":[{"type":"string_too_long","loc":["query","q"],"msg":"String should have at most 5 characters","input":"😀😀😀😀😀😀","ctx":{"max_length":5}}]}
GET /items?limit=0&q=a -> 422 {"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}},{"type":"string_too_short","loc":["query","q"],"msg":"String should have at least 3 characters","input":"a","ctx":{"min_length":3}}]}
GET /floats?x=5 -> 422 {"detail":[{"type":"greater_than","loc":["query","x"],"msg":"Input should be greater than 5","input":"5","ctx":{"gt":5.0}}]}
GET /both?n=20 -> 422 {"detail":[{"type":"less_than_equal","loc":["query","n"],"msg":"Input should be less than or equal to 10","input":"20","ctx":{"le":10}}]}
GET /both?n=7 -> 422 {"detail":[{"type":"less_than","loc":["query","n"],"msg":"Input should be less than 5","input":"7","ctx":{"lt":5}}]}
GET /defaults -> 200 {"n":1}
GET /hdr x-token=abc session=abcd -> 422 {"detail":[{"type":"string_too_short","loc":["header","x-token"],"msg":"String should have at least 4 characters","input":"abc","ctx":{"min_length":4}},{"type":"string_too_long","loc":["cookie","session"],"msg":"String should have at most 3 characters","input":"abcd","ctx":{"max_length":3}}]}
POST /orders {"items": [{"name": "a", "price": 1, "qty": 1}, {"name": "b", "price": 1, "qty": 1}, {"name": "", "price": 0, "qty": 11, "note": "toolong"}], "code": "x"} -> 422 {"detail":[{"type":"string_too_short","loc":["body","items",2,"name"],"msg":"String should have at least 1 character","input":"","ctx":{"min_length":1}},{"type":"greater_than","loc":["body","items",2,"price"],"msg":"Input should be greater than 0","input":0,"ctx":{"gt":0.0}},{"type":"less_than_equal","loc":["body","items",2,"qty"],"msg":"Input should be less than or equal to 10","input":11,"ctx":{"le":10}},{"type":"string_too_long","loc":["body","items",2,"note"],"msg":"String should have at most 3 characters","input":"toolong","ctx":{"max_length":3}},{"type":"string_too_short","loc":["body","code"],"msg":"String should have at least 2 characters","input":"x","ctx":{"min_length":2}}]}
POST /orders {"items": [{"name": "ok", "price": "x", "qty": 0}], "code": "x"} -> 422 {"detail":[{"type":"float_parsing","loc":["body","items",0,"price"],"msg":"Input should be a valid number, unable to parse string as a number","input":"x"},{"type":"greater_than_equal","loc":["body","items",0,"qty"],"msg":"Input should be greater than or equal to 1","input":0,"ctx":{"ge":1}},{"type":"string_too_short","loc":["body","code"],"msg":"String should have at least 2 characters","input":"x","ctx":{"min_length":2}}]}
```

and publishes:

```text
/items [{"name": "limit", "in": "query", "required": false, "schema": {"type": "integer", "maximum": 100, "minimum": 1, "default": 10, "title": "Limit"}}, {"name": "q", "in": "query", "required": false, "schema": {"anyOf": [{"type": "string", "minLength": 3, "maxLength": 5}, {"type": "null"}], "title": "Q"}}]
/floats [{"name": "x", "in": "query", "required": true, "schema": {"type": "number", "exclusiveMinimum": 5, "title": "X"}}, ...]
Item {"properties": {"name": {"type": "string", "maxLength": 8, "minLength": 1, "title": "Name"}, "price": {"type": "number", "exclusiveMinimum": 0.0, "title": "Price"}, "qty": {"type": "integer", "maximum": 10.0, "minimum": 1.0, "title": "Qty"}, "note": {"anyOf": [{"type": "string", "maxLength": 3}, {"type": "null"}], "title": "Note"}}, ...}
```

Pydantic on its own (`TypeAdapter(...).validate_python(...)`), for the edge
cases:

```text
int gt=0.5:          SchemaError: Error building "int" validator: 'gt' must be coercible to an integer
float gt=1e20:       [{"type": "greater_than", "loc": [], "msg": "Input should be greater than 100000000000000000000", "input": 1.0, "ctx": {"gt": 1e+20}}]
float gt=-1e-7:      [{"type": "greater_than", "loc": [], "msg": "Input should be greater than -0.0000001", "input": -1.0, "ctx": {"gt": -1e-07}}]
float lt=inf:        OK 1.0
float gt=nan:        [{"type": "greater_than", "loc": [], "msg": "Input should be greater than NaN", "input": 1.0, "ctx": {"gt": NaN}}]
int gt=5, lt=3:      [{"type": "less_than", "loc": [], "msg": "Input should be less than 3", "input": 4, "ctx": {"lt": 3}}]
int min_length=3:    TypeError: Unable to apply constraint 'min_length' to supplied value 4
str max_length=2:    [{"type": "string_too_long", "loc": [], "msg": "String should have at most 2 characters", "input": "é😀a", "ctx": {"max_length": 2}}]
int le=10, lt=5, ge=7, value 20: [{"type": "less_than_equal", "loc": [], "msg": "Input should be less than or equal to 10", "input": 20, "ctx": {"le": 10}}]
Optional[int] ge=1, value None: OK None
```

What that shows:

- Lengths count Unicode code points: three emoji (12 bytes) pass
  `max_length=5`, six do not.
- `msg` says "1 character", singular, and "N characters" otherwise.
- The `input` of a parameter is the text sent (`"0"`); in a body it is the
  JSON value sent (`0`, not `0.0`, for a `float` field).
- For a `float` field `ctx` holds the bound as a float (`{"gt":0.0}`); `msg`
  writes it without a fraction (`greater than 0`).
- A value is checked against its constraints in the order `le`, `lt`, `ge`,
  `gt`, then the lengths, and Pydantic reports only the first one violated.
- Defaults are not checked: `default=1, ge=10` serves `1`.
- `None` passes the constraints of an `Optional`.
- Bounds that no value meets (`gt=5, lt=3`) are accepted; a NaN bound is
  accepted and refuses every value; a fractional bound on an `int` refuses
  to build; a length on an `int` fails only when a value is checked.
- In a body every violation of every field is reported, type errors
  included, depth first in field order.

## What fastapi-rust does

### Parameters

A `Field` takes the constraints as builders. The `/items` app above:

```rust
impl Params for Page {
    type Values = (u32, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("limit").default(10).ge(1).le(100),
            Field::new("q").min_length(3).max_length(5),
        )
    }
    // ...
}
```

This works the same in `Query<T>`, `Header<T>` and `Cookie<T>`, and the `422`
bodies are FastAPI's, byte for byte (the tests in
`crates/fastapi-rust/tests/constraints.rs` compare whole bodies):

```text
GET /items?limit=0&q=a -> 422 {"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}},{"type":"string_too_short","loc":["query","q"],"msg":"String should have at least 3 characters","input":"a","ctx":{"min_length":3}}]}
```

The builders exist only for types a constraint can read: integers, floats,
`String` and `Option` of those (the trait `Constrainable`). `Vec` parameters
cannot take constraints: `Field::<Vec<u8>>::new("n").ge(1)` does not compile.

### JSON bodies

A body type says how to check itself with a new method of `Schema`,
`validate`, which does nothing unless the type writes one. `Json<T>` calls it
after `serde` has built the value. `Option` checks its value when it has
one, `Vec` checks each item under its index, and a struct checks its fields:

```rust
impl Item {
    fn name_rules() -> Constraints {
        Constraints::new().min_length(1).max_length(8)
    }
    fn price_rules() -> Constraints {
        Constraints::new().gt(0)
    }
}

impl Schema for Item {
    // `schema` and `definitions` as in step 6, with each field's schema
    // passed through its rules:
    //     .required("name", Self::name_rules().apply(definitions.schema_of::<String>()))

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::name_rules().check(&self.name, at.key("name"), errors);
        Self::price_rules().check(&self.price, at.key("price"), errors);
    }
}

impl Schema for Order {
    // ...
    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        self.items.validate(at.key("items"), errors);
        Self::code_rules().check(&self.code, at.key("code"), errors);
    }
}
```

`At` is the location being checked, built on the stack as a chain of
borrowed steps; it only becomes a `Loc` when an error is pushed. This is the
form a `#[derive(Schema)]` can generate from field attributes. The order
request above gets FastAPI's body, byte for byte: five errors, from
`["body","items",2,"name"]` to `["body","code"]`, each with the value as
sent as `input`.

A type that does not write `validate` behaves as before step 8: every type
that worked with `Json<T>` still works, with the same answers.
`Json::from_bytes`, which does not know about `validate`, is unchanged;
`Json::from_body` is `from_bytes` followed by `validate`, and is what the
extractor calls.

When the checks fail, the body is parsed a second time into a
`serde_json::Value` to take each `input` as it was sent, and each location is
cut to its longest prefix that exists in the body (`Loc::real_prefix`), so a
`validate` that names a wrong key still produces a location that points at
a real value (C6).

## One source of truth

A constraint is stated once and both the check and the schema come from that
one value:

- A parameter keeps its constraints in its `Field`. Reading the parameter
  checks them; `parameter()` passes the field's schema through
  `Constraints::apply`, which adds the keywords.
- A body field's constraints are a `Constraints` value (`Item::name_rules`
  above) that `definitions` passes to `apply` and `validate` passes to
  `check`.

| Constraint | Check | Keyword |
|---|---|---|
| `gt(b)` | value > b | `exclusiveMinimum: b` |
| `ge(b)` | value ≥ b | `minimum: b` |
| `lt(b)` | value < b | `exclusiveMaximum: b` |
| `le(b)` | value ≤ b | `maximum: b` |
| `min_length(n)` | at least n code points | `minLength: n` |
| `max_length(n)` | at most n code points | `maxLength: n` |

When the type's schema already has the keyword (the `minimum: 0` and
`maximum: 255` of a `u8`), the tighter bound is published, once. For an
`Option<T>` the keywords go on `T`'s side of the `anyOf`, as in FastAPI.

## Decisions

| Case | Behavior | Why |
|---|---|---|
| String length | Unicode code points (`chars().count()`) | what Pydantic and JSON Schema count |
| `Option` with constraints | `None`, or an absent parameter, passes them | Pydantic does the same |
| A default that breaks the constraints (`default(1).ge(10)`) | the route is refused when the app is built (`DefaultViolates`) | FastAPI serves such a default unchecked; refusing it keeps C5 true for every value the handler can see |
| Defaults that meet the constraints | not checked per request | they were checked once, at build |
| A bound wider than the type (`u8` with `le(1000)`) | the type's range still applies: `300` is the type's error, `le 255`; the schema shows `maximum: 255` | the check runs on the converted value, the schema keeps the tighter bound |
| A bound outside the type (`u8` with `ge(300)`) | refused at build (`Unsatisfiable`) | no `u8` meets it |
| `gt(5).lt(3)`, `gt(1).lt(2)` on an integer, `min_length(5).max_length(3)` | refused at build (`Unsatisfiable`) | Pydantic accepts them and refuses every value; an endpoint nobody can call is a mistake |
| A NaN or infinite bound | refused at build (`NotFinite`) | it has no JSON form, and a NaN bound refuses every value |
| A fractional bound on an integer (`gt(0.5)` on `u32`) | refused at build (`NotInteger`) | Pydantic refuses to build it too |
| A length on a number, a bound on a string | refused at build (`NotApplicable`) | Pydantic fails at request time; a schema with such a keyword would mean nothing |
| A NaN value | violates every numeric bound | NaN compares false with everything. It cannot arrive from a request (a parameter refuses `nan`, JSON has no NaN); only a direct call to `Constraints::check` can pass one |
| An integer bound on a float value | `ctx` has the bound as a float (`{"gt":5.0}`), `msg` without fraction | Pydantic's output |
| Integer and float compared | exactly, without rounding (`2^53 + 1 > 2^53` holds) | a rounded comparison could accept a value the schema refuses |
| Order within one value | `le`, `lt`, `ge`, `gt`, `min_length`, `max_length` | Pydantic's order |
| Two violated constraints of one value | both reported | C4 asks for every violated constraint; Pydantic stops at the first |
| Order across values | parameters in declaration order; in a body, depth first in field order, list items by index | Pydantic's order; arguments are joined as in step 14 |
| `Path<T>` | no constraints | see the known differences |

Errors found when the app is built are reported like every other
registration error, never as a panic:

```text
the handler declares the query parameter `n` with invalid constraints: no value of its type satisfies gt(5), lt(3)
the handler declares a request body with invalid constraints: `min_length` does not apply to a value of type integer
the schema `Impossible` has invalid constraints: no value of its type satisfies gt(5), lt(3)
```

They are `OperationError::InvalidConstraint` (a parameter),
`OperationError::InvalidBodyConstraint` (an inline body schema) and
`SchemaError::InvalidConstraint` (a named schema), each carrying a
`ConstraintError`.

## The cost

- **A field without constraints:** its `Field` holds `None` where the rules
  would be, and reading it costs one branch on that `None`. No allocation,
  no dynamic dispatch. A body type without `validate` calls the default,
  an empty function the compiler can inline; a `Vec` of such items loops
  over empty calls. Nothing is allocated.
- **A field with constraints:** one call through a function pointer (not a
  trait object) to measure the value, then up to six comparisons on the
  stack. Length constraints count the code points of the text, one pass
  over it. Nothing is allocated while the value passes.
- **A body:** `validate` walks the value once, building locations on the
  stack. Only when an error is found does anything allocate: the error
  itself, and the second parse of the body to report each `input` as sent.

The benchmark scenarios of `docs/benchmarks.md` declare no constraints, so
they measure the unconstrained path; no new scenario was added for this
step.

## The proofs (critical algorithms C4, C5 and C6)

`proofs/FastapiRustProofs/Constraints.lean` models `Constraints`, its check
(`violations`), the keywords it publishes (`keywords`, `merge`), the check
made when the app is built (`satisfiable`) and the walk of a body
(`Node.validate`). `meets` (what each constraint means) and `conforms` (what
each JSON Schema keyword means) are written from their definitions, not
from the code.

| Theorem | What it says |
|---|---|
| `violations_sound` | (C4) every reported constraint is violated |
| `violations_complete` | (C4) every violated constraint is reported |
| `violations_nodup` | (C4) each at most once, in the fixed order |
| `violations_nil_iff` | a value is accepted exactly when it meets every constraint |
| `check_iff_conforms` | (C5) the check accepts exactly what the published keywords accept |
| `merge_conforms`, `published_conforms` | (C5) merging a keyword into a schema that has it keeps exactly what both accept |
| `published_iff_accepts` | (C5) an integer parameter is accepted exactly when it conforms to its published schema: its type's range and its constraints |
| `satisfiable_iff`, `length_satisfiable_iff` | a set is refused at build exactly when no value of the type meets it |
| `validate_eq_leaves` | (C4) a body's report is every violation of every constrained value, in walk order, and nothing else |
| `validate_nodup` | (C4) no error of a body is reported twice |
| `leaves_resolve` | (C6) every constrained value is found in the JSON at the location its errors carry |
| `realPrefix_resolves`, `realPrefix_of_resolves` (in `ErrorLoc.lean`) | (C6) the location `Json::from_body` reports always resolves to the reported `input`, and a location that resolves is kept whole |

Each has a property test of the same name (`real_prefix_resolves` and
`real_prefix_of_resolves` for the last two), run against the real functions:
in `crates/fastapi-rust/src/constraints.rs` for the flat theorems,
`crates/fastapi-rust/src/validation.rs` for `real_prefix`, and
`crates/fastapi-rust/tests/constraints.rs` for the body, through
`Json::from_body` on generated orders.

What the proofs do not cover:

- **Floats.** The model's numbers are integers: Lean 4 without Mathlib has
  no real numbers. Float bounds and values, the exact comparison of
  integers with floats, and NaN are covered by property and unit tests.
  The emptiness check for floats compares the bounds as an interval and
  does not notice two adjacent floats with no float between them
  (`gt(1.0).lt(1.0000000000000002)` is accepted and refuses every value).
- **Code points.** A text is its length in the model; that Rust counts code
  points is tested.
- **The JSON form of the errors** (`msg`, `ctx`, `input`), which is compared
  with FastAPI's output in the integration tests.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Constraints on a path parameter (`Path(gt=0)`) | supported | not available: `Path<T>` reads positional values and has no `Field` to declare them on |
| Two violated constraints of one value (`le=10, lt=5`, value 20) | the first one, `less_than_equal` | both, `less_than_equal` then `less_than` |
| A body with a type error and constraint errors | all reported | only the type error: serde stops at the first problem, and `validate` runs only on a value serde built |
| A default that breaks the constraints | served | the route is refused at build |
| A set no value meets (`gt=5, lt=3`), a NaN or infinite bound | accepted | the route is refused at build |
| A length on a number | `TypeError` at request time | the route is refused at build |
| Constraints on a repeated parameter (`Vec<T>`) | not compared in this step | not available (`Vec` is not `Constrainable`) |
| `Optional` parameter schema | `anyOf: [{string, minLength...}, null]` | the schema of the type with its keywords, `required: false`, as for every `Option` parameter (step 5) |
| Integer bounds in a body model | published as floats (`"maximum": 10.0`) | published as written (`"maximum": 10`) |
| A `float` field's schema | `{"type": "number", "exclusiveMinimum": 0.0}` | also `format: double` and the `f64` range (step 6), next to `exclusiveMinimum: 0` |
| `title` in each schema | present | none |

## Running it

```bash
cargo test -p fastapi-rust --test constraints
cargo test -p fastapi-rust --lib constraints
cargo run -p fastapi-rust --example validation
cd proofs && ~/.elan/bin/lake build
```

To capture FastAPI's answers again, run the app above under the FastAPI of
the benchmarks with `uv run --project benchmarks/fastapi python <script>`,
calling it through its ASGI interface (no HTTP client is installed there).
