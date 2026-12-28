use super::constants::{BITS_PER_BYTE, SIGN_BIT_MASK};
use super::{IntegerValueParseError, validate_canonical_signed_bytes};
use precision_binary_model::BitCount;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::cmp::Ordering;

mod checked_integer_error;
mod integer_bytes;
mod integer_source;
mod scoped_integer_value;
mod wire_value;

pub use checked_integer_error::CheckedIntegerError;
pub use scoped_integer_value::ScopedIntegerValue;

#[cfg(test)]
mod sequence_length_serializer;
#[cfg(test)]
mod sequence_probe;

/// Exact semantic integer, serialized as minimal signed big-endian two's-complement bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IntegerValue(integer_bytes::IntegerBytes);
impl IntegerValue {
    /// Owns normalized bytes under the caller's original admission and checkpoint.
    ///
    /// # Errors
    /// Original admission or checkpoint refusal, or an admitted allocation failure.
    pub fn from_signed_bytes_checked<E, G>(
        mut bytes: &[u8],
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<ScopedIntegerValue<G>, CheckedIntegerError<E>>
    where
        E: std::error::Error + 'static,
    {
        checkpoint().map_err(CheckedIntegerError::Stopped)?;
        while let Some(shorter) = without_sign_extension(bytes) {
            checkpoint().map_err(CheckedIntegerError::Stopped)?;
            bytes = shorter;
        }
        if bytes.is_empty() {
            bytes = &[0];
        }
        let frame =
            admit(1, size_of::<ScopedIntegerValue<G>>()).map_err(CheckedIntegerError::Stopped)?;
        let (storage, backing) = if bytes.len() <= integer_bytes::INLINE_CAPACITY {
            let mut inline = [0; integer_bytes::INLINE_CAPACITY];
            let mut length = 0_u8;
            for (slot, byte) in inline.iter_mut().zip(bytes.iter().copied()) {
                checkpoint().map_err(CheckedIntegerError::Stopped)?;
                *slot = byte;
                length += 1;
            }
            (
                integer_bytes::IntegerBytes::Inline {
                    bytes: inline,
                    length,
                },
                None,
            )
        } else {
            let backing =
                admit(bytes.len(), size_of::<u8>()).map_err(CheckedIntegerError::Stopped)?;
            let mut copied = Vec::new();
            copied
                .try_reserve_exact(bytes.len())
                .map_err(CheckedIntegerError::Allocation)?;
            for byte in bytes {
                checkpoint().map_err(CheckedIntegerError::Stopped)?;
                copied.push(*byte);
            }
            (integer_bytes::IntegerBytes::Heap(copied), Some(backing))
        };
        Ok(ScopedIntegerValue {
            value: Self(storage),
            _backing: backing,
            _frame: frame,
        })
    }

    /// Accepts canonical bytes under the caller's original admission and checkpoint.
    ///
    /// # Errors
    /// Original stop, canonical validation or admitted allocation failure.
    pub fn from_canonical_bytes_checked<E, G>(
        bytes: &[u8],
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<ScopedIntegerValue<G>, CheckedIntegerError<E>>
    where
        E: std::error::Error + 'static,
    {
        checkpoint().map_err(CheckedIntegerError::Stopped)?;
        validate_canonical_signed_bytes(bytes.iter().copied())
            .map_err(CheckedIntegerError::Invalid)?;
        Self::from_signed_bytes_checked(bytes, admit, checkpoint)
    }

    /// Copies this value while retaining the caller's admitted ownership grants.
    ///
    /// # Errors
    /// Original admission or checkpoint refusal, or an admitted allocation failure.
    pub fn copy_checked<E, G>(
        &self,
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<ScopedIntegerValue<G>, CheckedIntegerError<E>>
    where
        E: std::error::Error + 'static,
    {
        Self::from_signed_bytes_checked(self.0.as_slice(), admit, checkpoint)
    }

    /// Compares mathematical values with checkpoints inside unbounded byte scans.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Ordering, E> {
        checkpoint()?;
        let left = self.0.as_slice();
        let right = other.0.as_slice();
        let left_negative = is_negative(left);
        let right_negative = is_negative(right);
        let sign_order = right_negative.cmp(&left_negative);
        if sign_order != Ordering::Equal {
            return Ok(sign_order);
        }
        let length_order = if left_negative {
            right.len().cmp(&left.len())
        } else {
            left.len().cmp(&right.len())
        };
        if length_order != Ordering::Equal {
            return Ok(length_order);
        }
        for (first, second) in left.iter().zip(right) {
            checkpoint()?;
            let order = first.cmp(second);
            if order != Ordering::Equal {
                return Ok(order);
            }
        }
        Ok(Ordering::Equal)
    }

    /// Visits canonical bytes with original checkpoint and visitor failures.
    ///
    /// # Errors
    /// The first checkpoint or visitor refusal.
    pub fn visit_signed_bytes_checked<E>(
        &self,
        visit: &mut impl FnMut(u8) -> Result<(), E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), E> {
        checkpoint()?;
        for byte in self.0.as_slice() {
            checkpoint()?;
            visit(*byte)?;
        }
        Ok(())
    }

    /// Decodes signed big-endian bytes, normalizing redundant sign extension and empty zero.
    #[must_use]
    pub fn from_signed_bytes_be(bytes: &[u8]) -> Self {
        let mut bytes = bytes;
        while let Some(shorter) = without_sign_extension(bytes) {
            bytes = shorter;
        }
        if bytes.is_empty() {
            bytes = &[0];
        }
        Self(integer_bytes::IntegerBytes::from_canonical(bytes))
    }
    /// Minimal signed big-endian representation; zero is one zero byte.
    #[must_use]
    pub fn signed_bytes_be(&self) -> Vec<u8> {
        self.signed_bytes_be_iter().collect()
    }
    /// Minimal signed big-endian bytes through the owned representation.
    pub fn signed_bytes_be_iter(&self) -> impl Iterator<Item = u8> + '_ {
        self.0.as_slice().iter().copied()
    }
    /// Minimal signed encoding length without allocating its byte representation.
    #[must_use]
    pub fn signed_bytes_len(&self) -> u64 {
        self.0.as_slice().len() as u64
    }
    /// Whether the mathematical value fits an unsigned integer of the given width.
    #[must_use]
    pub fn fits_unsigned(&self, width: BitCount) -> bool {
        let bytes = self.0.as_slice();
        if is_negative(bytes) {
            return false;
        }
        let head_bits = u64::from(leading_byte(bytes).bit_width());
        width.get() >= head_bits
            && (bytes.len() as u64 - 1) <= (width.get() - head_bits) / BITS_PER_BYTE
    }
    /// Whether the value fits signed two's complement, without allocating a width-sized bound.
    #[must_use]
    pub fn fits_signed(&self, width: BitCount) -> bool {
        if width.get() == 0 {
            return false;
        }
        let bytes = self.0.as_slice();
        let leading = if is_negative(bytes) {
            leading_byte(bytes).leading_ones()
        } else {
            leading_byte(bytes).leading_zeros()
        };
        let head_bits = u64::from(u8::BITS - leading + 1);
        width.get() >= head_bits
            && (bytes.len() as u64 - 1) <= (width.get() - head_bits) / BITS_PER_BYTE
    }
    /// Whether the semantic value is Boolean zero or one.
    #[must_use]
    pub fn fits_boolean(&self) -> bool {
        matches!(self.0.as_slice(), [0 | 1])
    }
    /// Checks the canonical encoding before accepting persisted or external bytes.
    ///
    /// # Errors
    /// Rejects empty encodings and redundant leading sign bytes.
    pub fn from_canonical_bytes_be(bytes: &[u8]) -> Result<Self, IntegerValueParseError> {
        validate_canonical_signed_bytes(bytes.iter().copied())?;
        Ok(Self::from_signed_bytes_be(bytes))
    }
}
impl Ord for IntegerValue {
    fn cmp(&self, other: &Self) -> Ordering {
        let left = self.0.as_slice();
        let right = other.0.as_slice();
        let left_negative = is_negative(left);
        let right_negative = is_negative(right);
        match (left_negative, right_negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => right.len().cmp(&left.len()).then_with(|| left.cmp(right)),
            (false, false) => left.len().cmp(&right.len()).then_with(|| left.cmp(right)),
        }
    }
}
/// Most significant byte of a signed big-endian encoding, zero for an empty one.
fn leading_byte(bytes: &[u8]) -> u8 {
    bytes.first().copied().unwrap_or_default()
}

/// Sign of a signed big-endian encoding.
fn is_negative(bytes: &[u8]) -> bool {
    leading_byte(bytes) & SIGN_BIT_MASK != 0
}

/// The bytes after a leading byte that only repeats the sign of the next one.
fn without_sign_extension(bytes: &[u8]) -> Option<&[u8]> {
    match bytes {
        [0, rest @ ..] if !rest.is_empty() && !is_negative(rest) => Some(rest),
        [u8::MAX, rest @ ..] if is_negative(rest) => Some(rest),
        _ => None,
    }
}

impl PartialOrd for IntegerValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Serialize for IntegerValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.signed_bytes_be_iter())
    }
}
impl<'de> Deserialize<'de> for IntegerValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        Self::from_canonical_bytes_be(&bytes).map_err(D::Error::custom)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    fn value(value: i128) -> IntegerValue {
        IntegerValue::from_signed_bytes_be(&value.to_be_bytes())
    }
    #[test]
    fn serialization_announces_the_exact_sequence_length_and_iterator_hint() {
        let mut samples: Vec<_> = [
            -256, -255, -129, -128, -127, -1, 0, 1, 127, 128, 129, 255, 256,
        ]
        .into_iter()
        .map(value)
        .collect();
        for byte_count in [4, 5, 8, 9, 1025] {
            for leading in [0, 1, 127, 128, 255] {
                let mut bytes = vec![0; byte_count];
                bytes[0] = leading;
                samples.push(IntegerValue::from_signed_bytes_be(&bytes));
            }
        }
        for integer in samples {
            let expected = num_bigint::BigInt::from_signed_bytes_be(&integer.signed_bytes_be())
                .to_signed_bytes_be()
                .len();
            let mut bytes = integer.signed_bytes_be_iter();
            for remaining in (0..=expected).rev() {
                assert_eq!(bytes.size_hint(), (remaining, Some(remaining)));
                assert_eq!(bytes.next().is_some(), remaining != 0);
            }
            assert_eq!(
                integer
                    .serialize(super::sequence_length_serializer::SequenceLengthSerializer)
                    .unwrap(),
                (Some(expected), expected)
            );
        }
    }
    #[test]
    fn canonical_bytes_preserve_sign_and_required_sign_extension() {
        for (number, bytes) in [
            (0, vec![0]),
            (-1, vec![255]),
            (127, vec![127]),
            (128, vec![0, 128]),
            (-128, vec![128]),
            (-129, vec![255, 127]),
        ] {
            let integer = value(number);
            assert_eq!(integer.signed_bytes_be(), bytes);
            let json = serde_json::to_string(&integer).unwrap();
            assert_eq!(
                serde_json::from_str::<IntegerValue>(&json).unwrap(),
                integer
            );
            assert_eq!(
                IntegerValue::from_canonical_bytes_be(&bytes).unwrap(),
                integer
            );
        }
        assert_eq!(IntegerValue::from_signed_bytes_be(&[]), value(0));
        assert_eq!(IntegerValue::from_signed_bytes_be(&[255, 255]), value(-1));
        assert_eq!(
            IntegerValue::from_canonical_bytes_be(&[]),
            Err(IntegerValueParseError::Empty)
        );
        for bytes in [vec![0, 0], vec![255, 255], vec![0, 127], vec![255, 128]] {
            assert_eq!(
                IntegerValue::from_canonical_bytes_be(&bytes),
                Err(IntegerValueParseError::RedundantSignExtension)
            );
            assert!(
                serde_json::from_str::<IntegerValue>(&serde_json::to_string(&bytes).unwrap())
                    .is_err()
            );
        }
    }
    #[test]
    fn signed_extremes_zero_width_and_boolean_values_have_exact_boundaries() {
        for (number, signed, unsigned) in [
            (-129, false, false),
            (-128, true, false),
            (-1, true, false),
            (0, true, true),
            (127, true, true),
            (128, false, true),
            (255, false, true),
            (256, false, false),
        ] {
            assert_eq!(value(number).fits_signed(BitCount::new(8)), signed);
            assert_eq!(value(number).fits_unsigned(BitCount::new(8)), unsigned);
        }
        assert!(!value(0).fits_signed(BitCount::new(0)));
        assert!(value(0).fits_unsigned(BitCount::new(0)));
        for number in [-1, 0] {
            assert!(value(number).fits_signed(BitCount::new(1)));
        }
        assert!(!value(1).fits_signed(BitCount::new(1)));
        for number in [-1, 0, 1, 2] {
            assert_eq!(value(number).fits_boolean(), number == 0 || number == 1);
        }
    }
    #[test]
    fn arbitrary_precision_does_not_allocate_from_a_declared_extreme_width() {
        let mut bytes = vec![1];
        bytes.extend([0; 512]);
        let integer = IntegerValue::from_signed_bytes_be(&bytes);
        assert!(!integer.fits_unsigned(BitCount::new(4096)));
        assert!(integer.fits_unsigned(BitCount::new(4097)));
        assert!(!integer.fits_signed(BitCount::new(4097)));
        assert!(integer.fits_signed(BitCount::new(4098)));
        assert!(integer.fits_signed(BitCount::new(u64::MAX)));
        assert!(integer.fits_unsigned(BitCount::new(u64::MAX)));
        assert!(!integer.fits_boolean());
        let encoded = serde_json::to_string(&integer).unwrap();
        assert_eq!(
            serde_json::from_str::<IntegerValue>(&encoded).unwrap(),
            integer
        );
    }
    #[test]
    fn signed_lengths_preserve_zero_sign_boundaries_and_large_values() {
        for number in [
            -256, -255, -129, -128, -127, -1, 0, 1, 127, 128, 129, 255, 256,
        ] {
            let integer = value(number);
            assert_eq!(
                integer.signed_bytes_len(),
                u64::try_from(num_bigint::BigInt::from(number).to_signed_bytes_be().len()).unwrap()
            );
        }
        for leading in [0, 1, 127, 128, 255] {
            let mut bytes = vec![leading];
            bytes.extend([0; 1024]);
            let integer = IntegerValue::from_signed_bytes_be(&bytes);
            assert_eq!(
                integer.signed_bytes_len(),
                u64::try_from(
                    num_bigint::BigInt::from_signed_bytes_be(&bytes)
                        .to_signed_bytes_be()
                        .len()
                )
                .unwrap()
            );
        }
    }
    proptest! {
        #[test]
        fn mathematical_order_matches_bigint(first in proptest::collection::vec(any::<u8>(), 0..256), second in proptest::collection::vec(any::<u8>(), 0..256)) {
            let left = IntegerValue::from_signed_bytes_be(&first);
            let right = IntegerValue::from_signed_bytes_be(&second);
            let expected = num_bigint::BigInt::from_signed_bytes_be(&first).cmp(&num_bigint::BigInt::from_signed_bytes_be(&second));
            prop_assert_eq!(left.cmp(&right), expected);
            prop_assert_eq!(left.compare_checked(&right, &mut || Ok::<_, std::convert::Infallible>(())).unwrap(), expected);
        }

        #[test]
        fn borrowed_signed_bytes_and_serialization_match_the_established_encoder(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
            let integer = IntegerValue::from_signed_bytes_be(&bytes);
            let expected = num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be();
            prop_assert!(integer.signed_bytes_be_iter().eq(expected.iter().copied()));
            prop_assert_eq!(serde_json::to_vec(&integer).unwrap(), serde_json::to_vec(&expected).unwrap());
        }

        #[test]
        fn signed_length_matches_the_minimal_encoding(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let integer = IntegerValue::from_signed_bytes_be(&bytes);
            prop_assert_eq!(integer.signed_bytes_len(), u64::try_from(num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be().len()).unwrap());
        }

        #[test]
        fn ranges_match_independent_i128_arithmetic(number in any::<i64>(),width in 0_u32..=64) {
            let integer=value(i128::from(number));
            let signed=if width==0 {false} else {let limit=1_i128<<(width-1); i128::from(number)>=-limit && i128::from(number)<limit};
            let unsigned=number>=0 && i128::from(number)<(1_i128<<width);
            prop_assert_eq!(integer.fits_signed(BitCount::new(u64::from(width))),signed);
            prop_assert_eq!(integer.fits_unsigned(BitCount::new(u64::from(width))),unsigned);
        }
    }

    #[test]
    fn checked_integer_copy_keeps_source_and_grants_through_every_stop() {
        use std::cell::Cell;
        use std::rc::Rc;

        #[derive(Debug, thiserror::Error)]
        #[error("checkpoint stopped")]
        struct Stop;
        #[derive(Debug)]
        struct Grant(Rc<Cell<usize>>);
        impl Drop for Grant {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }

        for bytes in [vec![0, 0, 127], vec![1; 32]] {
            let expected = num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be();
            let original = bytes.clone();
            let live = Rc::new(Cell::new(0));
            let mut admit = |_, _| {
                live.set(live.get() + 1);
                Ok::<_, Stop>(Grant(live.clone()))
            };
            let mut checks = 0;
            let owned = IntegerValue::from_signed_bytes_checked(&bytes, &mut admit, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
            assert_eq!(owned.value().signed_bytes_be(), expected);
            assert_eq!(
                live.get(),
                if expected.len() <= integer_bytes::INLINE_CAPACITY {
                    1
                } else {
                    2
                }
            );
            drop(owned);
            assert_eq!(live.get(), 0);
            for stop_at in 1..=checks {
                let mut reached = 0;
                let stopped =
                    IntegerValue::from_signed_bytes_checked(&bytes, &mut admit, &mut || {
                        reached += 1;
                        if reached == stop_at {
                            Err(Stop)
                        } else {
                            Ok(())
                        }
                    });
                assert!(matches!(stopped, Err(CheckedIntegerError::Stopped(Stop))));
                assert_eq!(live.get(), 0);
                assert_eq!(bytes, original);
            }
        }
    }

    #[test]
    fn inline_boundary_preserves_unbounded_signed_values_and_hash_consistency() {
        use std::hash::{Hash, Hasher};

        for bytes in [
            vec![0, 255, 255, 255, 255, 255, 255, 255, 255],
            vec![255, 0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            let integer = IntegerValue::from_signed_bytes_be(&bytes);
            assert!(matches!(
                &integer.0,
                integer_bytes::IntegerBytes::Inline { .. }
            ));
            assert_eq!(
                integer.signed_bytes_be(),
                num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be()
            );
        }
        let bytes = vec![1; integer_bytes::INLINE_CAPACITY + 1];
        let integer = IntegerValue::from_signed_bytes_be(&bytes);
        assert!(matches!(&integer.0, integer_bytes::IntegerBytes::Heap(_)));
        let equivalent = IntegerValue::from_signed_bytes_be(&[vec![0], bytes].concat());
        assert_eq!(integer, equivalent);
        let mut first = std::collections::hash_map::DefaultHasher::new();
        let mut second = std::collections::hash_map::DefaultHasher::new();
        integer.hash(&mut first);
        equivalent.hash(&mut second);
        assert_eq!(first.finish(), second.finish());
    }

    #[test]
    fn borrowed_signed_bytes_preserve_limb_boundaries_and_long_negative_carries() {
        for byte_count in [1, 2, 3, 4, 5, 7, 8, 9, 1024, 65536] {
            for leading in [0, 1, 127, 128, 255] {
                let mut bytes = vec![0; byte_count];
                bytes[0] = leading;
                for tail in [0, 1, 127, 128, 255] {
                    *bytes.last_mut().unwrap() = tail;
                    let integer = IntegerValue::from_signed_bytes_be(&bytes);
                    let expected =
                        num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be();
                    assert!(
                        integer.signed_bytes_be_iter().eq(expected),
                        "{byte_count} bytes, leading {leading}, tail {tail}"
                    );
                }
            }
        }
    }
}
