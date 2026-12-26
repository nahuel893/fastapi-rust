//! Notes in SQLite: how a fastapi-rust app uses a database.
//!
//! - [`db`] opens a transaction for each request and commits it before the
//!   answer is sent, or rolls it back if the request failed.
//! - [`current_user`] finds the user by the `x-token` header, in the same
//!   transaction as the handler: a dependency runs once per request.
//! - [`Config`] and the pool are shared with `State`.
//!
//! `tests/notes.rs` replaces both dependencies to test without a database.

use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fastapi_rust::{
    Cleanup, Depends, FastApi, Field, Header, HttpError, Json, Operation, OperationError,
    OperationOutput, Outcome, ParamValues, Params, RouteInfo, Schema, State, StatusError,
    dependency, get, post,
};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};
use tokio::sync::{Mutex, MutexGuard};

/// What the app can be told to do differently.
#[derive(Clone)]
pub struct Config {
    /// How many notes a user can have.
    pub max_notes: i64,
}

/// Opens the database at `url` and creates its tables.
///
/// # Errors
///
/// The error of the database.
pub async fn open(url: &str) -> sqlx::Result<SqlitePool> {
    // One connection: each one to `sqlite::memory:` is a database of its own.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect(url)
        .await?;
    for table in [
        "CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, token TEXT NOT NULL UNIQUE)",
        "CREATE TABLE IF NOT EXISTS notes (
             id INTEGER PRIMARY KEY, owner INTEGER NOT NULL REFERENCES users, text TEXT NOT NULL)",
        "INSERT OR IGNORE INTO users VALUES (1, 'secret')",
    ] {
        sqlx::query(table).execute(&pool).await?;
    }
    Ok(pool)
}

/// The transaction of a request. Everything that asks for [`db`] shares it;
/// it is empty once it was committed or rolled back.
#[derive(Clone, Default)]
pub struct Db(Arc<Mutex<Option<Transaction<'static, Sqlite>>>>);

/// The transaction while a query uses it.
struct Locked<'a>(MutexGuard<'a, Option<Transaction<'static, Sqlite>>>);

impl Db {
    async fn lock(&self) -> Locked<'_> {
        Locked(self.0.lock().await)
    }
}

impl Locked<'_> {
    /// The connection to run a query on.
    fn connection(&mut self) -> Result<&mut SqliteConnection, HttpError> {
        self.0.as_deref_mut().ok_or_else(failure)
    }
}

/// The answer when the database fails. What it said is for the log, not for
/// the client.
fn failure() -> HttpError {
    HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "The database failed")
}

fn failed(error: sqlx::Error) -> HttpError {
    eprintln!("database error: {error}");
    failure()
}

/// The transaction of the request.
#[dependency]
pub async fn db(State(pool): State<SqlitePool>, cleanup: Cleanup) -> Result<Db, HttpError> {
    let transaction = pool.begin().await.map_err(failed)?;
    let db = Db(Arc::new(Mutex::new(Some(transaction))));
    let used = db.clone();
    cleanup.add(|outcome| async move {
        let Some(transaction) = used.0.lock().await.take() else {
            return Ok(());
        };
        match outcome {
            Outcome::Success => transaction.commit().await.map_err(failed),
            Outcome::Failure => transaction.rollback().await.map_err(failed),
        }
    });
    Ok(db)
}

/// The header that says who asks.
pub struct Token(String);

impl Params for Token {
    type Values = (String,);

    fn fields() -> <Self::Values as ParamValues>::Fields {
        (Field::new("x-token"),)
    }

    fn from_values((token,): Self::Values) -> Self {
        Self(token)
    }
}

/// A user of the app.
#[derive(Clone)]
pub struct User {
    /// Its key in the database.
    pub id: i64,
}

/// Why there is no user.
pub enum NoUser {
    /// Nobody has the token.
    Unknown(StatusError<401>),
    /// The database could not say.
    Database(HttpError),
}

impl From<HttpError> for NoUser {
    fn from(error: HttpError) -> Self {
        Self::Database(error)
    }
}

impl IntoResponse for NoUser {
    fn into_response(self) -> Response {
        match self {
            Self::Unknown(error) => error.into_response(),
            Self::Database(error) => error.into_response(),
        }
    }
}

/// Documents the `401` in every route that asks for the user.
impl OperationOutput for NoUser {
    fn describe(route: &RouteInfo<'_>, operation: &mut Operation) -> Result<(), OperationError> {
        StatusError::<401>::describe(route, operation)
    }
}

/// The user whose token the request carries.
#[dependency]
pub async fn current_user(
    Header(token): Header<Token>,
    Depends(db): Depends<db>,
) -> Result<User, NoUser> {
    let mut transaction = db.lock().await;
    let id = sqlx::query_scalar("SELECT id FROM users WHERE token = ?")
        .bind(token.0)
        .fetch_optional(transaction.connection()?)
        .await
        .map_err(failed)?;
    match id {
        Some(id) => Ok(User { id }),
        None => Err(NoUser::Unknown(StatusError::new("Invalid token"))),
    }
}

/// A note as it is sent by the client.
#[derive(Deserialize, Schema)]
pub struct NewNote {
    text: String,
}

/// A note as it is saved.
#[derive(Serialize, Schema, sqlx::FromRow)]
pub struct Note {
    id: i64,
    text: String,
}

/// The user and the limits that apply to it.
#[derive(Serialize, Schema)]
pub struct Me {
    id: i64,
    max_notes: i64,
}

#[get("/me")]
async fn me(Depends(user): Depends<current_user>, State(config): State<Config>) -> Json<Me> {
    Json(Me {
        id: user.id,
        max_notes: config.max_notes,
    })
}

#[get("/notes")]
async fn read_notes(
    Depends(user): Depends<current_user>,
    Depends(db): Depends<db>,
) -> Result<Json<Vec<Note>>, HttpError> {
    let mut transaction = db.lock().await;
    let notes = sqlx::query_as("SELECT id, text FROM notes WHERE owner = ? ORDER BY id")
        .bind(user.id)
        .fetch_all(transaction.connection()?)
        .await
        .map_err(failed)?;
    Ok(Json(notes))
}

/// Saves a note, unless the user has too many: the error undoes the insert.
#[post("/notes")]
async fn create_note(
    Depends(user): Depends<current_user>,
    Depends(db): Depends<db>,
    State(config): State<Config>,
    Json(note): Json<NewNote>,
) -> Result<Json<Note>, HttpError> {
    let mut transaction = db.lock().await;
    let note = sqlx::query_as("INSERT INTO notes (owner, text) VALUES (?, ?) RETURNING id, text")
        .bind(user.id)
        .bind(note.text)
        .fetch_one(transaction.connection()?)
        .await
        .map_err(failed)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM notes WHERE owner = ?")
        .bind(user.id)
        .fetch_one(transaction.connection()?)
        .await
        .map_err(failed)?;
    if count > config.max_notes {
        return Err(HttpError::new(
            StatusCode::CONFLICT,
            format!("You already have {} notes", config.max_notes),
        ));
    }
    Ok(Json(note))
}

/// The app, without its pool: add it with `state`.
pub fn app(config: Config) -> FastApi {
    FastApi::new()
        .title("Notes")
        .state(config)
        .add_route::<me>()
        .add_route::<read_notes>()
        .add_route::<create_note>()
}
