use std::fmt;

use sha2::{Digest, Sha256};

/// SHA-256 digest of the bytes of an entity file, which is what a pre-image is compared by.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContentDigest([u8; 32]);

impl ContentDigest {
    /// Digest of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&base16ct::lower::encode_string(&self.0))
    }
}

impl fmt::Debug for ContentDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ContentDigest({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::ContentDigest;

    #[test]
    fn the_digest_of_abc_is_the_standard_sha256_vector() {
        assert_eq!(
            ContentDigest::of(b"abc").to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn other_bytes_give_another_digest() {
        assert_ne!(ContentDigest::of(b"a"), ContentDigest::of(b"b"));
    }
}
