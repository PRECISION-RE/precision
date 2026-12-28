use std::fmt::Debug;
use std::ops::ControlFlow;

use super::replay_sealed::Sealed;
use super::{SourceReplayToken, SourceVisitor};

/// Owner-bound replay available only through nonzero scoped container views.
///
/// Raw providers never receive or mint replay authority.
/// This capability establishes no model validity or resource admission.
///
/// Public code cannot implement this trait: the sealing supertrait is not nameable outside this crate.
///
/// ```compile_fail,E0277
/// use std::ops::ControlFlow;
/// use precision_wire_model::{SourceReplay, SourceReplayToken, SourceVisitor};
/// #[derive(Debug)]
/// struct Raw;
/// impl SourceReplay for Raw {
///     fn visit_source_position(
///         &self,
///         _: SourceReplayToken<'_>,
///         _: &mut SourceVisitor<'_>,
///     ) -> ControlFlow<()> {
///         ControlFlow::Continue(())
///     }
/// }
/// ```
pub trait SourceReplay: Debug + Sealed {
    /// Scoped operation inherited by acquired descendants; this grants no acquisition capability.
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        crate::BufferedConsumption::Owned
    }

    /// Returns the original normalization bound to this scoped replay owner.
    fn inherited_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        None
    }

    /// Prepares one authorized occurrence without acquiring its complete subtree.
    ///
    /// # Errors
    /// Foreign occurrence authority or unavailable representation capability.
    fn visit_staged_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        Err(crate::SourceStagingError::Unavailable {
            position: replay.position(),
        }
        .into())
    }

    /// Acquires one authorized subtree before buffered model conversion.
    ///
    /// # Errors
    /// Foreign occurrence authority or unavailable provider capability.
    fn visit_buffered_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        Err(super::BufferedSourceError::Acquisition(
            crate::BufferedAcquisitionError::Unavailable {
                position: replay.position(),
            },
        ))
    }

    /// Delivers one authorized value without scanning its predecessors.
    fn visit_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()>;
}
