use precision_claims::NamespaceEvidence;

/// One chunk of an evidence set: its records, and the index of the chunk that follows, when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidencePage {
    records: Vec<NamespaceEvidence>,
    next_chunk: Option<usize>,
}

impl EvidencePage {
    /// Page of `records` followed by `next_chunk`.
    #[must_use]
    pub const fn new(records: Vec<NamespaceEvidence>, next_chunk: Option<usize>) -> Self {
        Self {
            records,
            next_chunk,
        }
    }

    /// Records of this chunk, in the order the evidence set holds them.
    #[must_use]
    pub fn records(&self) -> &[NamespaceEvidence] {
        &self.records
    }

    /// Index of the chunk after this one; `None` on the last chunk.
    #[must_use]
    pub const fn next_chunk(&self) -> Option<usize> {
        self.next_chunk
    }
}
