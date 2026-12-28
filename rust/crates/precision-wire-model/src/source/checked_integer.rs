use std::ops::ControlFlow;

use super::{CheckedIntegerError, ScalarSourceError, SourceNumber};

const DECIMAL_RADIX: u128 = 10;

pub(super) trait CheckedInteger: Sized {
    const SIGNED: bool;
    const POSITIVE_MAX: u128;
    const NEGATIVE_MAX: u128;
    fn from_magnitude(negative: bool, magnitude: u128) -> Self;
}

macro_rules! unsigned_integers {
    ($($integer:ty),+ $(,)?) => {$(
        impl CheckedInteger for $integer {
            const SIGNED: bool = false;
            const POSITIVE_MAX: u128 = <$integer>::MAX as u128;
            const NEGATIVE_MAX: u128 = 0;
            #[allow(clippy::cast_possible_truncation, reason = "the caller refuses a magnitude above the maximum")]
            fn from_magnitude(_: bool, magnitude: u128) -> Self { magnitude as Self }
        }
    )+};
}

macro_rules! signed_integers {
    ($($integer:ty),+ $(,)?) => {$(
        impl CheckedInteger for $integer {
            const SIGNED: bool = true;
            const POSITIVE_MAX: u128 = <$integer>::MAX as u128;
            const NEGATIVE_MAX: u128 = (<$integer>::MAX as u128) + 1;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_possible_wrap,
                reason = "the caller refuses a magnitude outside the range of the type"
            )]
            fn from_magnitude(negative: bool, magnitude: u128) -> Self {
                if negative && magnitude == Self::NEGATIVE_MAX {
                    Self::MIN
                } else if negative {
                    -(magnitude as Self)
                } else {
                    magnitude as Self
                }
            }
        }
    )+};
}

unsigned_integers!(u8, u16, u32, u64, u128);
signed_integers!(i8, i16, i32, i64, i128);

pub(super) fn checked_integer<T: CheckedInteger>(
    source: &dyn SourceNumber,
    reject_negative_zero: bool,
) -> Result<ControlFlow<(), T>, ScalarSourceError> {
    crate::with_typed_failure_scope(|capture| {
        checked_integer_in(source, reject_negative_zero, capture)
    })
    .map_err(|error| match error {
        crate::TypedFailureBoundaryError::Operation(source) => source,
        crate::TypedFailureBoundaryError::Unreported => ScalarSourceError::UnreportedTypedFailure,
    })
}

/// The magnitude once the decimal digit `byte` follows it, when the target still holds it.
fn append_digit<T: CheckedInteger>(magnitude: u128, byte: u8, negative: bool) -> Option<u128> {
    let limit = if negative {
        T::NEGATIVE_MAX
    } else {
        T::POSITIVE_MAX
    };
    magnitude
        .checked_mul(DECIMAL_RADIX)
        .and_then(|value| value.checked_add(u128::from(byte - b'0')))
        .filter(|value| *value <= limit)
}

fn checked_integer_in<T: CheckedInteger>(
    source: &dyn SourceNumber,
    reject_negative_zero: bool,
    capture: &crate::TypedFailureCapture,
) -> Result<ControlFlow<(), T>, ScalarSourceError> {
    match crate::projection_checkpoint()? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(()) => {}
    }
    let target = std::any::type_name::<T>();
    let origin = source.offset();
    let mut negative = false;
    let mut magnitude = 0_u128;
    let mut index = 0_usize;
    let mut digits = 0_usize;
    let mut failure = None;
    let mut stopped = false;
    let flow = source.visit_bytes(&mut |byte| {
        if stopped {
            return ControlFlow::Break(());
        }
        match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                stopped = true;
                return ControlFlow::Break(());
            }
            Err(source) => {
                stopped = true;
                failure = Some(source.into());
                return ControlFlow::Break(());
            }
        }
        let Some(next) = index.checked_add(1) else {
            stopped = true;
            failure = claim_failure(capture, CheckedIntegerError::IndexOverflow { origin });
            return ControlFlow::Break(());
        };
        if index == 0 && byte == b'-' {
            negative = true;
        } else if byte.is_ascii_digit() {
            if negative && !T::SIGNED {
                if digits == 0 && byte == b'0' {
                    digits += 1;
                    index = next;
                    return ControlFlow::Continue(());
                }
                stopped = true;
                failure = claim_failure(
                    capture,
                    CheckedIntegerError::NegativeUnsigned { target, origin },
                );
                return ControlFlow::Break(());
            }
            let Some(value) = append_digit::<T>(magnitude, byte, negative) else {
                stopped = true;
                failure = claim_failure(
                    capture,
                    CheckedIntegerError::Overflow {
                        target,
                        origin,
                        index,
                    },
                );
                return ControlFlow::Break(());
            };
            magnitude = value;
            digits += 1;
        } else {
            stopped = true;
            failure = claim_failure(
                capture,
                CheckedIntegerError::InvalidDigit {
                    target,
                    origin,
                    index,
                },
            );
            return ControlFlow::Break(());
        }
        index = next;
        ControlFlow::Continue(())
    });
    if let Some(failure) = failure {
        return Err(failure);
    }
    match crate::projection_checkpoint()? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(()) => {}
    }
    if flow.is_break() {
        return Err(ScalarSourceError::NumberStopped);
    }
    if digits == 0 {
        return Err(CheckedIntegerError::Empty { target, origin }.into());
    }
    if reject_negative_zero && negative && digits == 1 && magnitude == 0 {
        return Err(ScalarSourceError::NegativeZero { target });
    }
    if negative && !T::SIGNED {
        return Err(CheckedIntegerError::NegativeUnsigned { target, origin }.into());
    }
    Ok(ControlFlow::Continue(T::from_magnitude(
        negative, magnitude,
    )))
}

fn claim_failure(
    capture: &crate::TypedFailureCapture,
    failure: CheckedIntegerError,
) -> Option<ScalarSourceError> {
    match capture.capture() {
        Ok(true) => Some(failure.into()),
        Ok(false) => None,
        Err(source) => Some(source.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Number<'a>(&'a [u8]);

    impl SourceNumber for Number<'_> {
        fn offset(&self) -> usize {
            17
        }
        fn visit_bytes(&self, visitor: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()> {
            for byte in self.0 {
                visitor(*byte)?;
            }
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn primitive_limits_and_negative_zero_follow_the_checked_contract() {
        assert_eq!(
            checked_integer::<i8>(&Number(b"-128"), true).unwrap(),
            ControlFlow::Continue(i8::MIN)
        );
        assert_eq!(
            checked_integer::<u8>(&Number(b"255"), true).unwrap(),
            ControlFlow::Continue(u8::MAX)
        );
        assert_eq!(
            checked_integer::<i128>(&Number(b"-170141183460469231731687303715884105728"), false)
                .unwrap(),
            ControlFlow::Continue(i128::MIN)
        );
        assert_eq!(
            checked_integer::<u128>(&Number(b"340282366920938463463374607431768211455"), false)
                .unwrap(),
            ControlFlow::Continue(u128::MAX)
        );
        assert!(matches!(
            checked_integer::<i8>(&Number(b"128"), true),
            Err(ScalarSourceError::CheckedInteger(
                CheckedIntegerError::Overflow {
                    origin: 17,
                    index: 2,
                    ..
                }
            ))
        ));
        assert!(matches!(
            checked_integer::<u8>(&Number(b"-0"), true),
            Err(ScalarSourceError::NegativeZero { .. })
        ));
        assert!(matches!(
            checked_integer::<u128>(&Number(b"-0"), false),
            Err(ScalarSourceError::CheckedInteger(
                CheckedIntegerError::NegativeUnsigned { origin: 17, .. }
            ))
        ));
        assert!(matches!(
            checked_integer::<i64>(&Number(b"1.5"), true),
            Err(ScalarSourceError::CheckedInteger(
                CheckedIntegerError::InvalidDigit {
                    origin: 17,
                    index: 1,
                    ..
                }
            ))
        ));
        let source = Number(b"18446744073709551615");
        let value = <u64 as crate::SourceConstruction>::construct_direct(
            &crate::ModelOperation::raw(&crate::SourceContext::refusing()),
            crate::SourceNode::NumberView(&source),
        )
        .unwrap();
        assert_eq!(value, ControlFlow::Continue(u64::MAX));
    }

    #[test]
    fn unexpected_source_stop_is_not_a_completed_integer() {
        #[derive(Debug)]
        struct Stopped;
        impl SourceNumber for Stopped {
            fn offset(&self) -> usize {
                3
            }
            fn visit_bytes(&self, _: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()> {
                ControlFlow::Break(())
            }
        }
        assert!(matches!(
            checked_integer::<u64>(&Stopped, true),
            Err(ScalarSourceError::NumberStopped)
        ));
    }

    #[test]
    fn prior_typed_stop_does_not_become_a_scratch_refusal() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                checked_integer::<u64>(&Number(b"1"), true),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn typed_stop_during_byte_delivery_precedes_conversion() {
        #[derive(Debug)]
        struct Interrupted<'a>(&'a crate::TypedFailureCapture);
        impl SourceNumber for Interrupted<'_> {
            fn offset(&self) -> usize {
                0
            }
            fn visit_bytes(
                &self,
                visitor: &mut dyn FnMut(u8) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                assert!(visitor(b'1').is_continue());
                assert_eq!(self.0.capture(), Ok(true));
                assert!(visitor(b'x').is_break());
                ControlFlow::Break(())
            }
        }
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert!(matches!(
                checked_integer::<u64>(&Interrupted(capture), true),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn repeated_delivery_cannot_replace_the_first_conversion_failure() {
        #[derive(Debug)]
        struct Repeated;
        impl SourceNumber for Repeated {
            fn offset(&self) -> usize {
                9
            }
            fn visit_bytes(
                &self,
                visitor: &mut dyn FnMut(u8) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                for byte in b"256x" {
                    let _ = visitor(*byte);
                }
                ControlFlow::Continue(())
            }
        }
        assert!(matches!(
            checked_integer::<u8>(&Repeated, true),
            Err(ScalarSourceError::CheckedInteger(
                CheckedIntegerError::Overflow {
                    origin: 9,
                    index: 2,
                    ..
                }
            ))
        ));
    }

    #[test]
    fn conversion_failure_owns_the_typed_stop_before_later_source_work() {
        #[derive(Debug)]
        struct Later<'a> {
            capture: &'a crate::TypedFailureCapture,
            claimed: std::cell::Cell<Option<bool>>,
        }
        impl SourceNumber for Later<'_> {
            fn offset(&self) -> usize {
                0
            }
            fn visit_bytes(
                &self,
                visitor: &mut dyn FnMut(u8) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                for byte in b"256" {
                    let _ = visitor(*byte);
                }
                self.claimed.set(Some(self.capture.capture().unwrap()));
                ControlFlow::Continue(())
            }
        }
        crate::with_typed_failure_scope(|capture| {
            let later = Later {
                capture,
                claimed: std::cell::Cell::new(None),
            };
            let error = checked_integer::<u8>(&later, true).unwrap_err();
            assert!(matches!(
                error,
                ScalarSourceError::CheckedInteger(CheckedIntegerError::Overflow { .. })
            ));
            assert_eq!(later.claimed.get(), Some(false));
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
    }
}
