/// Whether a compiled descriptor set keeps the source locations and comments of its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceInfo {
    /// Keep them: the documentation of the contract is read from the comments.
    Keep,
    /// Drop them: the set changes only when the contract does.
    Drop,
}
