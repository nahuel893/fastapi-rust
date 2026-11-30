//! The FastAPI "header parameters" and "cookie parameters" apps, in fastapi-rust.
//!
//! Run it with `cargo run -p fastapi-rust --example headers_cookies`, then try
//! `curl -H 'X-Token: secret' -H 'Cookie: session=abc123; theme=dark' http://127.0.0.1:8000/me`,
//! the same without `X-Token` (a `422` answer locating it at
//! `["header","x-token"]`) and the OpenAPI document at
//! <http://127.0.0.1:8000/openapi.json>.

use fastapi_rust::{Cookie, FastApi, Field, Header, Json, ParamValues, Params, ServeError};
use serde_json::{Value, json};

/// The headers of `/me`.
struct Auth {
    token: String,
    agent: Option<String>,
}

impl Params for Auth {
    type Values = (String, Option<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"), Field::new("user-agent"))
    }

    fn from_values((token, agent): Self::Values) -> Self {
        Self { token, agent }
    }
}

/// The cookies of `/me`.
struct Prefs {
    session: String,
    theme: String,
    recent: Vec<String>,
}

impl Params for Prefs {
    type Values = (String, String, Vec<String>);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (
            Field::new("session"),
            Field::new("theme").default("light".to_owned()),
            Field::new("recent"),
        )
    }

    fn from_values((session, theme, recent): Self::Values) -> Self {
        Self {
            session,
            theme,
            recent,
        }
    }
}

async fn me(Header(auth): Header<Auth>, Cookie(prefs): Cookie<Prefs>) -> Json<Value> {
    Json(json!({
        "token": auth.token,
        "agent": auth.agent,
        "session": prefs.session,
        "theme": prefs.theme,
        "recent": prefs.recent,
    }))
}

#[tokio::main]
async fn main() -> Result<(), ServeError> {
    FastApi::new()
        .title("Headers and cookies")
        .get("/me", me)
        .serve("127.0.0.1:8000")
        .await
}
