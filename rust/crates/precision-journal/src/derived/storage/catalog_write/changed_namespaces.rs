use std::ops::ControlFlow;

use precision_claims::NamespaceId;

use crate::JournalError;
use crate::derived::DerivedCatalog;

/// Visits changed namespaces once in key order without collecting either catalogue.
pub(super) fn visit_changed_namespaces(
    before: &DerivedCatalog,
    after: &DerivedCatalog,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    mut visit: impl FnMut(NamespaceId) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    let mut old = before.namespaces.keys().peekable();
    let mut new = after.namespaces.keys().peekable();
    loop {
        let old_key = old.peek().copied().copied();
        let new_key = new.peek().copied().copied();
        let key = match (old_key, new_key) {
            (None, None) => return Ok(ControlFlow::Continue(())),
            (Some(key), None) => {
                old.next();
                key
            }
            (None, Some(key)) => {
                new.next();
                key
            }
            (Some(left), Some(right)) if left == right => {
                old.next();
                new.next();
                left
            }
            (Some(left), Some(right)) if left < right => {
                old.next();
                left
            }
            (Some(_), Some(right)) => {
                new.next();
                right
            }
        };
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if before.namespaces.get(&key) != after.namespaces.get(&key) {
            visit(key)?;
        }
    }
}
