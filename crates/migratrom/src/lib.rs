//! Migratrom: declarative, self-verifying database migrations.
//!
//! The core engine is database-agnostic. It talks to a database only through the
//! [`Db`] trait (implemented by adapter crates) and generates SQL only through the
//! [`SqlDialect`] trait (with [`PostgresDialect`] and [`SqliteDialect`] built in).
//!
//! A [`Migration`] is a node in a dependency DAG carrying ordered [`Operation`]s.
//! Each operation is self-verifying — a precheck, the DDL, and a postcheck — and
//! idempotent: when its postcheck already passes it is skipped. Applied migrations
//! are recorded with a cross-language checksum (`migratrom/ops/v1`) so edits to an
//! applied body are detected.
//!
//! ```no_run
//! # async fn run(db: &dyn migratrom::Db) -> Result<(), migratrom::MigratromError> {
//! use migratrom::{apply_migrations, ApplyOptions, ColumnDef, Migration, PostgresDialect};
//! use migratrom::operations::create_table;
//!
//! let dialect = PostgresDialect;
//! let m1 = Migration::new(
//!     1,
//!     None,
//!     vec![create_table("public", "users", &[ColumnDef::new("id", "bigint")], None, &dialect)?],
//! );
//! apply_migrations(&[m1], db, &dialect, &ApplyOptions::default()).await?;
//! # Ok(())
//! # }
//! ```

pub mod checksum;
pub mod operations;

mod db;
mod error;
mod graph;
mod logger;
mod runner;
mod sql;
mod types;

pub use db::{with_transaction, Db, Row};
pub use error::{MigratromError, Result};
pub use graph::plan_order;
pub use logger::{ConsoleLogger, MigrationLogger};
pub use runner::{
    advisory_lock_key, apply_migrations, ensure_history_table, read_applied_ids,
    read_applied_records, record_migration, run_operation, AppliedRecord, ApplyOptions, OpOutcome,
    DEFAULT_HISTORY_TABLE,
};
pub use sql::{PostgresDialect, SqlDialect, SqliteDialect};
pub use types::{
    ApplyResult, Check, ColumnDef, CreateIndexOptions, DialectCapabilities, ExecuteStep,
    ForeignKeyReference, ForeignKeySpec, Migration, Operation, PrimaryKey, ReferentialAction,
};
