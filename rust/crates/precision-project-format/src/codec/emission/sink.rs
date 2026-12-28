use precision_binary_model::{InputIdentity, InputIdentityHasher};

use super::super::error::EmissionError;

/// Destination of canonical bytes, accepting them in order.
pub trait EmissionSink {
    /// Accepts the next bytes of the canonical form.
    ///
    /// # Errors
    ///
    /// [`EmissionError::Sink`] when the destination refuses the bytes.
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError>;
}

/// Collects the canonical bytes in memory.
#[derive(Debug, Default)]
pub struct ByteSink(Vec<u8>);

impl ByteSink {
    /// Canonical bytes accepted so far.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl EmissionSink for ByteSink {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

/// Counts the canonical bytes without retaining them.
#[derive(Debug, Default)]
pub struct CountSink(u64);

impl CountSink {
    /// Number of canonical bytes accepted so far.
    pub const fn count(&self) -> u64 {
        self.0
    }
}

impl EmissionSink for CountSink {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        let length = u64::try_from(bytes.len()).map_err(|_| EmissionError::Sink)?;
        self.0 = self.0.checked_add(length).ok_or(EmissionError::Sink)?;
        Ok(())
    }
}

/// Hashes the canonical bytes with the identity hash, without retaining them.
pub struct HashSink(InputIdentityHasher);

impl HashSink {
    /// Empty hash over no canonical bytes.
    pub fn new() -> Self {
        Self(InputIdentityHasher::new())
    }

    /// Adds canonical bytes to this digest. A hash sink cannot refuse a write.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Identity of the canonical bytes accepted so far.
    pub fn finish(self) -> InputIdentity {
        self.0.finish()
    }
}

impl std::fmt::Debug for HashSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("HashSink").finish_non_exhaustive()
    }
}

impl Default for HashSink {
    fn default() -> Self {
        Self::new()
    }
}

impl EmissionSink for HashSink {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        self.update(bytes);
        Ok(())
    }
}

/// Compares the canonical bytes with an expected record without retaining them.
#[derive(Debug)]
pub struct CompareSink<'expected> {
    expected: &'expected [u8],
    position: usize,
}

impl<'expected> CompareSink<'expected> {
    /// Comparison against `expected`, from its first byte.
    pub const fn new(expected: &'expected [u8]) -> Self {
        Self {
            expected,
            position: 0,
        }
    }

    /// Confirms that the canonical form ended exactly at the end of `expected`.
    ///
    /// # Errors
    ///
    /// [`EmissionError::Mismatch`] when the canonical form ended before `expected` did.
    pub fn finish(self) -> Result<(), EmissionError> {
        if self.position == self.expected.len() {
            Ok(())
        } else {
            Err(EmissionError::Mismatch)
        }
    }
}

impl EmissionSink for CompareSink<'_> {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        let end = self
            .position
            .checked_add(bytes.len())
            .ok_or(EmissionError::Mismatch)?;
        let expected = self
            .expected
            .get(self.position..end)
            .ok_or(EmissionError::Mismatch)?;
        if expected != bytes {
            return Err(EmissionError::Mismatch);
        }
        self.position = end;
        Ok(())
    }
}
