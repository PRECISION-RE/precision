use std::ops::Deref;

use precision_resource_bounds::DetachedMemoryReservation;

#[derive(Debug)]
pub(crate) struct IsolationItems<Entry> {
    pub(crate) entries: Vec<Entry>,
    pub(crate) custody: Option<DetachedMemoryReservation>,
}

impl<Entry> Deref for IsolationItems<Entry> {
    type Target = [Entry];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}
