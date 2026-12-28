use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;

use super::namespace_metadata_position::NamespaceMetadataPosition;
use crate::derived::{FamilyTables, with_metadata_source};
use crate::{
    AnalysisRevision, DerivedError, JournalError, NamespaceMetadataSource, NamespaceSource,
};

/// Bounded metadata window borrowed from one fully bound committed snapshot.
#[derive(bon::Builder)]
#[builder(start_fn(vis = "pub(super)"), builder_type(vis = "pub(super)"))]
pub struct NamespaceMetadataPage<'snapshot, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    reader: &'snapshot dyn StoreRead,
    memory: &'memory ScopedMemory<'resources, A>,
    positions: &'snapshot [NamespaceMetadataPosition],
    revision: AnalysisRevision,
    binding: InputIdentity,
    source: NamespaceSource,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for NamespaceMetadataPage<'_, '_, '_, A> {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("NamespaceMetadataPage")
            .field("revision", &self.revision)
            .field("binding", &self.binding)
            .field("source", &self.source)
            .field("length", &self.positions.len())
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> NamespaceMetadataPage<'_, '_, '_, A> {
    /// Coherent canonical, catalogue and configured-view revision.
    #[must_use]
    pub const fn revision(&self) -> AnalysisRevision {
        self.revision
    }

    /// Complete role, family, control and producing-metadata binding of the listing.
    #[must_use]
    pub const fn binding(&self) -> InputIdentity {
        self.binding
    }

    /// Selected production role of every position in this page.
    #[must_use]
    pub const fn source(&self) -> NamespaceSource {
        self.source
    }

    /// Number of admitted logical namespace positions.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether no namespace remains in the requested window.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }
}

impl<A> NamespaceMetadataPage<'_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Projects each exact selected source with the caller's original shared checkpoint.
    ///
    /// A consumer stop or failure prevents every later source lookup.
    /// The outer flow preserves a nested source stop independently of a consumer stop.
    ///
    /// # Errors
    /// Original store, source, admission or checkpoint refusal; consumer causes stay separate.
    pub fn visit<Stopped, V>(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut visit: impl FnMut(
            &NamespaceMetadataSource<'_, '_, '_, A>,
        ) -> Result<ControlFlow<(), ControlFlow<Stopped>>, V>,
    ) -> Result<ControlFlow<(), Result<ControlFlow<Stopped>, V>>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoint()?;
        let _frame = self
            .memory
            .reserve(
                (size_of_val(&visit)
                    + size_of::<Result<ControlFlow<(), ControlFlow<Stopped>>, V>>()
                    + size_of::<FamilyTables>()) as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        for position in self.positions {
            checkpoint()?;
            let tables = FamilyTables::of(position.generation);
            let result = with_metadata_source(
                self.reader,
                &tables,
                &position.namespace,
                self.source,
                self.memory,
                checkpoint,
                |metadata, _| match visit(metadata) {
                    Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                    Ok(ControlFlow::Continue(ControlFlow::Continue(()))) => {
                        Ok(ControlFlow::Continue(()))
                    }
                    Ok(ControlFlow::Continue(ControlFlow::Break(stopped))) => {
                        Err(VisitEnd::Stopped(stopped))
                    }
                    Err(cause) => Err(VisitEnd::Failed(cause)),
                },
            )?;
            match result {
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                ControlFlow::Continue(Ok(())) => {}
                ControlFlow::Continue(Err(VisitEnd::Stopped(stopped))) => {
                    return Ok(ControlFlow::Continue(Ok(ControlFlow::Break(stopped))));
                }
                ControlFlow::Continue(Err(VisitEnd::Failed(cause))) => {
                    return Ok(ControlFlow::Continue(Err(cause)));
                }
            }
        }
        checkpoint()?;
        Ok(ControlFlow::Continue(Ok(ControlFlow::Continue(()))))
    }
}

enum VisitEnd<Stopped, V> {
    Stopped(Stopped),
    Failed(V),
}
