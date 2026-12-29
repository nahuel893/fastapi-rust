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

A parameter type can also carry constraints of its own: a newtype whose
`schema()` passes through `Constraints::apply` and whose `validate` checks
the same `Constraints`. A parameter of that type is checked against both:
first its type's `validate`, then its `Field`'s constraints. The schema
publishes both layers merged into one set, and that merged set is what is
judged when the app is built: a `Tiny` (at most 10) under `Field::new("n").ge(20)`
is refused (`Unsatisfiable: ge(20), le(10)`). The rule a type must follow
is that a type whose `schema()` carries constraints enforces them in its
`validate`; the crate then enforces them wherever it publishes them, in
`Query`, `Header`, `Cookie`, `Path` and `Json`.

A value outside the range of its type (`300` for a `u8`) is refused by the
type before any constraint is read. When a `le` or `ge` constraint replaced
the type's bound in the schema, the error names that constraint instead of
the type's bound, so it matches what the schema publishes: `u8` with
`ge(1).le(10)` and `300` answers `le 10`, and with `-1` answers `ge 1`.
With only `lt(5)` the schema still publishes the type's `maximum: 255`, so
`300` answers both `le 255` and `lt 5`.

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

A type that does not write `validate` gives the same answers as before
step 8. Inside `FastApi` every body type already implemented `Schema`, so
every handler that compiled still compiles. Outside it, the bound changed:
`fastapi_rust::Json<T>` as a plain `axum` extractor now needs `T: Schema`
(see "Known changes"); `axum::Json` remains for a type without a schema.
`Json::from_bytes`, which does not know about `validate`, is unchanged;
`Json::from_body` is `from_bytes` followed by `validate`, and is what the
extractor calls.

`#[derive(Schema)]` (step 7) generates `validate` too: it calls `validate`
on every field it publishes, at the field's JSON name after the `rename`
and `rename_all` rules, so the constraints of the fields' types (a
constrained newtype, the items of a `Vec`, the value of an `Option` or a
`Box`) are checked. Skipped fields are not read from the request, so they
are not checked. The derive does not read constraint attributes yet
(`#[schema(gt = 0)]`): a constraint on a field of a derived struct needs a
type that carries it, or a hand-written impl.

When the checks fail, the body is parsed a second time into a
`serde_json::Value` to take each `input` as it was sent, and each error is
located in it (`Loc::locate`, C6):

- a location the body has is kept, with the value there as `input`;
- a field the body does not have under that name, inside an object the body
  has, keeps its location, with that object as `input`, as Pydantic reports
  a field it did not find. That is a `#[serde(default)]` field left out
  (`{}` for a struct of two such strings reports `["body","first"]` and
  `["body","second"]`, each with `{}`), or a field sent under a serde
  alias (`{"old_name": "x"}` reports `["body","name"]`);
- any other location is cut to its longest prefix that exists in the body
  (`Loc::real_prefix`), so a `validate` that names a wrong key still points
  at a real value.

Details that are identical once located are reported once: serde also reads
a struct from an array of its fields, and `["", ""]` for that struct gives
one error at `["body"]`, not two.

The second parse can fail where the first did not: `serde_json` reads a
number beyond `f64` (`1e500`) into a field `T` ignores, but cannot hold it
in a `Value`. Then, and only when validation found errors, the answer is the
`json_invalid` error of that second read, as for a body that is not JSON. A
body that passes validation is never parsed twice, so it is accepted.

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

### A bound is a value of the field's type

A bound is converted once to the type of the value it constrains, and that
converted value is the only one used afterwards: it is published, checked,
reported in the error's `msg` and `ctx`, and judged when the app is built.

- On an `f32` field, a bound is the nearest `f32`: `gt(0.1)` is
  `gt(0.10000000149011612)`, published as `"exclusiveMinimum":
  0.10000000149011612`, and `?x=0.1` answers `Input should be greater than
  0.10000000149011612`. An integer `f32` cannot hold is rounded the same
  way: `gt(16_777_217)` is `gt(16777216.0)`.
- On an `f64` field, an integer `f64` cannot hold is the float it rounds
  to: `ge(2^53 + 1)` is `ge(9007199254740992.0)`. An integer the type holds
  exactly is published as written (`"minimum": 1`).
- On an integer field, a whole float is that integer (`gt(1.0)` on a `u32`
  is `gt(1)`), as Pydantic coerces it; a fractional one (`gt(0.5)`) is
  refused when the app is built (`NotInteger`).
- A float bound that becomes infinite in the field's type (`lt(1e39)` on an
  `f32`) is refused, as NaN and infinite bounds are (`NotFinite`).
- A number of a JSON body beyond the range of `f32` (`1e39`) is out of range,
  as in a parameter, with or without constraints. Up to version 0.2.0 it was
  accepted and stored as an infinity. An infinite `#[serde(default)]` of a
  field the body leaves out is still accepted, as FastAPI accepts a default.

The check made when the app is built works on these values: `ge(0.1).le(0.1)`
on an `f32` is one value and builds, a default of `0.1_f32` meets `le(0.1)`,
and two adjacent floats with exclusive bounds (`gt(1.0).lt(1.0000001)` on
an `f32`) leave no value and are refused.

What C5 claims is about the parsed value: a value of the field's type is
accepted exactly when it conforms to the published schema. The decimal text
of a request is rounded to the type before that (`1e-324` is `0` for an
`f64`, `16777217` is `16777216` for an `f32`), and that rounding is outside
the claim: a text between a bound and the next value of the type is judged
as the value it rounds to, while a JSON Schema validator judges the decimal
as written. A schema with a bound JSON cannot write is never served: such a
bound is refused when the app is built, and `apply` leaves it out.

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
| A fractional bound on an integer (`gt(0.5)` on `u32`) | refused at build (`NotInteger`) | Pydantic refuses to build it too ("must be coercible to an integer") |
| A whole float bound on an integer (`gt(1.0)` on `u32`) | taken as the integer (`exclusiveMinimum: 1`) | Pydantic coerces it the same way |
| A bound on a float field | converted to that float type, then used everywhere | see "A bound is a value of the field's type" |
| A `ge` or `le` that replaced the type's bound, and a value outside the type | the error names the constraint (`u8`, `ge(1).le(10)`, `300`: `le 10`) | the error matches the published schema |
| Constraint layers (a constrained type under a constrained `Field`, or two `apply` calls) | judged and published as one set, each layer checked | a value must meet both, so no value may be promised that one layer refuses |
| A length on a number, a bound on a string | refused at build (`NotApplicable`) | Pydantic fails at request time; a schema with such a keyword would mean nothing |
| A NaN value | violates every numeric bound | NaN compares false with everything. It cannot arrive from a request (a parameter refuses `nan`, JSON has no NaN); only a direct call to `Constraints::check` can pass one |
| An integer bound on a float value | `ctx` has the bound as a float (`{"gt":5.0}`), `msg` without fraction | Pydantic's output |
| Integer and float compared | exactly, without rounding (`2^53 + 1 > 2^53` holds) | a rounded comparison could accept a value the schema refuses |
| Order within one value | `le`, `lt`, `ge`, `gt`, `min_length`, `max_length` | Pydantic's order |
| Two violated constraints of one value | both reported | C4 asks for every violated constraint; Pydantic stops at the first |
| Order across values | parameters in declaration order; in a body, depth first in field order, list items by index | Pydantic's order; arguments are joined as in step 14 |
| `Path<T>` | the constraints of `T`'s schema are checked and published; no `Field` | see the known differences |

Errors found when the app is built are reported like every other
registration error, never as a panic:

```text
the handler declares the query parameter `n` with invalid constraints: no value of its type satisfies gt(5), lt(3)
the handler declares a request body with invalid constraints: `min_length` does not apply to a value of type integer
the schema `Impossible` has invalid constraints: no value of its type satisfies gt(5), lt(3)
```

They are `OperationError::InvalidConstraint` (a parameter, path parameters
included), `OperationError::InvalidBodyConstraint` (an inline body schema),
`OperationError::InvalidResponseConstraint` (an inline response schema) and
`SchemaError::InvalidConstraint` (a named schema), each carrying a
`ConstraintError`. Every schema an operation publishes goes through this
check.

## The cost

- **A field without constraints:** its `Field` holds `None` where the rules
  would be, and reading it costs one branch on that `None`, plus the call
  to its type's `validate`, empty for the built-in types. No allocation, no
  dynamic dispatch. A `Bound` takes 16 bytes, so a `Field<u32>` is 136
  bytes (a test pins it); `P::fields()` builds one per parameter on each
  request. A body type without `validate` calls the default,
  an empty function the compiler can inline; a `Vec` of such items loops
  over empty calls. Nothing is allocated.
- **A field with constraints:** one call through a function pointer (not a
  trait object) to measure the value, then up to six comparisons on the
  stack. Length constraints count the code points of the text, one pass
  over it. Nothing is allocated while the value passes.
- **A body:** `validate` walks the value once, building locations on the
  stack. Only when an error is found does anything allocate: the error
  itself, and the second parse of the body to report each `input` as sent.

The `validation` scenario of `docs/benchmarks.md` measures the constrained
path: two query parameters, one with length bounds and one with numeric
bounds, against the same checks written by hand in `axum` and against
FastAPI. The other scenarios declare no constraints and measure the
unconstrained path.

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
| `meet_accepts` | (C5) two constraint layers met into one set accept exactly what both accept |
| `realPrefix_resolves`, `realPrefix_of_resolves`, `realPrefix_stuck` (in `ErrorLoc.lean`) | the longest real prefix resolves to the value it returns, is the whole location when that resolves, and stops where the next step is missing |
| `locate_of_resolves`, `locate_spec` (in `ErrorLoc.lean`) | (C6) the location `Json::from_body` reports either resolves to the reported `input`, or is a key missing from the object that is the `input`; a location that resolves is kept whole |
| `fromBody_nodup`, `fromBody_complete`, `fromBody_sound` | (C4, C6) once located, every error `validate` found is reported, once, and nothing else |
| `fromBody_validate` | (C6) for a body that matches its type, locating changes nothing |
| `locate_input` | the `input` is decided by the location, so reporting identical details once is reporting each location and constraint once |

Each has a property test of the same name in snake case (`locate_input`
excepted: Rust compares whole details, which it justifies), run against the
real functions: in `crates/fastapi-rust/src/constraints.rs` for the flat
theorems, `crates/fastapi-rust/src/validation.rs` for `real_prefix` and
`locate`, and `crates/fastapi-rust/tests/constraints.rs` for the body:
`leaves_resolve` on the raw output of `Order::validate`, the others through
`Json::from_body` on generated orders and, for `from_body_nodup`,
`from_body_complete` and `from_body_sound`, on bodies with fields left out,
aliases and arrays.

C5 is stated for the parsed value (see above). Beyond the model, it is
tested on real parameters of `i64`, `u64`, `f32` and `f64`
(`published_iff_accepts_i64` and its siblings), with bounds and texts around
2^24, 2^53 and the ends of 64-bit integers, against an oracle that compares
exact decimal expansions: the parsed value is accepted exactly when it
conforms to the published schema, every published bound is a value of the
type, and every bound an error reports is the published one. Reverting the
conversion of bounds makes these tests fail.

What the proofs do not cover:

- **Floats.** The model's numbers are integers: Lean 4 without Mathlib has
  no real numbers. The conversion of bounds to the field's type, float
  bounds and values, the exact comparison of integers with floats, the
  emptiness check on adjacent floats and NaN are covered by property and
  unit tests.
- **The rounding of request text** to the field's type, which C5 leaves
  out (see above).
- **Code points.** A text is its length in the model; that Rust counts code
  points is tested.
- **The JSON form of the errors** (`msg`, `ctx`, `input`), which is compared
  with FastAPI's output in the integration tests.

## Known changes

Changes code written against step 7 may notice:

- **`Json<T>` as an extractor needs `T: Schema`.** `impl FromRequest for
  fastapi_rust::Json<T>` now has the bound `T: DeserializeOwned + Schema`,
  since `Schema` is where `validate` comes from. Inside `FastApi` nothing
  changes: a handler argument already had to implement `Schema` to be
  documented. Outside it, using `fastapi_rust::Json<T>` as a plain `axum`
  extractor for a type without a schema no longer compiles; `axum::Json`
  is the extractor for that.
- **`Schema` has a new provided method, `validate`.** It does nothing by
  default, so existing impls compile unchanged. A type that writes it is
  checked wherever it is read: `Json`, `Query`, `Header`, `Cookie` and
  `Path`. `#[derive(Schema)]` writes it from the fields' types.

## Known differences from FastAPI

| Case | FastAPI | fastapi-rust |
|------|---------|---------|
| Constraints on a path parameter (`Path(gt=0)`) | supported | only through the type: `Path<T>` reads positional values and has no `Field`, but a `T` whose schema carries constraints is checked against them |
| A bound on a float field that the type cannot hold (`gt=0.1` on a 32-bit float, an integer beyond 2^53 on a float) | Python floats are 64-bit; an integer bound is published as written | the bound is the nearest value of the field's type, published and reported as such |
| A body with a number beyond `f64` (`1e500`) in an ignored field, and a constraint error | the constraint error | `json_invalid`, from reading the body to locate the error |
| `fastapi_rust::Json<T>` as an `axum` extractor outside `FastApi` | n/a | needs `T: Schema` since this step (it needed only `DeserializeOwned` before); use `axum::Json` for a type without a schema |
| Two violated constraints of one value (`le=10, lt=5`, value 20) | the first one, `less_than_equal` | both, `less_than_equal` then `less_than` |
| A body with a type error and constraint errors | all reported | all reported, since [step 15](15-v1-gaps.md) |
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
