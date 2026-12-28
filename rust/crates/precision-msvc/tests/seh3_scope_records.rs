//! SEH3 scope records, runtime layout selection and the shared enclosing-level rule.

use precision_msvc::{
    EncodedScopeRecord, SEH3_TOPMOST_TRY_LEVEL, SEH4_TOPMOST_TRY_LEVEL, ScopeLayout,
    Seh3ScopeError, decode_seh3_scope_records,
};

/// One SEH3 record as the little-endian bytes the runtime writes: previous level, filter, handler.
fn record(level: i32, filter: u32, handler: u32) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[0..4].copy_from_slice(&level.to_le_bytes());
    bytes[4..8].copy_from_slice(&filter.to_le_bytes());
    bytes[8..12].copy_from_slice(&handler.to_le_bytes());
    bytes
}

fn table(records: &[[u8; 12]]) -> Vec<u8> {
    records.iter().flatten().copied().collect()
}

#[test]
fn records_keep_their_enclosing_level_and_a_null_filter_is_a_finally() {
    let bytes = table(&[
        record(SEH3_TOPMOST_TRY_LEVEL, 0x1000, 0x2000),
        record(0, 0, 0x3000),
        record(1, 0x4000, 0x5000),
    ]);

    let records = decode_seh3_scope_records(&bytes).unwrap();

    assert_eq!(
        records,
        vec![
            EncodedScopeRecord::new(0, SEH3_TOPMOST_TRY_LEVEL, 0x1000, 0x2000),
            EncodedScopeRecord::new(1, 0, 0, 0x3000),
            EncodedScopeRecord::new(2, 1, 0x4000, 0x5000),
        ]
    );
    assert!(!records[0].is_finally());
    assert!(records[1].is_finally());
}

#[test]
fn a_table_whose_size_is_not_a_multiple_of_the_record_is_refused_with_its_size() {
    let mut bytes = table(&[record(SEH3_TOPMOST_TRY_LEVEL, 1, 2)]);
    bytes.push(0);

    assert!(matches!(
        decode_seh3_scope_records(&bytes),
        Err(Seh3ScopeError::Size { bytes: 13 })
    ));
}

#[test]
fn a_negative_level_other_than_the_seh3_terminal_is_a_wrong_terminal() {
    let bytes = table(&[record(SEH4_TOPMOST_TRY_LEVEL, 1, 2)]);

    assert!(matches!(
        decode_seh3_scope_records(&bytes),
        Err(Seh3ScopeError::WrongTerminal {
            index: 0,
            level: SEH4_TOPMOST_TRY_LEVEL,
        })
    ));
}

#[test]
fn an_enclosing_level_that_is_not_an_earlier_record_is_refused() {
    let self_enclosing = table(&[record(SEH3_TOPMOST_TRY_LEVEL, 1, 2), record(1, 3, 4)]);
    let later = table(&[record(SEH3_TOPMOST_TRY_LEVEL, 1, 2), record(2, 3, 4)]);

    assert!(matches!(
        decode_seh3_scope_records(&self_enclosing),
        Err(Seh3ScopeError::EnclosingOrder {
            index: 1,
            enclosing: 1,
        })
    ));
    assert!(matches!(
        decode_seh3_scope_records(&later),
        Err(Seh3ScopeError::EnclosingOrder {
            index: 1,
            enclosing: 2,
        })
    ));
}

#[test]
fn the_runtime_symbol_a_function_references_selects_its_layout() {
    for symbol in [&b"__except_handler3"[..], b"__SEH_prolog"] {
        assert_eq!(
            ScopeLayout::from_runtime_symbol(symbol).unwrap(),
            ScopeLayout::Seh3
        );
    }
    for symbol in [
        &b"__except_handler4"[..],
        b"__SEH_prolog4",
        b"__SEH_prolog4_GS",
    ] {
        assert_eq!(
            ScopeLayout::from_runtime_symbol(symbol).unwrap(),
            ScopeLayout::Seh4
        );
    }
    assert!(ScopeLayout::from_runtime_symbol(b"__except_handler5").is_err());
    assert!(ScopeLayout::from_runtime_symbol(b"_except_handler3").is_err());
}

#[test]
fn each_layout_names_its_own_terminal_level() {
    assert_eq!(
        ScopeLayout::Seh3.topmost_try_level(),
        SEH3_TOPMOST_TRY_LEVEL
    );
    assert_eq!(
        ScopeLayout::Seh4.topmost_try_level(),
        SEH4_TOPMOST_TRY_LEVEL
    );
}
