//! Public operation-builder surface.
//!
//! Each exported builder returns a self-verifying [`crate::Operation`] with
//! stable ids, human-readable labels, prechecks, DDL/DML steps, and postchecks.

mod columns;
mod constraints;
mod helpers;
mod indexes;
mod raw;
mod schema_objects;
mod tables;

pub use columns::{set_column_default, set_column_not_null};
pub use constraints::{add_check, add_foreign_key, add_primary_key, add_unique};
pub use indexes::create_index;
pub use raw::{raw_sql, RawCheck, RawSqlInput, RawStep};
pub use schema_objects::{
    add_enum_value, create_extension, create_materialized_view, create_schema, create_sequence,
    create_type, create_view, AddEnumValueOptions, CreateExtensionOptions,
};
pub use tables::{add_column, create_table, rename_column, rename_table};
