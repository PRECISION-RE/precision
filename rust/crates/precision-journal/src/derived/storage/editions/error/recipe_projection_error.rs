/// A verified recipe range cannot be reapplied to the same immutable production.
#[derive(Debug, thiserror::Error)]
#[error("the verified recipe range {start}..{end} is outside a {length}-byte production")]
pub(in crate::derived::storage::editions) struct RecipeProjectionError {
    pub(in crate::derived::storage::editions) start: usize,
    pub(in crate::derived::storage::editions) end: usize,
    pub(in crate::derived::storage::editions) length: usize,
}
