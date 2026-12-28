/// Visits canonical primitive-integer decimal text held in a fixed scalar buffer.
pub fn with_decimal_text<T: itoa::Integer, R>(value: T, visitor: impl FnOnce(&str) -> R) -> R {
    let mut buffer = itoa::Buffer::new();
    visitor(buffer.format(value))
}

#[cfg(test)]
mod tests {
    use super::with_decimal_text;

    #[test]
    fn primitive_decimal_text_matches_established_display_at_sign_and_width_boundaries() {
        for value in [
            i128::MIN,
            i128::from(i64::MIN),
            -1,
            0,
            1,
            i128::from(i64::MAX),
            i128::MAX,
        ] {
            assert_eq!(with_decimal_text(value, str::to_owned), value.to_string());
        }
        for value in [0, 1, u128::from(u64::MAX), u128::MAX] {
            let expected = value.to_string();
            assert_eq!(with_decimal_text(value, str::len), expected.len());
            assert_eq!(with_decimal_text(value, str::to_owned), expected);
        }
    }
}
