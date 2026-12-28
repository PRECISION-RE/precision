use precision_journal::{Journal, JournalError, PreparedFamilyIsolation};
use precision_store::Store;

/// Original isolation reports awaiting acceptance of this Project or its enclosing session.
#[derive(Debug, Default)]
pub struct PreparedProjectIsolations<'workspace> {
    pub(crate) opening: Option<PreparedFamilyIsolation<'workspace>>,
    pub(crate) recovery: Option<PreparedFamilyIsolation<'workspace>>,
}

impl PreparedProjectIsolations<'_> {
    /// Publishes both exact candidates after the enclosing open has been accepted.
    ///
    /// # Errors
    /// An isolation belongs to another Journal.
    pub fn publish<S: Store>(self, journal: &Journal<S>) -> Result<(), JournalError> {
        journal.publish_accepted_isolations([self.opening, self.recovery])
    }
}
