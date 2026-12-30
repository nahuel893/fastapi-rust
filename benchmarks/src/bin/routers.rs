//! The app of `conformance/routers.py`, written with fastapi-rust.

use std::sync::{Arc, Mutex, PoisonError};

use axum::http::StatusCode;
use fastapi_rust::{
    ApiRouter, Cookie, Depends, FastApi, Field, Header, HttpError, Json, NamedPath, ParamValues,
    Params, Path, Query, Schema, State, dependency, get, post,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<&'static str>>>);

impl Log {
    fn add(&self, entry: &'static str) {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.push(entry);
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Schema)]
#[serde(rename_all = "lowercase")]
enum Color {
    Red,
    Green,
    #[serde(rename = "it's")]
    Other,
}

#[derive(Serialize, Deserialize, Schema)]
struct Item {
    color: Color,
    colors: Vec<Color>,
    maybe: Option<Color>,
    count: i64,
}

/// Parameters with one value of type `$ty` called `$field`.
macro_rules! one {
    ($($name:ident: $ty:ty = $field:expr;)*) => {
        $(
            struct $name($ty);

            impl Params for $name {
                type Values = ($ty,);

                fn fields() -> <Self::Values as ParamValues>::Fields {
                    ($field,)
                }

                fn from_values((value,): Self::Values) -> Self {
                    Self(value)
                }
            }
        )*
    };
}

one! {
    Key: i64 = Field::new("x-key");
    Need: i64 = Field::new("need");
    Q: i64 = Field::new("q");
    Org: i64 = Field::new("org");
    ColorOrGreen: Color = Field::new("color").default(Color::Green);
    Colors: Vec<Color> = Field::new("c");
    XColor: Color = Field::new("x-color");
    CookieColor: Option<Color> = Field::new("cookie");
}

macro_rules! logged {
    ($($name:ident $text:literal)*) => {
        $(
            #[dependency]
            async fn $name(State(log): State<Log>) -> Result<(), HttpError> {
                log.add($text);
                Ok(())
            }
        )*
    };
}

logged!(of_app "app" of_v1 "v1" of_users "users" of_route "route");

#[dependency]
async fn key(State(log): State<Log>, Header(Key(key)): Header<Key>) -> Result<(), HttpError> {
    log.add("key");
    if key == 1 {
        Ok(())
    } else {
        Err(HttpError::new(StatusCode::UNAUTHORIZED, "Wrong key"))
    }
}

#[dependency]
async fn needs(State(log): State<Log>, Query(Need(need)): Query<Need>) -> Result<i64, HttpError> {
    log.add("needs");
    Ok(need)
}

#[dependency]
async fn org(
    State(log): State<Log>,
    NamedPath(Org(org)): NamedPath<Org>,
) -> Result<i64, HttpError> {
    log.add("org");
    Ok(org)
}

/// Lists the users.
///
/// The *newest* first.
#[get("", tags = ["list", "users"])]
async fn list_users(
    State(log): State<Log>,
    Query(ColorOrGreen(color)): Query<ColorOrGreen>,
) -> Json<Color> {
    log.add("handler");
    Json(color)
}

#[get("/", summary = "With a slash", include_in_schema = false)]
async fn slash_users() -> Json<&'static str> {
    Json("slash")
}

/// Not used.
#[get("/{id}", dependencies = [of_route, needs])]
async fn read_user_2x(
    State(log): State<Log>,
    Path(id): Path<i64>,
    Depends(need): Depends<needs>,
) -> Json<i64> {
    log.add("handler");
    Json(id + need)
}

#[post(
    "",
    summary = "Create",
    description = "D",
    operation_id = "create",
    deprecated = true
)]
async fn create_user(
    State(log): State<Log>,
    Query(Q(_q)): Query<Q>,
    Json(item): Json<Item>,
) -> Json<Item> {
    log.add("handler");
    Json(item)
}

#[get("/slash/")]
async fn slash() -> Json<&'static str> {
    Json("slash")
}

#[get("")]
async fn read_org(Depends(value): Depends<org>) -> Json<i64> {
    Json(value)
}

#[get("/colors/{color}")]
async fn read_color(Path((_, color)): Path<(i64, Color)>) -> Json<Color> {
    Json(color)
}

#[get("/colors")]
async fn colors(
    Query(Colors(colors)): Query<Colors>,
    Header(XColor(header)): Header<XColor>,
    Cookie(CookieColor(cookie)): Cookie<CookieColor>,
) -> Json<Vec<Option<Color>>> {
    let sent = colors.into_iter().chain([header]).map(Some);
    Json(sent.chain([cookie]).collect())
}

/// What ran since the last time. The dependency of the app runs for this
/// route too, and is not part of it.
#[get("/log", include_in_schema = false)]
async fn log(State(log): State<Log>) -> Json<Vec<String>> {
    let mut log = log.0.lock().unwrap_or_else(PoisonError::into_inner);
    log.pop();
    Json(log.drain(..).map(str::to_owned).collect())
}

fn users() -> ApiRouter {
    ApiRouter::new()
        .prefix("/users")
        .tag("users")
        .depends::<of_users>()
        .add_route::<list_users>()
        .add_route::<slash_users>()
        .add_route::<read_user_2x>()
        .add_route::<create_user>()
        .add_route::<slash>()
}

fn orgs() -> ApiRouter {
    ApiRouter::new()
        .prefix("/orgs/{org}")
        .depends::<org>()
        .add_route::<read_org>()
        .add_route::<read_color>()
}

/// Serves the app on the port given as the only argument.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args().nth(1).ok_or("the port is missing")?;
    let v1 = ApiRouter::new()
        .prefix("/v1")
        .tag("v1")
        .depends::<of_v1>()
        .depends::<key>()
        .include_router(users());
    let old = ApiRouter::new().prefix("/old").tag("old").deprecated(true);
    let app = FastApi::new()
        .state(Log::default())
        .depends::<of_app>()
        .include_router(v1)
        .include_router(old.include_router(orgs()))
        .include_router(orgs())
        .add_route::<colors>()
        .add_route::<log>();
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(app.serve(format!("127.0.0.1:{port}")))?;
    Ok(())
}
