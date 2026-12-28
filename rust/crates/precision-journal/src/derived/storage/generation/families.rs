//! The family directory: every family generation of the store with its physical state.

use std::ops::ControlFlow;

use precision_store::StoreRead;

use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::storage::traversal;
use crate::derived::{DerivedError, FamilyTables};
use crate::schema::{FamilyDescriptor, FamilyGeneration, FamilyState, LayoutDirectoryError};

/// Version byte a layout record of this build carries, named for the refusal of a descriptor key that spells no
/// generation.
const DESCRIPTOR_KEY_REFUSAL_VERSION: u8 = 1;
const DESCRIPTOR_PREFIX: &[u8; FamilyDescriptor::PREFIX.len()] =
    FamilyDescriptor::PREFIX.first_chunk().unwrap();

/// The descriptors of a store in generation order: the exact set of family generations that exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FamilyDirectory<Rows = Vec<FamilyDescriptor>> {
    descriptors: Rows,
}

impl FamilyDirectory {
    /// Reads the directory: every descriptor under the descriptor prefix, each decoded under the generation its key
    /// spells.
    ///
    /// # Errors
    ///
    /// [`JournalError::FamilyDescriptorRefused`] for a key that spells no generation and for a descriptor that does
    /// not validate; the store is not changed.
    pub(crate) fn read(reader: &(impl StoreRead + ?Sized)) -> Result<Self, JournalError> {
        let mut descriptors = Vec::new();
        let walked = Self::visit_descriptors(
            reader,
            &mut || Ok(ControlFlow::<std::convert::Infallible>::Continue(())),
            |descriptor| {
                descriptors.push(descriptor);
                Ok(ControlFlow::Continue(()))
            },
        )?;
        Ok(traversal::complete(
            walked.map_continue(|()| Self { descriptors }),
        ))
    }

    /// Validates the complete directory without retaining an index of descriptors.
    pub(crate) fn validate(
        reader: &(impl StoreRead + ?Sized),
    ) -> Result<ControlFlow<()>, JournalError> {
        Self::visit_descriptors(reader, &mut crate::derived::projection_entry, |_| {
            Ok(ControlFlow::Continue(()))
        })
    }

    /// Reads individual descriptors under the original checkpoint without copying their key or value.
    pub(super) fn visit_descriptors<Stopped>(
        reader: &(impl StoreRead + ?Sized),
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<Stopped>, JournalError>,
        mut visit: impl FnMut(FamilyDescriptor) -> Result<ControlFlow<Stopped>, JournalError>,
    ) -> Result<ControlFlow<Stopped>, JournalError> {
        traversal::visit_borrowed_prefix(reader, STATE_TABLE, DESCRIPTOR_PREFIX, |key, value| {
            let checked = checkpoint()?;
            if checked.is_break() {
                return Ok(checked);
            }
            let refused = |source| JournalError::FamilyDescriptorRefused { source };
            let generation = FamilyDescriptor::generation_of_key(key).ok_or_else(|| {
                refused(LayoutDirectoryError::Integrity {
                    version: DESCRIPTOR_KEY_REFUSAL_VERSION,
                })
            })?;
            visit(FamilyDescriptor::decode(value, generation).map_err(refused)?)
        })
    }
}

impl<Rows: AsRef<[FamilyDescriptor]>> FamilyDirectory<Rows> {
    pub(super) const fn from_rows(descriptors: Rows) -> Self {
        Self { descriptors }
    }

    /// The state of `generation`, `None` when the store holds no descriptor of it.
    pub(crate) fn state_of(&self, generation: FamilyGeneration) -> Option<FamilyState> {
        self.descriptors
            .as_ref()
            .iter()
            .find(|descriptor| descriptor.generation() == generation)
            .map(|descriptor| descriptor.state())
    }

    /// The newest generation of any state, `None` for an empty directory.
    pub(crate) fn newest(&self) -> Option<FamilyGeneration> {
        self.descriptors
            .as_ref()
            .iter()
            .map(|descriptor| descriptor.generation())
            .max()
    }

    /// The bytes every sealed family held when it was sealed: protected retention the catalogue total keeps counting.
    ///
    /// # Errors
    ///
    /// [`DerivedError::AccountingOverflow`] when the sum does not fit.
    pub(crate) fn sealed_bytes(&self) -> Result<u64, DerivedError> {
        self.sealed().try_fold(0_u64, |total, (_, bytes)| {
            total
                .checked_add(bytes)
                .ok_or(DerivedError::AccountingOverflow {
                    current: total,
                    additional: bytes,
                })
        })
    }

    /// The retained byte receipt of each sealed generation.
    pub(crate) fn sealed(&self) -> impl Iterator<Item = (FamilyGeneration, u64)> + '_ {
        self.descriptors
            .as_ref()
            .iter()
            .filter(|descriptor| descriptor.state() == FamilyState::Sealed)
            .map(|descriptor| (descriptor.generation(), descriptor.retained_bytes()))
    }

    /// Every physical family in generation order without another owned table list.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = FamilyTables> + '_ {
        self.generations().map(FamilyTables::of)
    }

    pub(crate) fn generations(&self) -> impl ExactSizeIterator<Item = FamilyGeneration> + '_ {
        self.generations_with_state()
            .map(|(generation, _)| generation)
    }

    /// Every physical family and its state in generation order.
    pub(crate) fn generations_with_state(
        &self,
    ) -> impl ExactSizeIterator<Item = (FamilyGeneration, FamilyState)> + '_ {
        self.descriptors
            .as_ref()
            .iter()
            .map(|descriptor| (descriptor.generation(), descriptor.state()))
    }

    /// The tables of every active family, in generation order.
    pub(crate) fn active(&self) -> Vec<FamilyTables> {
        self.active_generations().map(FamilyTables::of).collect()
    }

    pub(crate) fn active_generations(&self) -> impl Iterator<Item = FamilyGeneration> + '_ {
        self.generations_in(FamilyState::Active)
    }

    pub(crate) fn generations_in(
        &self,
        state: FamilyState,
    ) -> impl Iterator<Item = FamilyGeneration> + '_ {
        self.descriptors
            .as_ref()
            .iter()
            .filter(move |descriptor| descriptor.state() == state)
            .map(|descriptor| descriptor.generation())
    }
}
