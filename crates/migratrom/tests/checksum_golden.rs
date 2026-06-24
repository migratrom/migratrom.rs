//! Cross-language golden vectors for the canonical encoding and checksum.
//!
//! These values are shared verbatim with `migratrom.js/src_tests/checksum.test.ts`
//! and `migratrom.swift/docs/CHECKSUM_FORMAT.md`. If they change, the Rust port
//! has diverged from its siblings and can no longer share a history table.

use migratrom::checksum::{canonical_encode, checksum, parse_checksum, verify_checksum};
use migratrom::{Check, ExecuteStep, MigratromError, Operation};

const CANONICAL_HEX: &str = "000000106d6967726174726f6d2f6f70732f7631000000010000000a7461626c652e7573657200000013437265617465207461626c652022757365722200000000010000002b656e73757265207461626c6520227075626c6963222e22757365722220646f6573206e6f742065786973740000009453454c454354204e4f542045584953545320280a202053454c45435420312046524f4d2070675f636c61737320630a20204a4f494e2070675f6e616d657370616365206e204f4e206e2e6f6964203d20632e72656c6e616d6573706163650a20205748455245206e2e6e73706e616d65203d20277075626c69632720414e4420632e72656c6e616d65203d202775736572270a290000000100000013637265617465207461626c65202275736572220000003a435245415445205441424c4520227075626c6963222e22757365722220280a20202269642220626967696e74205052494d415259204b45590a290000000100000023656e73757265207461626c6520227075626c6963222e227573657222206578697374730000009053454c4543542045584953545320280a202053454c45435420312046524f4d2070675f636c61737320630a20204a4f494e2070675f6e616d657370616365206e204f4e206e2e6f6964203d20632e72656c6e616d6573706163650a20205748455245206e2e6e73706e616d65203d20277075626c69632720414e4420632e72656c6e616d65203d202775736572270a29";
const GOLDEN_CHECKSUM: &str =
    "sha256/94ed9b803f3f1aab13781edaf6ffbba94834295dce1ca5a64ac5135bd5998505";

fn golden_operation() -> Operation {
    Operation {
        id: "table.user".into(),
        label: "Create table \"user\"".into(),
        precheck: vec![Check::new(
            "ensure table \"public\".\"user\" does not exist",
            "SELECT NOT EXISTS (\n  SELECT 1 FROM pg_class c\n  JOIN pg_namespace n ON n.oid = c.relnamespace\n  WHERE n.nspname = 'public' AND c.relname = 'user'\n)",
        )],
        execute: vec![ExecuteStep::new(
            "create table \"user\"",
            "CREATE TABLE \"public\".\"user\" (\n  \"id\" bigint PRIMARY KEY\n)",
        )],
        postcheck: vec![Check::new(
            "ensure table \"public\".\"user\" exists",
            "SELECT EXISTS (\n  SELECT 1 FROM pg_class c\n  JOIN pg_namespace n ON n.oid = c.relnamespace\n  WHERE n.nspname = 'public' AND c.relname = 'user'\n)",
        )],
        outside_transaction: false,
    }
}

#[test]
fn matches_the_canonical_encoding_golden_vector() {
    assert_eq!(
        hex::encode(canonical_encode(&[golden_operation()])),
        CANONICAL_HEX
    );
}

#[test]
fn matches_the_checksum_golden_vector() {
    assert_eq!(checksum(&[golden_operation()]), GOLDEN_CHECKSUM);
}

#[test]
fn encodes_utf8_byte_lengths_rather_than_utf16_code_units() {
    let mut op = golden_operation();
    op.id = "é".into();
    // "é" is two UTF-8 bytes (0xc3 0xa9) prefixed by its u32 length (2).
    assert!(hex::encode(canonical_encode(&[op])).contains("00000002c3a9"));
}

#[test]
fn preserves_operation_order_and_outside_transaction() {
    let first = golden_operation();
    let mut second = golden_operation();
    second.id = "table.account".into();

    assert_ne!(
        checksum(&[first.clone(), second.clone()]),
        checksum(&[second, first.clone()])
    );

    let mut concurrently = first.clone();
    concurrently.outside_transaction = true;
    assert_ne!(checksum(&[first]), checksum(&[concurrently]));
}

#[test]
fn encodes_empty_operation_arrays() {
    // format-version field (len 16 + bytes) followed by a zero operation count.
    assert_eq!(
        hex::encode(canonical_encode(&[])),
        "000000106d6967726174726f6d2f6f70732f763100000000"
    );
    assert!(checksum(&[]).starts_with("sha256/"));
}

#[test]
fn parses_and_verifies_checksums_case_insensitively() {
    let parsed = parse_checksum(GOLDEN_CHECKSUM).unwrap();
    assert_eq!(parsed.algo, "sha256");
    assert_eq!(parsed.hex, GOLDEN_CHECKSUM.split('/').nth(1).unwrap());

    let uppercase = format!("sha256/{}", parsed.hex.to_uppercase());
    verify_checksum(&uppercase, &[golden_operation()], 1).unwrap();
}

#[test]
fn rejects_malformed_and_unknown_checksums() {
    assert!(matches!(
        parse_checksum("sha256"),
        Err(MigratromError::Config(_))
    ));
    assert!(matches!(
        parse_checksum("sha256/not-hex"),
        Err(MigratromError::Config(_))
    ));
    assert!(matches!(
        verify_checksum("unknown/deadbeef", &[golden_operation()], 1),
        Err(MigratromError::Config(_))
    ));
}

#[test]
fn rejects_edited_operations() {
    let mut edited = golden_operation();
    edited.execute[0].sql = "CREATE TABLE \"public\".\"user\" (\"id\" int)".into();
    let err = verify_checksum(GOLDEN_CHECKSUM, &[edited], 7).unwrap_err();
    match err {
        MigratromError::ChecksumMismatch { id, expected, .. } => {
            assert_eq!(id, 7);
            assert_eq!(expected, GOLDEN_CHECKSUM);
        }
        other => panic!("expected checksum mismatch, got {other:?}"),
    }
}
