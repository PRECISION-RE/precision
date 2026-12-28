use buffa::Message;
use buffa_descriptor::generated::descriptor::FileDescriptorSet;

use super::error::CompileError;

/// A compiled descriptor set: the wire form of a `FileDescriptorSet` with every imported file included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledContract {
    bytes: Vec<u8>,
}

impl CompiledContract {
    pub(super) const fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// The set as bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The set as bytes, by value.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The same set with the source locations and comments of every file removed.
    ///
    /// # Errors
    ///
    /// [`CompileError::Decode`] when the bytes are not a descriptor set.
    pub fn without_source_info(&self) -> Result<Self, CompileError> {
        let mut set = FileDescriptorSet::decode_from_slice(&self.bytes)?;
        for file in &mut set.file {
            file.source_code_info = buffa::MessageField::none();
        }
        Ok(Self::new(set.encode_to_vec()))
    }
}
