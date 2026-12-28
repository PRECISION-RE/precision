pub(super) const MAX_DECIMAL_PREFIX_BYTES: usize =
    <i128 as itoa::Integer>::MAX_STR_LEN + char::MAX.len_utf8();
