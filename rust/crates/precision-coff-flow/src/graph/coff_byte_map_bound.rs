/// How far the bytes of a byte-index table reach, as derived from the guard of its load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffByteMapBound {
    /// The guard on the index register admits the byte indices from zero up to `count`, each a byte of the map.
    Guard {
        /// Number of admitted byte indices.
        count: u64,
    },
    /// No guard range bounds the map, so the bytes stay a reference of unknown extent.
    Unbounded,
}
