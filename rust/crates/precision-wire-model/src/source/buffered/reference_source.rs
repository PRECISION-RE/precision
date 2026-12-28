use std::ops::ControlFlow;

use super::{BufferedConsumption, BufferedSource};
use crate::source::container_projection::with_consumption_source_root;
use crate::traversal::root_protocol::try_root_protocol;
use crate::{BufferedSourceError, Projection};

/// Borrows an acquired subtree for one checked candidate conversion.
///
/// This operation preserves acquisition and scope authority without reacquiring content.
///
/// # Errors
/// Original scoped replay refusal or checked producer failure.
pub fn reference_source(
    source: BufferedSource<'_>,
    visitor: &mut dyn for<'scope> FnMut(BufferedSource<'scope>) -> ControlFlow<()>,
) -> Result<Projection, BufferedSourceError> {
    let checked = try_root_protocol(|deliver| {
        with_consumption_source_root(
            source.node(),
            BufferedConsumption::Referenced,
            &mut |node| {
                deliver(&mut || {
                    visitor(BufferedSource::with_consumption(
                        node,
                        BufferedConsumption::Referenced,
                    ))
                })
            },
        )
    });
    match checked {
        Ok(outcome) => outcome,
        Err(source) => Err(source.into()),
    }
}
