//! Runnable example: apply two migrations to an in-memory Turso database.
//!
//! ```sh
//! cargo run -p migratrom-turso --example basic
//! ```

use migratrom::operations::{add_column, create_table};
use migratrom::{ApplyOptions, ColumnDef, Migration, PrimaryKey, SqliteDialect};
use migratrom_turso::apply_migrations;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = turso::Builder::new_local(":memory:").build().await?;

    let dialect = SqliteDialect;
    let schema = "main";

    let m1 = Migration::new(
        1,
        None,
        vec![create_table(
            schema,
            "users",
            &[
                ColumnDef::new("id", "INTEGER"),
                ColumnDef::new("email", "TEXT"),
            ],
            Some(&PrimaryKey {
                columns: vec!["id".into()],
            }),
            &dialect,
        )?],
    );

    let m2 = Migration::new(
        2,
        Some(1),
        vec![add_column(
            schema,
            "users",
            &ColumnDef::new("name", "TEXT").nullable(true),
            &dialect,
        )?],
    );

    let result = apply_migrations(&[m1, m2], &db, &ApplyOptions::default()).await?;
    println!("applied migration ids: {:?}", result.applied);
    if !result.skipped_ops.is_empty() {
        println!("skipped operations: {:?}", result.skipped_ops);
    }
    Ok(())
}
