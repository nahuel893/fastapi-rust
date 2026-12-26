//! Serves the notes on <http://127.0.0.1:8000>, with the documentation at
//! `/docs`. The database is in memory, with one user, whose token is
//! `secret`:
//!
//! ```console
//! curl -H 'x-token: secret' -H 'content-type: application/json' \
//!     -d '{"text": "buy milk"}' http://127.0.0.1:8000/notes
//! curl -H 'x-token: secret' http://127.0.0.1:8000/notes
//! ```

use database_example::{Config, app, open};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = open("sqlite::memory:").await?;
    app(Config { max_notes: 100 })
        .state(pool)
        .serve("127.0.0.1:8000")
        .await?;
    Ok(())
}
