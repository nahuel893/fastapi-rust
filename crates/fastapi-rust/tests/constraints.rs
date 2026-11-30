//! Value constraints (`gt`, `ge`, `lt`, `le`, `min_length`, `max_length`),
//! through the public API.
//!
//! The expected `422` bodies were captured from FastAPI 0.165.0 with
//! Pydantic 2.14.4 for the same declarations (see
//! `docs/guide/08-validation.md`); where fastapi-rust differs on purpose, the
//! test says so.

// The helpers below are not `#[test]` functions, so clippy's test exemption
// does not reach them. A failed `unwrap` there is a failed test.
#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode, header};
use fastapi_rust::{
    At, ConstraintError, Constraints, Cookie, Definitions, ErrorDetail, FastApi, Field, Header,
    Json, JsonSchema, ObjectSchema, OperationError, ParamValues, ParameterLocation, Params, Query,
    RouteError, Schema, SchemaError,
};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Sends `request` to the app in-process; returns the status and the body.
async fn send(app: FastApi, request: Request<Body>) -> (StatusCode, String) {
    let response = app.into_router().unwrap().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// `GET uri`, with `headers`.
async fn get(app: FastApi, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
    let mut request = Request::builder().uri(uri);
    for (name, value) in headers {
        request = request.header(*name, HeaderValue::from_str(value).unwrap());
    }
    send(app, request.body(Body::empty()).unwrap()).await
}

/// `POST uri` with a JSON `body`.
async fn post(app: FastApi, uri: &str, body: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    send(app, request).await
}

/// The OpenAPI document of `app`.
async fn openapi(app: FastApi) -> Value {
    let (_, body) = get(app, "/openapi.json", &[]).await;
    serde_json::from_str(&body).unwrap()
}

/// The text of the `parameters` of `GET path` in the OpenAPI document.
async fn parameters(app: FastApi, path: &str) -> String {
    openapi(app).await["paths"][path]["get"]["parameters"].to_string()
}

/// The errors reported when `app` is built.
fn build_errors(app: FastApi) -> Vec<RouteError> {
    app.into_router().unwrap_err().errors().to_vec()
}

/// The errors of building `app`, whose one route is `GET /q`.
fn query_error(app: FastApi) -> Vec<RouteError> {
    build_errors(app)
}

// ---------------------------------------------------------------------------
// Query parameters
// ---------------------------------------------------------------------------

/// `limit: int = Query(10, ge=1, le=100)`,
/// `q: str | None = Query(None, min_length=3, max_length=5)`.
struct Page {
    limit: u32,
    q: Option<String>,
}

impl Params for Page {
    type Values = (u32, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("limit").default(10).ge(1).le(100),
            Field::new("q").min_length(3).max_length(5),
        )
    }

    fn from_values((limit, q): Self::Values) -> Self {
        Self { limit, q }
    }
}

fn items() -> FastApi {
    FastApi::new().get("/items", |Query(page): Query<Page>| async move {
        Json(json!({"limit": page.limit, "q": page.q}))
    })
}

#[tokio::test]
async fn values_within_the_query_constraints_reach_the_handler() {
    assert_eq!(
        get(items(), "/items?limit=100&q=abc", &[]).await,
        (StatusCode::OK, r#"{"limit":100,"q":"abc"}"#.to_owned())
    );
    assert_eq!(
        get(items(), "/items?limit=1&q=abcde", &[]).await,
        (StatusCode::OK, r#"{"limit":1,"q":"abcde"}"#.to_owned())
    );
}

#[tokio::test]
async fn an_absent_optional_parameter_fires_no_constraint() {
    assert_eq!(
        get(items(), "/items", &[]).await,
        (StatusCode::OK, r#"{"limit":10,"q":null}"#.to_owned())
    );
}

#[tokio::test]
async fn a_value_below_ge_is_reported_as_fastapi_reports_it() {
    let (status, body) = get(items(), "/items?limit=0", &[]).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}}]}"#
    );
}

#[tokio::test]
async fn a_value_above_le_is_reported_as_fastapi_reports_it() {
    let (_, body) = get(items(), "/items?limit=101", &[]).await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"less_than_equal","loc":["query","limit"],"msg":"Input should be less than or equal to 100","input":"101","ctx":{"le":100}}]}"#
    );
}

#[tokio::test]
async fn a_value_its_type_refuses_is_not_checked_against_the_constraints() {
    let (_, body) = get(items(), "/items?limit=abc", &[]).await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"int_parsing","loc":["query","limit"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"abc"}]}"#
    );
}

#[tokio::test]
async fn strings_too_short_and_too_long_are_reported_as_fastapi_reports_them() {
    let (_, short) = get(items(), "/items?q=ab", &[]).await;
    let (_, long) = get(items(), "/items?q=abcdef", &[]).await;

    assert_eq!(
        short,
        r#"{"detail":[{"type":"string_too_short","loc":["query","q"],"msg":"String should have at least 3 characters","input":"ab","ctx":{"min_length":3}}]}"#
    );
    assert_eq!(
        long,
        r#"{"detail":[{"type":"string_too_long","loc":["query","q"],"msg":"String should have at most 5 characters","input":"abcdef","ctx":{"max_length":5}}]}"#
    );
}

#[tokio::test]
async fn string_length_counts_code_points_not_bytes() {
    // Three code points, six bytes; three code points, twelve bytes.
    assert_eq!(
        get(items(), "/items?q=%C3%A9%C3%A9%C3%A9", &[]).await,
        (StatusCode::OK, r#"{"limit":10,"q":"ééé"}"#.to_owned())
    );
    assert_eq!(
        get(
            items(),
            "/items?q=%F0%9F%98%80%F0%9F%98%80%F0%9F%98%80",
            &[]
        )
        .await,
        (StatusCode::OK, r#"{"limit":10,"q":"😀😀😀"}"#.to_owned())
    );
    // Six code points: one too many.
    let (_, body) = get(
        items(),
        "/items?q=%F0%9F%98%80%F0%9F%98%80%F0%9F%98%80%F0%9F%98%80%F0%9F%98%80%F0%9F%98%80",
        &[],
    )
    .await;
    assert_eq!(
        body,
        r#"{"detail":[{"type":"string_too_long","loc":["query","q"],"msg":"String should have at most 5 characters","input":"😀😀😀😀😀😀","ctx":{"max_length":5}}]}"#
    );
}

#[tokio::test]
async fn every_failing_parameter_of_a_group_is_reported_in_declaration_order() {
    let (_, body) = get(items(), "/items?limit=0&q=a", &[]).await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}},{"type":"string_too_short","loc":["query","q"],"msg":"String should have at least 3 characters","input":"a","ctx":{"min_length":3}}]}"#
    );
}

#[tokio::test]
async fn query_constraints_are_published_in_the_parameter_schemas() {
    assert_eq!(
        parameters(items(), "/items").await,
        r#"[{"name":"limit","in":"query","required":false,"schema":{"type":"integer","minimum":1,"maximum":100,"default":10}},{"name":"q","in":"query","required":false,"schema":{"type":"string","minLength":3,"maxLength":5}}]"#
    );
}

/// `x: float = Query(gt=5)`, `y: float = Query(0.0, lt=2.5)`.
struct Floats {
    x: f64,
    y: f64,
}

impl Params for Floats {
    type Values = (f64, f64);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x").gt(5), Field::new("y").default(0.0).lt(2.5))
    }

    fn from_values((x, y): Self::Values) -> Self {
        Self { x, y }
    }
}

fn floats() -> FastApi {
    FastApi::new().get("/floats", |Query(f): Query<Floats>| async move {
        Json(json!({"x": f.x, "y": f.y}))
    })
}

#[tokio::test]
async fn float_bounds_are_reported_as_floats_in_ctx_as_fastapi_does() {
    let (_, equal) = get(floats(), "/floats?x=5", &[]).await;
    let (_, both) = get(floats(), "/floats?x=4.5&y=3", &[]).await;
    let (_, at_lt) = get(floats(), "/floats?x=6&y=2.5", &[]).await;

    assert_eq!(
        equal,
        r#"{"detail":[{"type":"greater_than","loc":["query","x"],"msg":"Input should be greater than 5","input":"5","ctx":{"gt":5.0}}]}"#
    );
    assert_eq!(
        both,
        r#"{"detail":[{"type":"greater_than","loc":["query","x"],"msg":"Input should be greater than 5","input":"4.5","ctx":{"gt":5.0}},{"type":"less_than","loc":["query","y"],"msg":"Input should be less than 2.5","input":"3","ctx":{"lt":2.5}}]}"#
    );
    assert_eq!(
        at_lt,
        r#"{"detail":[{"type":"less_than","loc":["query","y"],"msg":"Input should be less than 2.5","input":"2.5","ctx":{"lt":2.5}}]}"#
    );
    assert_eq!(
        get(floats(), "/floats?x=5.5&y=2.4", &[]).await,
        (StatusCode::OK, r#"{"x":5.5,"y":2.4}"#.to_owned())
    );
}

#[tokio::test]
async fn float_constraints_are_published_next_to_the_type_range() {
    assert_eq!(
        parameters(floats(), "/floats").await,
        r#"[{"name":"x","in":"query","required":true,"schema":{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308,"exclusiveMinimum":5}},{"name":"y","in":"query","required":false,"schema":{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308,"exclusiveMaximum":2.5,"default":0.0}}]"#
    );
}

/// `n: int = Query(le=10, lt=5)`: two bounds on the same side.
struct Both {
    n: i64,
}

impl Params for Both {
    type Values = (i64,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").le(10).lt(5),)
    }

    fn from_values((n,): Self::Values) -> Self {
        Self { n }
    }
}

fn both() -> FastApi {
    FastApi::new().get("/both", |Query(b): Query<Both>| async move {
        Json(json!({"n": b.n}))
    })
}

#[tokio::test]
async fn every_violated_constraint_is_reported_once_even_on_the_same_side() {
    // FastAPI reports only the first, `less_than_equal`: a known difference.
    let (_, twenty) = get(both(), "/both?n=20", &[]).await;
    // Only `lt` is violated: the same body as FastAPI's.
    let (_, seven) = get(both(), "/both?n=7", &[]).await;

    assert_eq!(
        twenty,
        r#"{"detail":[{"type":"less_than_equal","loc":["query","n"],"msg":"Input should be less than or equal to 10","input":"20","ctx":{"le":10}},{"type":"less_than","loc":["query","n"],"msg":"Input should be less than 5","input":"20","ctx":{"lt":5}}]}"#
    );
    assert_eq!(
        seven,
        r#"{"detail":[{"type":"less_than","loc":["query","n"],"msg":"Input should be less than 5","input":"7","ctx":{"lt":5}}]}"#
    );
    assert_eq!(
        parameters(both(), "/both").await,
        r#"[{"name":"n","in":"query","required":true,"schema":{"type":"integer","format":"int64","minimum":-9223372036854775808,"maximum":10,"exclusiveMaximum":5}}]"#
    );
}

/// `s: str = Query(min_length=1, max_length=2)`,
/// `t: str = Query("x", max_length=1)`.
struct Strs {
    s: String,
    t: String,
}

impl Params for Strs {
    type Values = (String, String);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("s").min_length(1).max_length(2),
            Field::new("t").default("x".to_owned()).max_length(1),
        )
    }

    fn from_values((s, t): Self::Values) -> Self {
        Self { s, t }
    }
}

fn strs() -> FastApi {
    FastApi::new().get("/strs", |Query(v): Query<Strs>| async move {
        Json(json!({"s": v.s, "t": v.t}))
    })
}

#[tokio::test]
async fn one_character_is_singular_in_the_message() {
    let (_, empty) = get(strs(), "/strs?s=", &[]).await;
    let (_, two) = get(strs(), "/strs?s=a&t=xy", &[]).await;

    assert_eq!(
        empty,
        r#"{"detail":[{"type":"string_too_short","loc":["query","s"],"msg":"String should have at least 1 character","input":"","ctx":{"min_length":1}}]}"#
    );
    assert_eq!(
        two,
        r#"{"detail":[{"type":"string_too_long","loc":["query","t"],"msg":"String should have at most 1 character","input":"xy","ctx":{"max_length":1}}]}"#
    );
}

/// `n: u8`, `le(1000)`: a bound wider than the type.
struct Small {
    n: u8,
}

impl Params for Small {
    type Values = (u8,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").le(1000),)
    }

    fn from_values((n,): Self::Values) -> Self {
        Self { n }
    }
}

#[tokio::test]
async fn a_bound_wider_than_the_type_keeps_the_schema_and_the_check_in_agreement() {
    let app = || {
        FastApi::new().get("/small", |Query(s): Query<Small>| async move {
            Json(json!({"n": s.n}))
        })
    };

    assert_eq!(
        parameters(app(), "/small").await,
        r#"[{"name":"n","in":"query","required":true,"schema":{"type":"integer","minimum":0,"maximum":255}}]"#
    );
    assert_eq!(
        get(app(), "/small?n=255", &[]).await,
        (StatusCode::OK, r#"{"n":255}"#.to_owned())
    );
    let (_, body) = get(app(), "/small?n=300", &[]).await;
    assert_eq!(
        body,
        r#"{"detail":[{"type":"less_than_equal","loc":["query","n"],"msg":"Input should be less than or equal to 255","input":"300","ctx":{"le":255}}]}"#
    );
}

// ---------------------------------------------------------------------------
// Headers and cookies
// ---------------------------------------------------------------------------

/// `x_token: str = Header(min_length=4)`.
struct Token {
    token: String,
}

impl Params for Token {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token").min_length(4),)
    }

    fn from_values((token,): Self::Values) -> Self {
        Self { token }
    }
}

/// `session: str = Cookie(max_length=3)`.
struct Session {
    session: String,
}

impl Params for Session {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("session").max_length(3),)
    }

    fn from_values((session,): Self::Values) -> Self {
        Self { session }
    }
}

fn headers_and_cookies() -> FastApi {
    FastApi::new().get(
        "/hdr",
        |Header(t): Header<Token>, Cookie(s): Cookie<Session>| async move {
            Json(json!({"token": t.token, "session": s.session}))
        },
    )
}

#[tokio::test]
async fn header_and_cookie_constraints_are_reported_together() {
    let (status, body) = get(
        headers_and_cookies(),
        "/hdr",
        &[("x-token", "abc"), ("cookie", "session=abcd")],
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"detail":[{"type":"string_too_short","loc":["header","x-token"],"msg":"String should have at least 4 characters","input":"abc","ctx":{"min_length":4}},{"type":"string_too_long","loc":["cookie","session"],"msg":"String should have at most 3 characters","input":"abcd","ctx":{"max_length":3}}]}"#
    );
    assert_eq!(
        get(
            headers_and_cookies(),
            "/hdr",
            &[("x-token", "abcd"), ("cookie", "session=abc")]
        )
        .await,
        (
            StatusCode::OK,
            r#"{"token":"abcd","session":"abc"}"#.to_owned()
        )
    );
    assert_eq!(
        parameters(headers_and_cookies(), "/hdr").await,
        r#"[{"name":"x-token","in":"header","required":true,"schema":{"type":"string","minLength":4}},{"name":"session","in":"cookie","required":true,"schema":{"type":"string","maxLength":3}}]"#
    );
}

// ---------------------------------------------------------------------------
// Constraint sets refused when the app is built
// ---------------------------------------------------------------------------

/// `n: int = Query(gt=5, lt=3)`: no integer satisfies both.
struct Contradictory;

impl Params for Contradictory {
    type Values = (i32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").gt(5).lt(3),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `n: int = Query(gt=1, lt=2)`: a non-empty interval with no integer in it.
struct NoIntegerBetween;

impl Params for NoIntegerBetween {
    type Values = (i32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").gt(1).lt(2),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `n: u8`, `ge(300)`: no `u8` is that large.
struct BeyondTheType;

impl Params for BeyondTheType {
    type Values = (u8,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").ge(300),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `min_length` on a number.
struct LengthOfANumber;

impl Params for LengthOfANumber {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").min_length(3),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `gt` on a string.
struct BoundOfAString;

impl Params for BoundOfAString {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("s").gt(3),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// A NaN bound.
struct NanBound;

impl Params for NanBound {
    type Values = (f64,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x").gt(f64::NAN),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// An infinite bound.
struct InfiniteBound;

impl Params for InfiniteBound {
    type Values = (f64,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x").lt(f64::INFINITY),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// A fractional bound on an integer, which Pydantic refuses too.
struct FractionOnAnInteger;

impl Params for FractionOnAnInteger {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").gt(0.5),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `n: int = Query(1, ge=10)`: FastAPI serves the default unchecked.
struct DefaultOutside;

impl Params for DefaultOutside {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("n").default(1).ge(10),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

/// `min_length(5).max_length(3)`.
struct Lengths;

impl Params for Lengths {
    type Values = (Option<String>,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("s").min_length(5).max_length(3),)
    }

    fn from_values(_: Self::Values) -> Self {
        Self
    }
}

fn query_app<P: Params + Send + 'static>() -> FastApi {
    FastApi::new().get("/q", |Query(_): Query<P>| async { "" })
}

/// The constraint error of the query parameter `name`.
fn query_constraint(name: &str, error: ConstraintError) -> OperationError {
    OperationError::InvalidConstraint {
        location: ParameterLocation::Query,
        name: name.to_owned(),
        error,
    }
}

/// `GET /q` refused with the constraint error of its query parameter `name`.
fn invalid(name: &str, error: ConstraintError) -> [RouteError; 1] {
    [RouteError::InvalidHandler {
        method: fastapi_rust::Method::Get,
        path: "/q".to_owned(),
        error: query_constraint(name, error),
    }]
}

#[test]
fn an_empty_or_inapplicable_constraint_set_is_refused_when_the_app_is_built() {
    assert_eq!(
        query_error(query_app::<Contradictory>()),
        invalid(
            "n",
            ConstraintError::Unsatisfiable {
                constraints: "gt(5), lt(3)".to_owned()
            }
        )
    );
    assert_eq!(
        query_error(query_app::<NoIntegerBetween>()),
        invalid(
            "n",
            ConstraintError::Unsatisfiable {
                constraints: "gt(1), lt(2)".to_owned()
            }
        )
    );
    assert_eq!(
        query_error(query_app::<BeyondTheType>()),
        invalid(
            "n",
            ConstraintError::Unsatisfiable {
                constraints: "ge(300)".to_owned()
            }
        )
    );
    assert_eq!(
        query_error(query_app::<Lengths>()),
        invalid(
            "s",
            ConstraintError::Unsatisfiable {
                constraints: "min_length(5), max_length(3)".to_owned()
            }
        )
    );
    assert_eq!(
        query_error(query_app::<LengthOfANumber>()),
        invalid(
            "n",
            ConstraintError::NotApplicable {
                constraint: "min_length",
                schema: "integer"
            }
        )
    );
    assert_eq!(
        query_error(query_app::<BoundOfAString>()),
        invalid(
            "s",
            ConstraintError::NotApplicable {
                constraint: "gt",
                schema: "string"
            }
        )
    );
    assert_eq!(
        query_error(query_app::<NanBound>()),
        invalid("x", ConstraintError::NotFinite { constraint: "gt" })
    );
    assert_eq!(
        query_error(query_app::<InfiniteBound>()),
        invalid("x", ConstraintError::NotFinite { constraint: "lt" })
    );
    assert_eq!(
        query_error(query_app::<FractionOnAnInteger>()),
        invalid("n", ConstraintError::NotInteger { constraint: "gt" })
    );
    assert_eq!(
        query_error(query_app::<DefaultOutside>()),
        invalid("n", ConstraintError::DefaultViolates { constraint: "ge" })
    );
}

#[test]
fn a_constraint_error_says_what_is_wrong() {
    assert_eq!(
        query_constraint(
            "n",
            ConstraintError::Unsatisfiable {
                constraints: "gt(5), lt(3)".to_owned()
            }
        )
        .to_string(),
        "the handler declares the query parameter `n` with invalid constraints: no value of its type satisfies gt(5), lt(3)"
    );
    assert_eq!(
        ConstraintError::NotApplicable {
            constraint: "min_length",
            schema: "integer"
        }
        .to_string(),
        "`min_length` does not apply to a value of type integer"
    );
    assert_eq!(
        ConstraintError::NotFinite { constraint: "gt" }.to_string(),
        "the bound of `gt` is not a finite number"
    );
    assert_eq!(
        ConstraintError::NotInteger { constraint: "gt" }.to_string(),
        "the bound of `gt` is not an integer, but the value is one"
    );
    assert_eq!(
        ConstraintError::DefaultViolates { constraint: "ge" }.to_string(),
        "the default does not satisfy `ge`"
    );
}

// ---------------------------------------------------------------------------
// JSON bodies
// ---------------------------------------------------------------------------

/// ```python
/// class Item(BaseModel):
///     name: str = Field(min_length=1, max_length=8)
///     price: float = Field(gt=0)
///     qty: int = Field(ge=1, le=10)
///     note: Optional[str] = Field(default=None, max_length=3)
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Item {
    name: String,
    price: f64,
    qty: u8,
    note: Option<String>,
}

impl Item {
    fn name_rules() -> Constraints {
        Constraints::new().min_length(1).max_length(8)
    }

    fn price_rules() -> Constraints {
        Constraints::new().gt(0)
    }

    fn qty_rules() -> Constraints {
        Constraints::new().ge(1).le(10)
    }

    fn note_rules() -> Constraints {
        Constraints::new().max_length(3)
    }
}

impl Schema for Item {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Item")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Item", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required(
                        "name",
                        Self::name_rules().apply(definitions.schema_of::<String>()),
                    )
                    .required(
                        "price",
                        Self::price_rules().apply(definitions.schema_of::<f64>()),
                    )
                    .required(
                        "qty",
                        Self::qty_rules().apply(definitions.schema_of::<u8>()),
                    )
                    .optional(
                        "note",
                        Self::note_rules().apply(definitions.schema_of::<Option<String>>()),
                    ),
            )
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        Self::name_rules().check(&self.name, at.key("name"), errors);
        Self::price_rules().check(&self.price, at.key("price"), errors);
        Self::qty_rules().check(&self.qty, at.key("qty"), errors);
        Self::note_rules().check(&self.note, at.key("note"), errors);
    }
}

/// ```python
/// class Order(BaseModel):
///     items: list[Item]
///     code: str = Field(min_length=2)
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Order {
    items: Vec<Item>,
    code: String,
}

impl Order {
    fn code_rules() -> Constraints {
        Constraints::new().min_length(2)
    }
}

impl Schema for Order {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Order")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Order", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("items", definitions.schema_of::<Vec<Item>>())
                    .required(
                        "code",
                        Self::code_rules().apply(definitions.schema_of::<String>()),
                    ),
            )
        });
    }

    fn validate(&self, at: At<'_>, errors: &mut Vec<ErrorDetail>) {
        self.items.validate(at.key("items"), errors);
        Self::code_rules().check(&self.code, at.key("code"), errors);
    }
}

fn orders() -> FastApi {
    FastApi::new().post("/orders", |Json(order): Json<Order>| async move {
        Json(json!({"items": order.items.len(), "code": order.code}))
    })
}

#[tokio::test]
async fn every_violation_in_a_nested_body_is_located_at_its_value() {
    let (status, body) = post(
        orders(),
        "/orders",
        r#"{"items": [{"name": "a", "price": 1, "qty": 1}, {"name": "b", "price": 1, "qty": 1}, {"name": "", "price": 0, "qty": 11, "note": "toolong"}], "code": "x"}"#,
    )
    .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"detail":[{"type":"string_too_short","loc":["body","items",2,"name"],"msg":"String should have at least 1 character","input":"","ctx":{"min_length":1}},{"type":"greater_than","loc":["body","items",2,"price"],"msg":"Input should be greater than 0","input":0,"ctx":{"gt":0.0}},{"type":"less_than_equal","loc":["body","items",2,"qty"],"msg":"Input should be less than or equal to 10","input":11,"ctx":{"le":10}},{"type":"string_too_long","loc":["body","items",2,"note"],"msg":"String should have at most 3 characters","input":"toolong","ctx":{"max_length":3}},{"type":"string_too_short","loc":["body","code"],"msg":"String should have at least 2 characters","input":"x","ctx":{"min_length":2}}]}"#
    );
}

#[tokio::test]
async fn a_body_input_is_reported_as_it_was_sent() {
    let (_, body) = post(
        orders(),
        "/orders",
        r#"{"items": [{"name": "abcdefghi", "price": -1.5, "qty": 0}], "code": "xy"}"#,
    )
    .await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"string_too_long","loc":["body","items",0,"name"],"msg":"String should have at most 8 characters","input":"abcdefghi","ctx":{"max_length":8}},{"type":"greater_than","loc":["body","items",0,"price"],"msg":"Input should be greater than 0","input":-1.5,"ctx":{"gt":0.0}},{"type":"greater_than_equal","loc":["body","items",0,"qty"],"msg":"Input should be greater than or equal to 1","input":0,"ctx":{"ge":1}}]}"#
    );
}

#[tokio::test]
async fn a_valid_body_reaches_the_handler() {
    assert_eq!(
        post(
            orders(),
            "/orders",
            r#"{"items": [{"name": "ok", "price": 5, "qty": 1, "note": null}], "code": "xy"}"#,
        )
        .await,
        (StatusCode::OK, r#"{"items":1,"code":"xy"}"#.to_owned())
    );
}

#[tokio::test]
async fn a_body_that_is_not_an_order_is_reported_before_any_constraint() {
    // FastAPI also reports `qty` and `code` here; serde stops at the first
    // error, so fastapi-rust reports only it: a known difference.
    let (_, body) = post(
        orders(),
        "/orders",
        r#"{"items": [{"name": "ok", "price": "x", "qty": 0}], "code": "x"}"#,
    )
    .await;

    assert_eq!(
        body,
        r#"{"detail":[{"type":"value_error","loc":["body","items",0,"price"],"msg":"invalid type: string \"x\", expected f64","input":"x"}]}"#
    );
}

#[tokio::test]
async fn body_constraints_are_published_in_the_named_schemas() {
    let document = openapi(orders()).await;
    let schemas = &document["components"]["schemas"];

    assert_eq!(
        schemas["Item"].to_string(),
        r#"{"type":"object","properties":{"name":{"type":"string","minLength":1,"maxLength":8},"price":{"type":"number","format":"double","minimum":-1.7976931348623157e+308,"maximum":1.7976931348623157e+308,"exclusiveMinimum":0},"qty":{"type":"integer","minimum":1,"maximum":10},"note":{"anyOf":[{"type":"string","maxLength":3},{"type":"null"}]}},"required":["name","price","qty"]}"#
    );
    assert_eq!(
        schemas["Order"].to_string(),
        r##"{"type":"object","properties":{"items":{"type":"array","items":{"$ref":"#/components/schemas/Item"}},"code":{"type":"string","minLength":2}},"required":["items","code"]}"##
    );
}

#[tokio::test]
async fn query_and_body_violations_are_joined_in_argument_order() {
    let app = FastApi::new().post(
        "/orders",
        |Query(_): Query<Page>, Json(_): Json<Order>| async { "" },
    );

    let (status, body) = post(app, "/orders?limit=0", r#"{"items": [], "code": "x"}"#).await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"detail":[{"type":"greater_than_equal","loc":["query","limit"],"msg":"Input should be greater than or equal to 1","input":"0","ctx":{"ge":1}},{"type":"string_too_short","loc":["body","code"],"msg":"String should have at least 2 characters","input":"x","ctx":{"min_length":2}}]}"#
    );
}

/// A body type whose constraints no value satisfies.
#[derive(Debug, Deserialize)]
struct Impossible {
    n: u32,
}

impl Schema for Impossible {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Impossible")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Impossible", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new().required(
                    "n",
                    Constraints::new()
                        .gt(5)
                        .lt(3)
                        .apply(definitions.schema_of::<u32>()),
                ),
            )
        });
    }
}

#[test]
fn an_empty_constraint_set_in_a_body_schema_is_refused_when_the_app_is_built() {
    let errors = build_errors(
        FastApi::new().post("/impossible", |Json(value): Json<Impossible>| async move {
            Json(value.n)
        }),
    );

    assert_eq!(
        errors,
        [RouteError::InvalidSchema {
            method: fastapi_rust::Method::Post,
            path: "/impossible".to_owned(),
            error: SchemaError::InvalidConstraint {
                name: "Impossible".to_owned(),
                error: ConstraintError::Unsatisfiable {
                    constraints: "gt(5), lt(3)".to_owned()
                },
            },
        }]
    );
}

#[test]
fn from_body_checks_the_constraints_and_from_bytes_does_not() {
    let bytes = br#"{"items": [], "code": "x"}"#;

    assert!(Json::<Order>::from_bytes(bytes).is_ok());
    let error = Json::<Order>::from_body(bytes).unwrap_err();
    assert_eq!(error.details()[0].kind(), "string_too_short");
}

// ---------------------------------------------------------------------------
// Extractors without constraints behave as before
// ---------------------------------------------------------------------------

/// `limit: u32`, required, no constraints.
struct Plain {
    limit: u32,
}

impl Params for Plain {
    type Values = (u32,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("limit"),)
    }

    fn from_values((limit,): Self::Values) -> Self {
        Self { limit }
    }
}

#[tokio::test]
async fn an_unconstrained_query_parameter_is_read_and_documented_as_before() {
    let app = || {
        FastApi::new().get("/plain", |Query(p): Query<Plain>| async move {
            Json(json!({"limit": p.limit}))
        })
    };

    assert_eq!(
        get(app(), "/plain?limit=4294967295", &[]).await,
        (StatusCode::OK, r#"{"limit":4294967295}"#.to_owned())
    );
    assert_eq!(
        get(app(), "/plain?limit=4294967296", &[]).await.1,
        r#"{"detail":[{"type":"less_than_equal","loc":["query","limit"],"msg":"Input should be less than or equal to 4294967295","input":"4294967296","ctx":{"le":4294967295}}]}"#
    );
    assert_eq!(
        parameters(app(), "/plain").await,
        r#"[{"name":"limit","in":"query","required":true,"schema":{"type":"integer","minimum":0,"maximum":4294967295}}]"#
    );
}

#[tokio::test]
async fn unconstrained_headers_and_cookies_are_read_as_before() {
    let app = || {
        FastApi::new().get(
            "/plain",
            |Header(p): Header<Plain>, Cookie(c): Cookie<Plain>| async move {
                Json(json!({"header": p.limit, "cookie": c.limit}))
            },
        )
    };

    assert_eq!(
        get(app(), "/plain", &[("limit", "1"), ("cookie", "limit=2")]).await,
        (StatusCode::OK, r#"{"header":1,"cookie":2}"#.to_owned())
    );
    assert_eq!(
        get(app(), "/plain", &[]).await.1,
        r#"{"detail":[{"type":"missing","loc":["header","limit"],"msg":"Field required","input":null},{"type":"missing","loc":["cookie","limit"],"msg":"Field required","input":null}]}"#
    );
}

/// A body type that declares no constraints.
#[derive(Debug, Serialize, Deserialize)]
struct Loose {
    name: String,
    qty: u8,
}

impl Schema for Loose {
    fn schema() -> JsonSchema {
        JsonSchema::reference("Loose")
    }

    fn definitions(definitions: &mut Definitions) {
        definitions.define::<Self>("Loose", |definitions| {
            JsonSchema::Object(
                ObjectSchema::new()
                    .required("name", definitions.schema_of::<String>())
                    .required("qty", definitions.schema_of::<u8>()),
            )
        });
    }
}

#[tokio::test]
async fn an_unconstrained_json_body_is_read_and_documented_as_before() {
    let app = || {
        FastApi::new().post(
            "/loose",
            |Json(loose): Json<Loose>| async move { Json(loose) },
        )
    };

    assert_eq!(
        post(app(), "/loose", r#"{"name":"","qty":0}"#).await,
        (StatusCode::OK, r#"{"name":"","qty":0}"#.to_owned())
    );
    assert_eq!(
        post(app(), "/loose", r#"{"name":"a","qty":300}"#).await.1,
        r#"{"detail":[{"type":"value_error","loc":["body","qty"],"msg":"invalid value: integer `300`, expected u8","input":300}]}"#
    );
    assert_eq!(
        openapi(app()).await["components"]["schemas"]["Loose"].to_string(),
        r#"{"type":"object","properties":{"name":{"type":"string"},"qty":{"type":"integer","minimum":0,"maximum":255}},"required":["name","qty"]}"#
    );
}

// ---------------------------------------------------------------------------
// Property tests mirroring the nested theorems of
// `proofs/FastapiRustProofs/Constraints.lean`
// ---------------------------------------------------------------------------

mod nested {
    use fastapi_rust::{Json, Loc};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::Order;

    fn text(max: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(prop::sample::select(vec!['a', 'é', '😀']), 0..max)
            .prop_map(|chars| chars.into_iter().collect())
    }

    /// A price as a client may send it: an integer or a float.
    fn price() -> impl Strategy<Value = Value> {
        prop_oneof![
            (-4_i64..4).prop_map(|n| json!(n)),
            (-8_i32..8).prop_map(|h| json!(f64::from(h) / 2.0)),
        ]
    }

    fn item() -> impl Strategy<Value = Value> {
        (text(11), price(), 0_u8..16, prop::option::of(text(6))).prop_map(
            |(name, price, qty, note)| {
                let mut item = json!({"name": name, "price": price, "qty": qty});
                if let (Some(note), Some(object)) = (note, item.as_object_mut()) {
                    object.insert("note".to_owned(), json!(note));
                }
                item
            },
        )
    }

    fn order() -> impl Strategy<Value = Value> {
        (prop::collection::vec(item(), 0..4), text(4))
            .prop_map(|(items, code)| json!({"items": items, "code": code}))
    }

    /// Every violation of `order`, computed from the declarations of
    /// `Item` and `Order` written out by hand, in the documented order:
    /// fields in declaration order, list items by index, and in a field
    /// `le`, `lt`, `ge`, `gt`, `min_length`, `max_length`.
    fn expected(order: &Value) -> Vec<(Value, &'static str)> {
        let length = |value: &Value| value.as_str().map_or(0, |text| text.chars().count());
        let mut found = Vec::new();
        for (index, item) in order["items"].as_array().into_iter().flatten().enumerate() {
            let at = |field: &str| json!(["body", "items", index, field]);
            let name = length(&item["name"]);
            if name < 1 {
                found.push((at("name"), "string_too_short"));
            }
            if name > 8 {
                found.push((at("name"), "string_too_long"));
            }
            if item["price"].as_f64().is_some_and(|price| price <= 0.0) {
                found.push((at("price"), "greater_than"));
            }
            let qty = item["qty"].as_u64().unwrap_or_default();
            if qty > 10 {
                found.push((at("qty"), "less_than_equal"));
            }
            if qty < 1 {
                found.push((at("qty"), "greater_than_equal"));
            }
            if item["note"].is_string() && length(&item["note"]) > 3 {
                found.push((at("note"), "string_too_long"));
            }
        }
        if length(&order["code"]) < 2 {
            found.push((json!(["body", "code"]), "string_too_short"));
        }
        found
    }

    /// The location without its leading `"body"`.
    fn inside_body(loc: &Loc) -> Loc {
        loc.segments().iter().skip(1).cloned().collect()
    }

    proptest! {
        /// Lean: `validate_eq_leaves`: every violated constraint of every
        /// value of the body is reported, once, in order, and nothing else.
        #[test]
        fn validate_eq_leaves(order in order()) {
            let bytes = serde_json::to_vec(&order).unwrap_or_default();
            let reported: Vec<(Value, String)> = match Json::<Order>::from_body(&bytes) {
                Ok(_) => Vec::new(),
                Err(error) => error
                    .details()
                    .iter()
                    .map(|detail| (detail.loc().to_value(), detail.kind().to_owned()))
                    .collect(),
            };
            let expected: Vec<(Value, String)> = expected(&order)
                .into_iter()
                .map(|(loc, kind)| (loc, kind.to_owned()))
                .collect();
            prop_assert_eq!(reported, expected);
        }

        /// Lean: `validate_nodup`: no error is reported twice.
        #[test]
        fn validate_nodup(order in order()) {
            let bytes = serde_json::to_vec(&order).unwrap_or_default();
            if let Err(error) = Json::<Order>::from_body(&bytes) {
                let mut seen = Vec::new();
                for detail in error.details() {
                    let key = (detail.loc().to_value(), detail.kind().to_owned());
                    prop_assert!(!seen.contains(&key), "{:?} twice", key);
                    seen.push(key);
                }
            }
        }

        /// Lean: `leaves_resolve` (C6): every location is a real path into
        /// the body, and its `input` is the value there, as sent.
        #[test]
        fn leaves_resolve(order in order()) {
            let bytes = serde_json::to_vec(&order).unwrap_or_default();
            if let Err(error) = Json::<Order>::from_body(&bytes) {
                for detail in error.details() {
                    prop_assert_eq!(detail.loc().segments().first(), Some(&fastapi_rust::LocSegment::Key("body".to_owned())));
                    prop_assert_eq!(inside_body(detail.loc()).resolve(&order), Some(detail.input()));
                }
            }
        }
    }
}
