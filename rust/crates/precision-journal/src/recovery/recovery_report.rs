use crate::numbering::Sequence;

/// What recovery did when the journal was opened.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    replayed: Vec<Sequence>,
    leftovers_removed: usize,
}

impl RecoveryReport {
    pub(crate) const fn new(replayed: Vec<Sequence>, leftovers_removed: usize) -> Self {
        Self {
            replayed,
            leftovers_removed,
        }
    }

    /// The pending entries recovery materialized, in order.
    #[must_use]
    pub fn replayed(&self) -> &[Sequence] {
        &self.replayed
    }

    /// Temporary files a crash left in the tree and recovery removed.
    #[must_use]
    pub const fn leftovers_removed(&self) -> usize {
        self.leftovers_removed
    }
}
