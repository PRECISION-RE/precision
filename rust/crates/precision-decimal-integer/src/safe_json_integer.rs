/// Largest integer a JSON number carries exactly: 2^53 - 1, the IEEE-754 double safe range.
pub const MAX_SAFE_JSON_INTEGER: i128 = (1_i128 << 53) - 1;

/// Smallest integer a JSON number carries exactly: the negation of [`MAX_SAFE_JSON_INTEGER`].
pub const MIN_SAFE_JSON_INTEGER: i128 = -MAX_SAFE_JSON_INTEGER;

#[cfg(test)]
mod tests {
    use super::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER};

    #[test]
    fn the_safe_range_is_two_to_the_53_minus_one_on_both_sides() {
        assert_eq!(MAX_SAFE_JSON_INTEGER, 9_007_199_254_740_991);
        assert_eq!(MIN_SAFE_JSON_INTEGER, -9_007_199_254_740_991);
    }
}
