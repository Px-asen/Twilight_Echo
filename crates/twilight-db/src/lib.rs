//! SQLite persistence layer (`rusqlite` bundled + custom functions + online backup + blob IO).

use rusqlite::{Connection, functions::FunctionFlags};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

pub type DbResult<T> = Result<T, DbError>;

pub fn open_in_memory() -> DbResult<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.create_scalar_function(
        "twilight_fold_ascii",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let input: String = ctx.get(0)?;
            Ok(input.to_ascii_lowercase())
        },
    )?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_bundled_sqlite_with_custom_function() {
        let conn = open_in_memory().expect("in-memory sqlite should open");
        let folded: String = conn
            .query_row("SELECT twilight_fold_ascii('TwilightEcho')", [], |r| {
                r.get(0)
            })
            .expect("custom scalar function should execute");
        assert_eq!(folded, "twilightecho");
    }
}
