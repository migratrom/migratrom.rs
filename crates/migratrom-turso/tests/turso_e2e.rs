//! End-to-end Turso tests against a real in-memory database.

use migratrom::operations::create_table;
use migratrom::{ApplyOptions, ColumnDef, Migration, MigratromError, PrimaryKey, SqliteDialect};
use migratrom_turso::apply_migrations;
use turso::{Builder, Database, Value};

/// A fresh in-memory Turso database. One `Database` handle backs a single
/// in-memory store, so state persists across `apply_migrations` calls made
/// through it.
async fn db() -> Database {
    Builder::new_local(":memory:")
        .build()
        .await
        .expect("build in-memory turso database")
}

fn users_migration() -> Migration {
    let dialect = SqliteDialect;
    let op = create_table(
        "main",
        "users",
        &[
            ColumnDef::new("id", "INTEGER"),
            ColumnDef::new("email", "TEXT"),
        ],
        Some(&PrimaryKey {
            columns: vec!["id".into()],
        }),
        &dialect,
    )
    .expect("build create_table");
    Migration::new(1, None, vec![op])
}

#[tokio::test]
async fn applies_then_skips_on_reapply() {
    let db = db().await;
    let opts = ApplyOptions::default();

    let first = apply_migrations(&[users_migration()], &db, &opts)
        .await
        .unwrap();
    assert_eq!(first.applied, vec![1]);

    // The table really exists.
    let conn = db.connect().unwrap();
    let mut rows = conn
        .query(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'users'",
            (),
        )
        .await
        .unwrap();
    let row = rows.next().await.unwrap().unwrap();
    assert_eq!(row.get_value(0).unwrap(), Value::Integer(1));

    // Re-applying is a no-op: migration 1 is already in history.
    let second = apply_migrations(&[users_migration()], &db, &opts)
        .await
        .unwrap();
    assert!(second.applied.is_empty());
}

#[tokio::test]
async fn rejects_edited_applied_migration() {
    let db = db().await;
    let opts = ApplyOptions::default();
    apply_migrations(&[users_migration()], &db, &opts)
        .await
        .unwrap();

    // Same id, different body => checksum mismatch.
    let dialect = SqliteDialect;
    let edited_op = create_table(
        "main",
        "users",
        &[ColumnDef::new("id", "INTEGER")],
        Some(&PrimaryKey {
            columns: vec!["id".into()],
        }),
        &dialect,
    )
    .unwrap();
    let edited = Migration::new(1, None, vec![edited_op]);

    let err = apply_migrations(&[edited], &db, &opts).await.unwrap_err();
    assert!(matches!(
        err,
        MigratromError::ChecksumMismatch { id: 1, .. }
    ));
}
