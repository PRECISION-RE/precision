use bon::Builder;
use precision_binary_model::VirtualAddress;

/// Explicit scope-table address and observed state indices to traverse.
#[derive(Debug, Clone, Copy, Builder)]
pub struct Seh4ScopeRequest<'a> {
    /// Unencoded compiler scope-table address.
    pub descriptor: VirtualAddress,
    /// Requested state indices; no total table length is implied.
    pub observed_states: &'a [u32],
}
