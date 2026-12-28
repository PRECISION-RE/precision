use super::InputIdentity;
use super::constants::{SHA256_DIGEST_BYTES, SHA256_HEX_CHARS};

impl InputIdentity {
    /// Decodes a fixed lowercase SHA-256 spelling directly into its digest.
    #[must_use]
    pub fn from_hexadecimal_digest(text: &[u8; SHA256_HEX_CHARS]) -> Option<Self> {
        let mut digest = [0; SHA256_DIGEST_BYTES];
        base16ct::lower::decode(text, &mut digest).ok()?;
        Some(Self::from_digest(digest))
    }

    /// Fixed destination and decoder result for one lowercase digest.
    #[must_use]
    pub const fn hexadecimal_decoding_workspace() -> usize {
        size_of::<[u8; SHA256_DIGEST_BYTES]>()
            + size_of::<Result<&[u8], base16ct::Error>>()
            + size_of::<&[u8; SHA256_HEX_CHARS]>()
    }

    /// Compares the exact lowercase spelling with a borrowed SHA-256 digest.
    #[must_use]
    pub fn matches_hexadecimal_digest(
        text: &[u8; SHA256_HEX_CHARS],
        expected: &[u8; SHA256_DIGEST_BYTES],
    ) -> bool {
        let mut index = 0;
        while let Some(&byte) = expected.get(index) {
            if text.get(index * 2).copied() != Some(lowercase_hex_digit(byte >> 4))
                || text.get(index * 2 + 1).copied() != Some(lowercase_hex_digit(byte & 0x0f))
            {
                return false;
            }
            index += 1;
        }
        true
    }

    /// Local cursor and scalar storage used during hexadecimal comparison.
    #[must_use]
    pub const fn hexadecimal_comparison_workspace() -> usize {
        size_of::<(usize, u8)>()
    }

    /// Visits the lowercase hexadecimal identity in a fixed scalar buffer.
    ///
    /// # Panics
    ///
    /// Panics if the fixed hexadecimal capacity cannot hold the fixed digest encoding.
    ///
    /// ```compile_fail
    /// use precision_binary_model::InputIdentity;
    /// let identity = InputIdentity::of_content(b"input");
    /// let escaped = identity.with_hexadecimal_text(|text| text);
    /// ```
    #[expect(
        clippy::expect_used,
        reason = "hexadecimal capacity is twice the fixed digest width"
    )]
    pub fn with_hexadecimal_text<R>(&self, visitor: impl FnOnce(&str) -> R) -> R {
        let mut buffer = [0; SHA256_HEX_CHARS];
        let text = base16ct::lower::encode_str(self.digest(), &mut buffer)
            .expect("fixed digest hexadecimal capacity");
        visitor(text)
    }
}

fn lowercase_hex_digit(nibble: u8) -> u8 {
    if nibble < 10 {
        b'0' + nibble
    } else {
        b'a' + (nibble - 10)
    }
}

#[cfg(test)]
mod tests {
    use super::InputIdentity;
    use crate::identity::constants::SHA256_DIGEST_BYTES;

    #[test]
    fn scoped_hexadecimal_text_covers_every_digest_byte_without_changing_spelling() {
        for byte in u8::MIN..=u8::MAX {
            let digest = [byte; SHA256_DIGEST_BYTES];
            let identity = InputIdentity::from_digest(digest);
            let expected = base16ct::lower::encode_string(&digest);
            identity.with_hexadecimal_text(|text| {
                assert_eq!(text, expected);
                assert_eq!(text.len(), super::SHA256_HEX_CHARS);
                assert_eq!(text.parse::<InputIdentity>(), Ok(identity));
                let exact = text.as_bytes().try_into().unwrap();
                assert!(InputIdentity::matches_hexadecimal_digest(
                    exact,
                    identity.digest()
                ));
                assert_eq!(
                    InputIdentity::from_hexadecimal_digest(exact),
                    Some(identity)
                );
                assert!(!InputIdentity::matches_hexadecimal_digest(
                    exact,
                    &[byte ^ 1; SHA256_DIGEST_BYTES],
                ));
                let upper = text.to_ascii_uppercase();
                let upper_exact = upper.as_bytes().try_into().unwrap();
                assert_eq!(
                    InputIdentity::from_hexadecimal_digest(upper_exact),
                    (upper == text).then_some(identity),
                );
                assert_eq!(
                    InputIdentity::matches_hexadecimal_digest(upper_exact, identity.digest()),
                    upper == text,
                );
            });
        }
    }
}
