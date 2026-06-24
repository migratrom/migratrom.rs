//! PostgreSQL adapter for [`migratrom`], built on `sqlx`.
//!
//! The adapter pins a single pooled connection for the whole run so that
//! `BEGIN`/`COMMIT`/`ROLLBACK` and `pg_advisory_lock` all act on the same
//! session. Use [`apply_migrations`] for the common path, or wrap your own
//! connection with [`PostgresAdapter`].

use async_trait::async_trait;
use migratrom::{
    apply_migrations as core_apply, ApplyOptions, ApplyResult, Db, Migration, MigratromError,
    PostgresDialect, Row,
};
use sqlx::pool::PoolConnection;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Row as SqlxRow};
use tokio::sync::Mutex;

fn db_err(e: sqlx::Error) -> MigratromError {
    MigratromError::Db(e.to_string())
}

struct Inner {
    conn: PoolConnection<Postgres>,
    /// Transaction nesting depth; only the outermost begin/commit touches SQL.
    depth: u32,
}

/// A [`Db`] over one pinned PostgreSQL connection.
pub struct PostgresAdapter {
    inner: Mutex<Inner>,
}

impl PostgresAdapter {
    /// Wrap an acquired pooled connection.
    pub fn new(conn: PoolConnection<Postgres>) -> Self {
        Self {
            inner: Mutex::new(Inner { conn, depth: 0 }),
        }
    }
}

struct PgRowWrap(PgRow);

impl Row for PgRowWrap {
    fn i64_at(&self, idx: usize) -> Option<i64> {
        self.0.try_get::<i64, _>(idx).ok()
    }
    fn str_at(&self, idx: usize) -> Option<String> {
        self.0.try_get::<String, _>(idx).ok()
    }
}

fn read_check(row: &PgRow) -> Result<bool, MigratromError> {
    if let Ok(b) = row.try_get::<bool, _>(0) {
        return Ok(b);
    }
    match row.try_get::<i64, _>(0) {
        Ok(i) => Ok(i != 0),
        Err(e) => Err(MigratromError::CheckShape {
            message: format!("check must return a boolean: {e}"),
            row_preview: None,
        }),
    }
}

#[async_trait]
impl Db for PostgresAdapter {
    async fn query_bool(&self, sql: &str) -> Result<bool, MigratromError> {
        let mut g = self.inner.lock().await;
        let row = sqlx::query(sql)
            .fetch_one(&mut *g.conn)
            .await
            .map_err(db_err)?;
        read_check(&row)
    }

    async fn execute(&self, sql: &str) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        sqlx::query(sql)
            .execute(&mut *g.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn query_rows(&self, sql: &str) -> Result<Vec<Box<dyn Row>>, MigratromError> {
        let mut g = self.inner.lock().await;
        let rows = sqlx::query(sql)
            .fetch_all(&mut *g.conn)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| Box::new(PgRowWrap(r)) as Box<dyn Row>)
            .collect())
    }

    async fn begin(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        if g.depth == 0 {
            sqlx::query("BEGIN")
                .execute(&mut *g.conn)
                .await
                .map_err(db_err)?;
        }
        g.depth += 1;
        Ok(())
    }

    async fn commit(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        g.depth -= 1;
        if g.depth == 0 {
            sqlx::query("COMMIT")
                .execute(&mut *g.conn)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    async fn rollback(&self) -> Result<(), MigratromError> {
        let mut g = self.inner.lock().await;
        g.depth -= 1;
        if g.depth == 0 {
            sqlx::query("ROLLBACK")
                .execute(&mut *g.conn)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }
}

/// Apply migrations against a PostgreSQL pool using [`PostgresDialect`].
///
/// Acquires one connection for the whole run (required for advisory locking),
/// then delegates to the core engine.
pub async fn apply_migrations(
    migrations: &[Migration],
    pool: &PgPool,
    options: &ApplyOptions,
) -> Result<ApplyResult, MigratromError> {
    let conn = pool.acquire().await.map_err(db_err)?;
    let adapter = PostgresAdapter::new(conn);
    core_apply(migrations, &adapter, &PostgresDialect, options).await
}
