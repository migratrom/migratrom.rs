//! Apply [`migratrom`] migrations through the [`turso`] in-process database.
//!
//! [Turso](https://github.com/tursodatabase/turso) is a pure-Rust, SQLite-compatible
//! engine, so this adapter reuses the core [`SqliteDialect`]. [`apply_migrations`]
//! opens one connection and pins it for the complete run, ensuring the engine's
//! transaction statements use one database session. Turso has no advisory locks,
//! so enabling the core advisory-lock option is a no-op for this adapter.
//!
//! # Quick start
//!
//! ```no_run
//! use migratrom::operations::{add_column, create_table};
//! use migratrom::{ApplyOptions, ColumnDef, Migration, PrimaryKey, SqliteDialect};
//! use migratrom_turso::apply_migrations;
//!
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let db = turso::Builder::new_local("app.db").build().await?;
//! let dialect = SqliteDialect;
//!
//! let create_users = Migration::new(
//!     1,
//!     None,
//!     vec![create_table(
//!         "main",
//!         "users",
//!         &[ColumnDef::new("id", "INTEGER"), ColumnDef::new("email", "TEXT")],
//!         Some(&PrimaryKey { columns: vec!["id".into()] }),
//!         &dialect,
//!     )?],
//! );
//! let add_name = Migration::new(
//!     2,
//!     Some(1),
//!     vec![add_column(
//!         "main",
//!         "users",
//!         &ColumnDef::new("name", "TEXT").nullable(true),
//!         &dialect,
//!     )?],
//! );
//!
//! let result = apply_migrations(
//!     &[create_users, add_name],
//!     &db,
//!     &ApplyOptions::default(),
//! ).await?;
//! println!("applied: {:?}", result.applied);
//! # Ok(())
//! # }
//! ```
//!
//! The core [`migratrom::operations`] module documents all available builders.
//! PostgreSQL-only builders return [`migratrom::MigratromError::Unsupported`] when
//! used with [`migratrom::SqliteDialect`].

#![deny(missing_docs)]

use async_trait::async_trait;
use migratrom::{
    apply_migrations as core_apply, ApplyOptions, ApplyResult, Db, Migration, MigratromError, Row,
    SqliteDialect,
};
use tokio::sync::Mutex;
use turso::{Connection, Database, Value};

fn db_err(e: turso::Error) -> MigratromError {
    MigratromError::Db(e.to_string())
}

struct Inner {
    conn: Connection,
    depth: u32,
}

/// A [`Db`] over one pinned Turso connection.
pub struct TursoAdapter {
    inner: Mutex<Inner>,
}

impl TursoAdapter {
    /// Wrap an open connection.
    pub fn new(conn: Connection) -> Self {
        Self {
            inner: Mutex::new(Inner { conn, depth: 0 }),
        }
    }
}

struct TursoRowWrap(turso::Row);

impl Row for TursoRowWrap {
    fn i64_at(&self, idx: usize) -> Option<i64> {
        match self.0.get_value(idx) {
            Ok(Value::Integer(i)) => Some(i),
            _ => None,
        }
    }
    fn str_at(&self, idx: usize) -> Option<String> {
        match self.0.get_value(idx) {
            Ok(Value::Text(s)) => Some(s),
            _ => None,
        }
    }
}

fn read_check(row: &turso::Row) -> Result<bool, MigratromError> {
    // The SQLite dialect's boolean probes are `SELECT [NOT] EXISTS (...)` /
    // `SELECT 0|1`, which Turso returns as 0/1 integers.
    match row.get_value(0) {
        Ok(Value::Integer(i)) => Ok(i != 0),
        Ok(other) => Err(MigratromError::CheckShape {
            message: format!("check must return an integer boolean, got {other:?}"),
            row_preview: None,
        }),
        Err(e) => Err(MigratromError::CheckShape {
            message: format!("check must return a boolean: {e}"),
            row_preview: None,
        }),
    }
}

#[async_trait]
impl Db for TursoAdapter {
    async fn query_bool(&self, sql: &str) -> Result<bool, MigratromError> {
        let g = self.inner.lock().await;
        let mut rows = g.conn.query(sql, ()).await.map_err(db_err)?;
        let first = rows.next().await.map_err(db_err)?;
        let row = first.ok_or_else(|| MigratromError::CheckShape {
            message: "check returned no rows".to_string(),
            row_preview: None,
        })?;
        let value = read_check(&row)?;
        // Drain so the statement runs to completion; a half-consumed statement
        // rolls the active transaction back when dropped.
        while rows.next().await.map_err(db_err)?.is_some() {}
        Ok(value)
    }

    async fn execute(&self, sql: &str) -> Result<(), MigratromError> {
        let g = self.inner.lock().await;
        g.conn.execute(sql, ()).await.map_err(db_err)?;
        Ok(())
    }

    async fn query_rows(&self, sql: &str) -> Result<Vec<Box<dyn Row>>, MigratromError> {
        let g = self.inner.lock().await;
        let mut rows = g.conn.query(sql, ()).await.map_err(db_err)?;
        let mut out: Vec<Box<dyn Row>> = Vec::new();
        while let Some(row) = rows.next().await.map_err(db_err)? {
            out.push(Box::new(TursoRowWrap(row)) as Box<dyn Row>);
        }
        Ok(out)
    }

    async fn begin(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        if g.depth == 0 {
            g.conn.execute("BEGIN", ()).await.map_err(db_err)?;
        }
        g.depth += 1;
        Ok(())
    }

    async fn commit(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        g.depth -= 1;
        if g.depth == 0 {
            g.conn.execute("COMMIT", ()).await.map_err(db_err)?;
        }
        Ok(())
    }

    async fn rollback(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        g.depth -= 1;
        if g.depth == 0 {
            g.conn.execute("ROLLBACK", ()).await.map_err(db_err)?;
        }
        Ok(())
    }
}

/// Apply migrations against a Turso database using [`SqliteDialect`].
///
/// One connection is opened from `db` and pinned for the whole run. Callers that
/// already hold a [`turso::Connection`] can build a [`TursoAdapter`] directly and
/// call [`migratrom::apply_migrations`].
pub async fn apply_migrations(
    migrations: &[Migration],
    db: &Database,
    options: &ApplyOptions,
) -> Result<ApplyResult, MigratromError> {
    let conn = db.connect().map_err(db_err)?;
    let adapter = TursoAdapter::new(conn);
    core_apply(migrations, &adapter, &SqliteDialect, options).await
}
