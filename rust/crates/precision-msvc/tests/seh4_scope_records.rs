//! SEH4 scope tables: a cookie header, then records whose enclosing levels name earlier records or the terminal.

use precision_msvc::{Seh4ScopeError, seh4_scope_record_count};

/// Bytes of the cookie header that precedes the records.
const HEADER_BYTES: usize = 16;
/// Bytes of one scope record.
const RECORD_BYTES: usize = 12;
/// The SEH4 terminal enclosing level.
const TERMINAL: i32 = -2;

/// A table with the given enclosing levels, each record followed by zero filter and handler words.
fn table(levels: &[i32]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER_BYTES];
    for level in levels {
        bytes.extend_from_slice(&level.to_le_bytes());
        bytes.extend_from_slice(&[0; RECORD_BYTES - 4]);
    }
    bytes
}

#[test]
fn records_under_the_terminal_and_earlier_records_are_counted() {
    assert_eq!(seh4_scope_record_count(&table(&[TERMINAL, 0, 1])), Ok(3));
    assert_eq!(seh4_scope_record_count(&table(&[])), Ok(0));
}

#[test]
fn a_table_shorter_than_its_header_is_a_size_refusal() {
    assert_eq!(
        seh4_scope_record_count(&[0; HEADER_BYTES - 1]),
        Err(Seh4ScopeError::Header {
            bytes: u64::try_from(HEADER_BYTES - 1).unwrap_or_default(),
        })
    );
}

#[test]
fn records_that_are_not_whole_are_a_size_refusal() {
    let mut bytes = table(&[TERMINAL]);
    bytes.push(0);
    assert!(matches!(
        seh4_scope_record_count(&bytes),
        Err(Seh4ScopeError::Size { .. })
    ));
}

#[test]
fn a_negative_level_other_than_the_terminal_is_a_wrong_terminal() {
    assert_eq!(
        seh4_scope_record_count(&table(&[-3])),
        Err(Seh4ScopeError::WrongTerminal {
            index: 0,
            level: -3
        })
    );
}

#[test]
fn a_level_that_is_not_an_earlier_record_is_an_enclosing_order_refusal() {
    assert_eq!(
        seh4_scope_record_count(&table(&[TERMINAL, 1])),
        Err(Seh4ScopeError::EnclosingOrder {
            index: 1,
            enclosing: 1,
        })
    );
}
