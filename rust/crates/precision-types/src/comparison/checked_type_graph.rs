use super::{CheckedTypeError, TypeDefinition};
use crate::TypeId;

/// Checks strict type identity order with the original checkpoint.
pub(super) fn validate<E: std::error::Error + 'static>(
    graph: &[(TypeId, TypeDefinition)],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), CheckedTypeError<E>> {
    checkpoint().map_err(CheckedTypeError::Stopped)?;
    for (preceding, [(first, _), (second, _)]) in graph.array_windows().enumerate() {
        checkpoint().map_err(CheckedTypeError::Stopped)?;
        if first >= second {
            return Err(CheckedTypeError::GraphNotOrdered {
                index: preceding + 1,
            });
        }
    }
    Ok(())
}

/// Locates one identity without hiding comparison work from the checkpoint.
pub(super) fn lookup<'graph, E: std::error::Error + 'static>(
    graph: &'graph [(TypeId, TypeDefinition)],
    identity: TypeId,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Option<&'graph TypeDefinition>, CheckedTypeError<E>> {
    let mut remaining = graph;
    while !remaining.is_empty() {
        checkpoint().map_err(CheckedTypeError::Stopped)?;
        let (before, from) = remaining.split_at(remaining.len() / 2);
        let Some(((found, definition), after)) = from.split_first() else {
            break;
        };
        match found.cmp(&identity) {
            std::cmp::Ordering::Less => remaining = after,
            std::cmp::Ordering::Greater => remaining = before,
            std::cmp::Ordering::Equal => return Ok(Some(definition)),
        }
    }
    Ok(None)
}
