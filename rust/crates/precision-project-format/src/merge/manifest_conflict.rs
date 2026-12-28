use precision_claims::NamespaceId;

/// A member of the manifest that both sides changed to different values.
///
/// A contested policy retains the ancestor or default; a contested selection stays unselected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ManifestConflict {
    /// The arbitration policy.
    Policy,
    /// The selected recipe of one namespace.
    SelectedAnalysis {
        /// The namespace both sides selected differently.
        namespace: NamespaceId,
    },
}
