/// Effect of a producer's resource reaches on its published content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundRole {
    /// A reached bound can become a per-item outcome and changes content identity.
    Identity,
    /// Every reached bound refuses the complete run.
    Attestation,
}
