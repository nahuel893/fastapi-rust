//! The app of `conformance/dependencies.py`, written with fastapi-rust.

use std::sync::{Arc, Mutex, PoisonError};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    Cleanup, Depends, FastApi, Field, Header, HttpError, Json, Outcome, ParamValues, Params, Path,
    Query, Schema, State, dependency, get, post,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn add(&self, entry: &str) {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.push(entry.to_owned());
    }
}

/// Parameters with one integer called `$field`.
macro_rules! integer {
    ($($name:ident $field:literal)*) => {
        $(
            struct $name(i64);

            impl Params for $name {
                type Values = (i64,);

                fn fields() -> <Self::Values as ParamValues>::Fields {
                    (Field::new($field),)
                }

                fn from_values((value,): Self::Values) -> Self {
                    Self(value)
                }
            }
        )*
    };
}

integer!(Q "q" Dq "dq" Eq "eq" H "h" Dh "dh");

/// The token of the user.
struct Token(Option<String>);

impl Params for Token {
    type Values = (Option<String>,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values((token,): Self::Values) -> Self {
        Self(token)
    }
}

fn close(cleanup: &Cleanup, log: &Log, name: &'static str) {
    let log = log.clone();
    cleanup.add(move |outcome| async move {
        let end = match outcome {
            Outcome::Success => "commit",
            Outcome::Failure => "rollback",
        };
        log.add(&format!("{name} {end}"));
        Ok::<_, HttpError>(())
    });
}

#[dependency]
async fn db(State(log): State<Log>, cleanup: Cleanup) -> Result<i64, HttpError> {
    log.add("db open");
    close(&cleanup, &log, "db");
    Ok(7)
}

#[dependency]
async fn user(
    State(log): State<Log>,
    Depends(db): Depends<db>,
    Header(token): Header<Token>,
    cleanup: Cleanup,
) -> Result<i64, HttpError> {
    log.add("user open");
    close(&cleanup, &log, "user");
    if token.0.as_deref() == Some("secret") {
        Ok(db + 1)
    } else {
        Err(HttpError::new(StatusCode::UNAUTHORIZED, "Invalid token"))
    }
}

#[dependency]
async fn q(State(log): State<Log>, Query(Q(q)): Query<Q>) -> Result<i64, HttpError> {
    log.add("q");
    Ok(q)
}

#[dependency]
async fn a(State(log): State<Log>, Depends(q): Depends<q>) -> Result<i64, HttpError> {
    log.add("a");
    Ok(q)
}

#[dependency]
async fn b(State(log): State<Log>, Depends(q): Depends<q>) -> Result<i64, HttpError> {
    log.add("b");
    Ok(q + 1)
}

#[dependency]
async fn d1(Query(Dq(q)): Query<Dq>, Header(Dh(h)): Header<Dh>) -> Result<i64, HttpError> {
    Ok(q + h)
}

#[dependency]
async fn d2(Query(Eq(q)): Query<Eq>, Depends(d1): Depends<d1>) -> Result<i64, HttpError> {
    Ok(q + d1)
}

#[dependency]
async fn item(Path(id): Path<i64>) -> Result<i64, HttpError> {
    Ok(id * 2)
}

#[derive(Serialize, Deserialize, Schema)]
struct Item {
    a: i64,
}

#[get("/me")]
async fn me(Depends(user): Depends<user>, Depends(db): Depends<db>) -> Json<Vec<i64>> {
    Json(vec![user, db])
}

#[get("/guarded")]
async fn guarded(Query(Q(q)): Query<Q>, Depends(user): Depends<user>) -> Json<i64> {
    Json(q + user)
}

#[get("/shared")]
async fn shared(Depends(a): Depends<a>, Depends(b): Depends<b>) -> Json<Vec<i64>> {
    Json(vec![a, b])
}

#[get("/same")]
async fn same(Query(Q(own)): Query<Q>, Depends(q): Depends<q>) -> Json<Vec<i64>> {
    Json(vec![own, q])
}

#[post("/order/{p}")]
async fn order(
    Path(p): Path<i64>,
    Query(Q(q)): Query<Q>,
    Header(H(h)): Header<H>,
    Depends(d2): Depends<d2>,
    Json(item): Json<Item>,
) -> Json<Vec<i64>> {
    Json(vec![p, q, h, d2, item.a])
}

#[get("/items/{id}")]
async fn read_item(Path(id): Path<i64>, Depends(item): Depends<item>) -> Json<Vec<i64>> {
    Json(vec![id, item])
}

#[get("/raise/{code}")]
async fn raise(Path(code): Path<u16>, _: Depends<db>) -> Result<Json<i64>, HttpError> {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Err(HttpError::new(status, "raised"))
}

#[get("/give/{code}")]
async fn give(Path(code): Path<u16>, _: Depends<db>) -> Response {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, axum::Json("given")).into_response()
}

#[get("/log")]
async fn log(State(log): State<Log>) -> Json<Vec<String>> {
    let mut log = log.0.lock().unwrap_or_else(PoisonError::into_inner);
    Json(std::mem::take(&mut *log))
}

/// Serves the app on the port given as the only argument.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args().nth(1).ok_or("the port is missing")?;
    let app = FastApi::new()
        .state(Log::default())
        .add_route::<me>()
        .add_route::<guarded>()
        .add_route::<shared>()
        .add_route::<same>()
        .add_route::<order>()
        .add_route::<read_item>()
        .add_route::<raise>()
        .add_route::<give>()
        .add_route::<log>();
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(app.serve(format!("127.0.0.1:{port}")))?;
    Ok(())
}
