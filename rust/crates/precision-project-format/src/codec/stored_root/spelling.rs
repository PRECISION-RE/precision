/// Bytes of `source` before its suffix `tail`, what a reader consumed to leave it.
///
/// # Panics
///
/// When `tail` is longer than `source`.
pub(super) fn before_tail<'source>(source: &'source [u8], tail: &[u8]) -> &'source [u8] {
    source.split_at(source.len() - tail.len()).0
}

/// Whether the declared member names stand in canonical order, each strictly before the next in UTF-16.
pub(super) fn in_canonical_order(names: &[&str]) -> bool {
    names.is_sorted_by(|first, second| first.encode_utf16().lt(second.encode_utf16()))
}
