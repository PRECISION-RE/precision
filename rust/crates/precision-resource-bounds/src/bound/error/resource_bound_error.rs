use thiserror::Error;

use crate::bound::ResourceBound;

/// Failure raised when work reaches a resource bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResourceBoundError {
    /// Cumulative accounting exceeded the representable range.
    #[error("resource accounting for {bound} overflowed: {current} plus {additional}")]
    AccountingOverflow {
        /// Resource being accumulated.
        bound: ResourceBound,
        /// Previously admitted total.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        current: u64,
        /// Additional requested quantity.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        additional: u64,
    },
    /// Multiplication exceeded the accounting representation.
    #[error(
        "resource accounting for {bound} overflowed: {multiplicand} times {multiplier} exceeds {maximum}"
    )]
    MultiplicationOverflow {
        /// Resource being accounted.
        bound: ResourceBound,
        /// Original quantity being multiplied.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        multiplicand: u64,
        /// Original multiplication factor.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        multiplier: u64,
        /// Maximum representable product.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        maximum: u64,
    },
    /// An admitted quantity cannot fit its target integer representation.
    #[error("resource accounting for {bound} cannot represent {value}, maximum is {maximum}")]
    RepresentationOverflow {
        /// Resource being represented.
        bound: ResourceBound,
        /// Original admitted quantity.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        value: u64,
        /// Maximum value of the target representation.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        maximum: u64,
    },
    /// A value exceeded the limit of its bound.
    #[error(
        "resource bound {bound} reached: {attempted} {} attempted, limit is {limit} {}",
        .bound.unit(),
        .bound.unit()
    )]
    LimitReached {
        /// Bound that was reached; its unit is the unit of `limit` and `attempted`.
        bound: ResourceBound,
        /// Configured limit.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        limit: u64,
        /// Value that exceeded the limit.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        attempted: u64,
    },
}

impl ResourceBoundError {
    /// Whether the recorded operands establish the stated numeric refusal.
    #[must_use]
    pub fn proves_refusal(&self) -> bool {
        match *self {
            Self::AccountingOverflow {
                current,
                additional,
                ..
            } => current.checked_add(additional).is_none(),
            Self::MultiplicationOverflow {
                multiplicand,
                multiplier,
                maximum,
                ..
            } => multiplicand
                .checked_mul(multiplier)
                .is_none_or(|product| product > maximum),
            Self::RepresentationOverflow { value, maximum, .. } => value > maximum,
            Self::LimitReached {
                limit, attempted, ..
            } => attempted > limit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceBoundError;
    use crate::bound::ResourceBound;
    use std::error::Error as _;
    use strum::{EnumCount as _, IntoEnumIterator as _};

    #[test]
    fn full_width_refusals_have_finite_display_lengths_for_every_actual_bound_and_unit() {
        let mut maximum_lengths = [0; 4];
        let mut widest_bounds = [None; 4];
        let mut witnesses = 0;
        for bound in ResourceBound::iter() {
            for (index, cause) in [
                ResourceBoundError::AccountingOverflow {
                    bound,
                    current: u64::MAX,
                    additional: u64::MAX,
                },
                ResourceBoundError::MultiplicationOverflow {
                    bound,
                    multiplicand: u64::MAX,
                    multiplier: u64::MAX,
                    maximum: u64::MAX,
                },
                ResourceBoundError::RepresentationOverflow {
                    bound,
                    value: u64::MAX,
                    maximum: u64::MAX - 1,
                },
                ResourceBoundError::LimitReached {
                    bound,
                    attempted: u64::MAX,
                    limit: u64::MAX - 1,
                },
            ]
            .into_iter()
            .enumerate()
            {
                assert!(cause.proves_refusal(), "{cause:?}");
                assert!(cause.source().is_none(), "{cause:?}");
                let bytes = cause.to_string().len();
                if bytes > maximum_lengths[index] {
                    maximum_lengths[index] = bytes;
                    widest_bounds[index] = Some(bound);
                }
                witnesses += 1;
            }
        }
        assert_eq!(witnesses, ResourceBound::COUNT * maximum_lengths.len());
        assert_eq!(maximum_lengths, [106, 136, 118, 128]);
        assert_eq!(widest_bounds[3], Some(ResourceBound::PassTimeBudget));
        eprintln!(
            "resource diagnostic witnesses={witnesses} maximum_bytes={maximum_lengths:?} widest_bounds={widest_bounds:?}"
        );
    }

    #[test]
    fn numeric_refusal_validation_preserves_original_operands_and_target_width() {
        let bound = ResourceBound::PassMemory;
        for (cause, expected) in [
            (
                ResourceBoundError::AccountingOverflow {
                    bound,
                    current: u64::MAX,
                    additional: 1,
                },
                true,
            ),
            (
                ResourceBoundError::AccountingOverflow {
                    bound,
                    current: 1,
                    additional: 1,
                },
                false,
            ),
            (
                ResourceBoundError::MultiplicationOverflow {
                    bound,
                    multiplicand: u64::MAX,
                    multiplier: 2,
                    maximum: u64::MAX,
                },
                true,
            ),
            (
                ResourceBoundError::MultiplicationOverflow {
                    bound,
                    multiplicand: u64::from(u32::MAX),
                    multiplier: 2,
                    maximum: u64::from(u32::MAX),
                },
                true,
            ),
            (
                ResourceBoundError::MultiplicationOverflow {
                    bound,
                    multiplicand: 1,
                    multiplier: 2,
                    maximum: u64::MAX,
                },
                false,
            ),
            (
                ResourceBoundError::RepresentationOverflow {
                    bound,
                    value: u64::from(u32::MAX) + 1,
                    maximum: u64::from(u32::MAX),
                },
                true,
            ),
            (
                ResourceBoundError::RepresentationOverflow {
                    bound,
                    value: 2,
                    maximum: 2,
                },
                false,
            ),
            (
                ResourceBoundError::LimitReached {
                    bound,
                    limit: 0,
                    attempted: 1,
                },
                true,
            ),
            (
                ResourceBoundError::LimitReached {
                    bound,
                    limit: 1,
                    attempted: 1,
                },
                false,
            ),
        ] {
            assert_eq!(cause.proves_refusal(), expected, "{cause:?}");
        }
    }

    #[test]
    fn arithmetic_refusals_preserve_full_width_decimal_fields() {
        let multiplication = ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand: u64::MAX,
            multiplier: 2,
            maximum: u64::MAX,
        };
        let representation = ResourceBoundError::RepresentationOverflow {
            bound: ResourceBound::EntryCount,
            value: u64::MAX,
            maximum: u64::from(u32::MAX),
        };
        for (cause, expected) in [
            (
                multiplication,
                serde_json::json!({"kind":"multiplication_overflow","bound":"pass-memory","multiplicand":u64::MAX.to_string(),"multiplier":"2","maximum":u64::MAX.to_string()}),
            ),
            (
                representation,
                serde_json::json!({"kind":"representation_overflow","bound":"entry-count","value":u64::MAX.to_string(),"maximum":u32::MAX.to_string()}),
            ),
        ] {
            assert_eq!(serde_json::to_value(cause).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<ResourceBoundError>(expected).unwrap(),
                cause
            );
        }
        assert!(serde_json::from_value::<ResourceBoundError>(serde_json::json!({
            "kind":"multiplication_overflow","bound":"pass-memory","multiplicand":"1","multiplier":2,"maximum":u64::MAX.to_string()
        })).is_err());
    }

    #[test]
    fn message_names_the_bound_its_values_and_the_unit() {
        let error = ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 10,
            attempted: 11,
        };
        assert_eq!(
            error.to_string(),
            "resource bound entry-count reached: 11 entries attempted, limit is 10 entries"
        );
    }
}
