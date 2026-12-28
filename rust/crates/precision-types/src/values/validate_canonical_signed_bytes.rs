use super::IntegerValueParseError;
use super::constants::SIGN_BIT_MASK;

/// Checks minimal signed-byte spelling from the first two bytes, leaving the suffix unread.
///
/// # Errors
/// Empty encoding or redundant leading sign extension.
pub fn validate_canonical_signed_bytes(
    bytes: impl IntoIterator<Item = u8>,
) -> Result<(), IntegerValueParseError> {
    let mut bytes = bytes.into_iter();
    let first = bytes.next().ok_or(IntegerValueParseError::Empty)?;
    if let Some(second) = bytes.next()
        && ((first == 0 && second & SIGN_BIT_MASK == 0)
            || (first == u8::MAX && second & SIGN_BIT_MASK != 0))
    {
        return Err(IntegerValueParseError::RedundantSignExtension);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn minimal_prefix_distinguishes_required_sign_bytes_from_redundancy() {
        for bytes in [
            vec![0],
            vec![255],
            vec![0, 128],
            vec![255, 127],
            vec![128, 0],
        ] {
            assert_eq!(validate_canonical_signed_bytes(bytes), Ok(()));
        }
        assert_eq!(
            validate_canonical_signed_bytes([]),
            Err(IntegerValueParseError::Empty)
        );
        for bytes in [[0, 0], [0, 127], [255, 128], [255, 255]] {
            assert_eq!(
                validate_canonical_signed_bytes(bytes),
                Err(IntegerValueParseError::RedundantSignExtension)
            );
        }
    }

    proptest! {
        #[test]
        fn prefix_acceptance_matches_the_established_signed_encoder(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let expected = !bytes.is_empty() && num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be() == bytes;
            prop_assert_eq!(validate_canonical_signed_bytes(bytes.iter().copied()).is_ok(), expected);
        }
    }
}
