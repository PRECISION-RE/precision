use std::error::Error;
use std::ops::ControlFlow;

use super::{CollectionSourceError, SourceNode, SourceObject, visit_source_member_occurrences};
use crate::{Projection, WireText};

/// Visits original members without copying names or discarding duplicates.
///
/// # Errors
/// Original member failure or a root/collection protocol violation.
pub fn visit_source_members<E: Error + 'static>(
    object: &SourceObject<'_>,
    visitor: &mut impl FnMut(WireText<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    visit_source_member_occurrences(object, &mut |name, _, node| visitor(name, node))
}
