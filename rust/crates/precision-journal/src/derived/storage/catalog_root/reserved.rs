use std::ops::ControlFlow;

use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreError, StoreRead, TableName, VisitOutcome};

use super::{CatalogRoot, project_source, project_source_checked};
use crate::derived::DERIVED_CATALOG_KEY;
use crate::{DerivedError, JournalError};

/// Complete fixed root retaining its original source-account result admission.
#[derive(Debug)]
pub(crate) struct ReservedCatalogRoot<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    root: CatalogRoot,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

/// Counters and original stored lengths needed by the catalogue usage walk.
pub(crate) struct AccountedCatalogRoot<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    /// Routed logical namespaces.
    pub(crate) namespace_count: u64,
    /// Expected cumulative bytes of the namespace and control rows.
    pub(crate) cumulative_bytes: u64,
    /// Complete stored key and value length.
    pub(crate) row_bytes: u64,
    /// Bytes added by the stored decimal counters over their minimum spelling.
    pub(crate) variable_bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

/// The complete verified root with only a local census debit.
pub(in crate::derived::storage) struct CompactCatalogRoot<'memory> {
    root: CatalogRoot,
    _reservation: precision_wire_model::ScopedSourceScratchReceipt<'memory>,
}

/// A checked census root whose scalar counters fit the narrower representation.
pub(in crate::derived::storage) struct SmallCatalogRoot<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    incarnation: precision_binary_model::InputIdentity,
    revision: u16,
    namespace_count: u16,
    cumulative_bytes: u32,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> SmallCatalogRoot<'_, '_, A> {
    pub(in crate::derived::storage) const fn incarnation(
        &self,
    ) -> precision_binary_model::InputIdentity {
        self.incarnation
    }

    pub(in crate::derived::storage) const fn revision(&self) -> crate::Sequence {
        crate::Sequence::new(self.revision as u64)
    }

    pub(in crate::derived::storage) const fn namespace_count(&self) -> u64 {
        self.namespace_count as u64
    }

    pub(in crate::derived::storage) fn into_inner(
        mut self,
    ) -> Result<ControlFlow<(), CatalogRoot>, JournalError>
    where
        A::Error: Into<DerivedError>,
    {
        let growth = size_of::<ReservedCatalogRoot<'_, '_, A>>() - size_of::<Self>();
        let admitted = self.reservation.grow(growth as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(Into::<DerivedError>::into)?;
        Ok(ControlFlow::Continue(CatalogRoot {
            incarnation: self.incarnation,
            revision: self.revision(),
            namespace_count: u64::from(self.namespace_count),
            cumulative_bytes: u64::from(self.cumulative_bytes),
        }))
    }
}

impl CompactCatalogRoot<'_> {
    pub(in crate::derived::storage) const fn root(&self) -> &CatalogRoot {
        &self.root
    }

    pub(in crate::derived::storage) fn into_inner(self) -> CatalogRoot {
        self.root
    }
}

impl<A: ResourceAdmission + ?Sized> ReservedCatalogRoot<'_, '_, A> {
    /// Fixed root facts while their original result admission remains live.
    pub(crate) const fn root(&self) -> &CatalogRoot {
        &self.root
    }

    /// Consumes the grant; an owned consumer admits the returned value's further residency.
    pub(in crate::derived::storage) fn into_inner(self) -> CatalogRoot {
        self.root
    }
}

impl<'memory, 'resources, A> ReservedCatalogRoot<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(in crate::derived::storage) fn into_small_census(
        self,
    ) -> Result<SmallCatalogRoot<'memory, 'resources, A>, Self> {
        let Some(savings) = size_of::<Self>()
            .checked_sub(size_of::<SmallCatalogRoot<'_, '_, A>>())
            .filter(|&bytes| bytes != 0)
        else {
            return Err(self);
        };
        if !self.reservation.has_unregistered_debit() {
            return Err(self);
        }
        let (Ok(revision), Ok(namespace_count), Ok(cumulative_bytes)) = (
            u16::try_from(self.root.revision.get()),
            u16::try_from(self.root.namespace_count),
            u32::try_from(self.root.cumulative_bytes),
        ) else {
            return Err(self);
        };
        let Self {
            root,
            mut reservation,
        } = self;
        let released = reservation.shrink(savings as u64);
        debug_assert!(released);
        Ok(SmallCatalogRoot {
            incarnation: root.incarnation,
            revision,
            namespace_count,
            cumulative_bytes,
            reservation,
        })
    }

    /// Transfers the complete root when the local debit is smaller.
    #[expect(
        clippy::expect_used,
        reason = "the same reservation was just checked to hold a local debit"
    )]
    pub(in crate::derived::storage) fn into_compact_census(
        self,
    ) -> Result<CompactCatalogRoot<'memory>, Self> {
        let Some(savings) = size_of::<Self>()
            .checked_sub(size_of::<CompactCatalogRoot<'_>>())
            .filter(|&bytes| bytes != 0)
        else {
            return Err(self);
        };
        if !self.reservation.has_unregistered_debit() {
            return Err(self);
        }
        let Self {
            root,
            mut reservation,
        } = self;
        let released = reservation.shrink(savings as u64);
        debug_assert!(released);
        let retained = reservation
            .borrow_source_debit()
            .expect("the checked root retains a local debit");
        Ok(CompactCatalogRoot {
            root,
            _reservation: retained,
        })
    }

    #[cfg(test)]
    fn read_source_checked(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let _failure_slot = memory
            .reserve(size_of::<Option<JournalError>>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let mut failure = None;
        let result = Self::read_source_checked_with(bytes, memory, checkpoint, &mut |source| {
            failure = Some(source);
        });
        failure.map_or(result, Err)
    }

    /// Projects a stored root under the original source account and checkpoint.
    ///
    /// # Errors
    /// Original checkpoint, source, model or account refusal.
    fn read_source_checked_with(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        report_checkpoint: &mut dyn FnMut(JournalError),
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let reservation = memory.reserve(size_of::<Self>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = reservation.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(root) = project_source_checked(
            bytes,
            memory,
            checkpoint,
            &mut reservation,
            report_checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self { root, reservation }))
    }

    /// Reads an admitted root under the original source account and checkpoint.
    ///
    /// # Errors
    /// Original checkpoint, source, model, account or backend refusal.
    pub(crate) fn read_stored_checked(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        match Self::read_checked(reader, memory, checkpoint, |root, _| root)? {
            ControlFlow::Continue(Some(root)) => Ok(ControlFlow::Continue(root)),
            ControlFlow::Continue(None) => Err(DerivedError::MissingCatalog.into()),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    /// Verifies the stored root and retains only its counters and original row lengths.
    pub(crate) fn read_usage(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), AccountedCatalogRoot<'memory, 'resources, A>>, JournalError> {
        let project = |admitted: Self, row_bytes: u64| {
            let minimum =
                (DERIVED_CATALOG_KEY.len() + super::canonical::MINIMUM_VALUE_BYTES) as u64;
            let variable_bytes = row_bytes
                .checked_sub(minimum)
                .ok_or(DerivedError::NonCanonical)?;
            let Self {
                root:
                    CatalogRoot {
                        namespace_count,
                        cumulative_bytes,
                        ..
                    },
                mut reservation,
            } = admitted;
            let retained = size_of::<AccountedCatalogRoot<'_, '_, A>>() as u64;
            let retired = reservation.shrink(reservation.retained_bytes() - retained);
            debug_assert!(retired);
            Ok::<_, DerivedError>(AccountedCatalogRoot {
                namespace_count,
                cumulative_bytes,
                row_bytes,
                variable_bytes,
                _reservation: reservation,
            })
        };
        match Self::read_checked(reader, memory, &|| Ok(()), project)? {
            ControlFlow::Continue(Some(root)) => Ok(ControlFlow::Continue(root?)),
            ControlFlow::Continue(None) => Err(DerivedError::MissingCatalog.into()),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    /// Reprojects a literal root already verified on this same stable reader.
    ///
    /// An unsupported representation is left to the ordinary typed source reader.
    pub(in crate::derived::storage) fn replay_verified_literal(
        reader: &impl StoreRead,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Option<Self>>, JournalError> {
        debug_assert!(reader.has_stable_read_view());
        let frame_bytes = (super::literal_scratch_bytes()
            .max(size_of::<Result<VisitOutcome, StoreError>>())
            + size_of::<TableName<'_>>()
            + size_of::<&mut Option<CatalogRoot>>()) as u64;
        let result = memory.reserve(size_of::<Self>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = result.map_err(Into::<DerivedError>::into)?;
        let generation = super::super::generation::selected_generation(reader)?;
        let root = crate::derived::ScopedFamilyTable::with_name(
            generation,
            crate::schema::FamilyRole::Catalog,
            memory,
            &mut crate::derived::projection_entry,
            |table, _| {
                let source = memory.reserve(frame_bytes);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _source = source.map_err(Into::<DerivedError>::into)?;
                let mut root = None;
                let visited = reader.visit(table, DERIVED_CATALOG_KEY, &mut |key, bytes| {
                    if key == DERIVED_CATALOG_KEY {
                        root = super::canonical::parse(bytes);
                    }
                    ControlFlow::Break(())
                });
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                visited?;
                Ok(ControlFlow::Continue(root))
            },
        )?;
        Ok(root.map_continue(|root| root.map(|root| Self { root, reservation })))
    }

    /// Reads the admitted root and its physical row size when the catalogue is initialized.
    ///
    /// # Errors
    /// Original checkpoint, source, model, account or backend refusal.
    pub(in crate::derived::storage) fn read_optional_with_size(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Option<(Self, u64)>>, JournalError> {
        Self::read_checked(reader, memory, checkpoint, |root, bytes| (root, bytes))
    }

    fn read_checked<T>(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        receive: impl Fn(Self, u64) -> T,
    ) -> Result<ControlFlow<(), Option<T>>, JournalError> {
        type Prepared = Option<Result<ControlFlow<(), (CatalogRoot, u64)>, JournalError>>;

        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let handoff = memory.reserve(size_of::<Prepared>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _handoff = handoff.map_err(Into::<DerivedError>::into)?;
        // The completed root grant owns its registration across the backend visit.
        // The handoff covers the scalar delivery or the original typed failure.
        let mut prepared = None;
        let mut held = None;
        let visited = reader.visit(
            super::super::selected_tables(reader)?.catalog()?,
            DERIVED_CATALOG_KEY,
            &mut |key, bytes| {
                if prepared.is_some() {
                    return ControlFlow::Break(());
                }
                if key != DERIVED_CATALOG_KEY {
                    prepared = Some(
                        crate::derived::checked_checkpoint(&mut || checkpoint()).and_then(|flow| {
                            match flow {
                                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                                ControlFlow::Continue(()) => {
                                    Err(DerivedError::CatalogRootKeyMismatch.into())
                                }
                            }
                        }),
                    );
                    return ControlFlow::Break(());
                }
                let checked =
                    Self::read_source_checked_with(bytes, memory, checkpoint, &mut |source| {
                        prepared = Some(Err(source));
                    });
                if prepared.is_none() {
                    prepared = Some(checked.map(|flow| {
                        flow.map_continue(|reserved| {
                            let Self { root, reservation } = reserved;
                            held = Some(reservation);
                            (
                                root,
                                crate::derived::accounting::row_shape_bytes(key, bytes.len()),
                            )
                        })
                    }));
                }
                ControlFlow::Break(())
            },
        );
        match prepared {
            Some(Err(error)) => Err(error),
            Some(Ok(ControlFlow::Break(()))) => Ok(ControlFlow::Break(())),
            Some(Ok(ControlFlow::Continue((root, bytes)))) => {
                visited?;
                let reservation = held.ok_or(DerivedError::RetainedMemoryRegistrationMissing)?;
                let root = Self { root, reservation };
                Ok(ControlFlow::Continue(Some(receive(root, bytes))))
            }
            None => {
                visited?;
                Ok(ControlFlow::Continue(None))
            }
        }
    }

    /// Pre-admits the fixed result and projects its canonical source on the original account.
    ///
    /// # Errors
    /// Original fixed-result, transient-root, source or model refusal.
    pub(in crate::derived::storage) fn read_source(
        bytes: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, DerivedError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(root) = project_source(bytes, memory)? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self { root, reservation }))
    }

    /// Releases the backend guard with an admitted complete root or the exact original refusal.
    ///
    /// # Errors
    /// Original source/account/backend failure or a distinct missing catalogue.
    pub(crate) fn read_stored(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _handoff = memory
            .reserve(size_of::<Option<Result<ControlFlow<(), Self>, DerivedError>>>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let mut prepared = None;
        let visited = reader.visit(
            super::super::selected_tables(reader)?.catalog()?,
            DERIVED_CATALOG_KEY,
            &mut |_, bytes| {
                prepared = Some(Self::read_source(bytes, memory));
                ControlFlow::Break(())
            },
        );
        match prepared {
            Some(Err(error)) => Err(error.into()),
            Some(Ok(ControlFlow::Break(()))) => Ok(ControlFlow::Break(())),
            Some(Ok(ControlFlow::Continue(root))) => {
                visited?;
                Ok(ControlFlow::Continue(root))
            }
            None => {
                visited?;
                Err(DerivedError::MissingCatalog.into())
            }
        }
    }
}

#[cfg(test)]
mod tests;
