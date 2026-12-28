/// Engine table family represented by borrowed metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    /// One value per ordered key.
    Normal,
    /// Multiple ordered values per key.
    Multimap,
}
