use std::{convert::Infallible, error::Error, ops::ControlFlow};

use precision_types::IntegerValue;
use sha2::{Digest, Sha256};

/// Canonical signed bytes of one typed integer identity field.
pub(crate) trait IdentityInteger {
    /// Original length or byte-producer refusal.
    type Error: Error + 'static;
    /// Stop a producer can report, uninhabited for an owned integer.
    type Stop;

    /// Complete canonical signed-byte length.
    fn signed_bytes_len(&self) -> Result<ControlFlow<Self::Stop, u64>, Self::Error>;

    /// Appends the complete canonical bytes or preserves the producer's refusal.
    fn append_signed_bytes(
        self,
        digest: &mut Sha256,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
}

impl IdentityInteger for &IntegerValue {
    type Error = Infallible;
    type Stop = Infallible;

    fn signed_bytes_len(&self) -> Result<ControlFlow<Infallible, u64>, Self::Error> {
        Ok(ControlFlow::Continue(IntegerValue::signed_bytes_len(self)))
    }

    fn append_signed_bytes(
        self,
        digest: &mut Sha256,
    ) -> Result<ControlFlow<Infallible>, Self::Error> {
        for byte in self.signed_bytes_be_iter() {
            digest.update([byte]);
        }
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
mod tests;
