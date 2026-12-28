use precision_claims::NamespaceEvidence;

/// The records of one chunk from a logical namespace position, and whether the chunk holds records after them.
#[derive(Debug)]
pub struct EvidenceChunkWindow {
    /// Records of the window, in the order the chunk holds them.
    pub records: Vec<NamespaceEvidence>,
    /// Whether the chunk holds a record after the window.
    pub has_more: bool,
}
