use super::StoredEvidence;

/// One evidence set as stored: its chunk files in record order and the root that lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedEvidence {
    root: StoredEvidence,
    chunks: Vec<StoredEvidence>,
}

impl EncodedEvidence {
    /// Pairs a root with its chunk files.
    #[must_use]
    pub const fn new(root: StoredEvidence, chunks: Vec<StoredEvidence>) -> Self {
        Self { root, chunks }
    }

    /// Root record that lists the chunk addresses.
    #[must_use]
    pub const fn root(&self) -> &StoredEvidence {
        &self.root
    }

    /// Chunk files in record order.
    #[must_use]
    pub fn chunks(&self) -> &[StoredEvidence] {
        &self.chunks
    }

    /// Every file of the set: the root, then the chunks.
    pub fn files(&self) -> impl Iterator<Item = &StoredEvidence> {
        std::iter::once(&self.root).chain(self.chunks.iter())
    }
}
