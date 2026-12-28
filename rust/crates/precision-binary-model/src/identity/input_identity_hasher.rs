use sha2::{Digest, Sha256};

use super::InputIdentity;

/// Incremental exact input identity over original bytes in their supplied order.
#[derive(Debug, Default)]
pub struct InputIdentityHasher(Sha256);

impl InputIdentityHasher {
    /// Empty standard SHA-256 input state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Include all supplied bytes without changing their encoding or order.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Exact identity of all previously supplied bytes.
    pub fn finish(self) -> InputIdentity {
        InputIdentity::from_digest(self.0.finalize().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_preserves_standard_vectors_and_each_chunk_width() {
        assert_eq!(
            InputIdentityHasher::new().finish().to_string(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        for width in 1..=3 {
            let mut hash = InputIdentityHasher::new();
            for bytes in b"abc".chunks(width) {
                hash.update(bytes);
            }
            assert_eq!(
                hash.finish().to_string(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            );
        }
    }
}
