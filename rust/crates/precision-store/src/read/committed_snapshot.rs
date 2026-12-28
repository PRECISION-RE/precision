use std::sync::Arc;

/// Identity of one committed store view, shared only by readers of exactly the same bytes.
///
/// Each default value has a fresh identity. A reader can keep a clone after releasing its transaction.
/// Equality compares the live identities, without keeping the database or its pages alive.
#[derive(Clone, Debug, Default)]
pub struct CommittedSnapshot(Arc<()>);

impl PartialEq for CommittedSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for CommittedSnapshot {}
