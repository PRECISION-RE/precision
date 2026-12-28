use bon::Builder;
use object::read::archive::{ArchiveFile, ArchiveKind};
use precision_binary_model::ByteCount;
use precision_pass_host::PassBudget;
use precision_reproducibility::FrozenInputIdentity;
use precision_resource_bounds::ResourceBound;

use super::{CoffArchiveMembers, framing::header_position};
use crate::CoffArchiveReadError;

/// Immutable common-layout archive with native interpretation and full physical framing.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffArchive<'data> {
    pub(super) bytes: &'data [u8],
    pub(super) native: ArchiveFile<'data>,
    pub(super) identity: FrozenInputIdentity,
    pub(super) ordinary_start: u64,
}

impl<'data> CoffArchive<'data> {
    /// Reach declarations for complete archive and member traversal.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        crate::admission::resource_declarations()
    }

    /// Read native archive framing and bind every original archive byte.
    ///
    /// # Errors
    /// Native format/directory refusal, unqualified layout or original pass refusal.
    pub fn parse(
        bytes: &'data [u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CoffArchiveReadError> {
        budget.checkpoint()?;
        budget.context().check_bound(
            ResourceBound::InputSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )?;
        let native = ArchiveFile::parse(bytes).map_err(CoffArchiveReadError::Archive)?;
        if !matches!(
            native.kind(),
            ArchiveKind::Unknown
                | ArchiveKind::Gnu
                | ArchiveKind::Gnu64
                | ArchiveKind::Bsd
                | ArchiveKind::Bsd64
                | ArchiveKind::Coff
        ) {
            return Err(CoffArchiveReadError::UnsupportedLayout {
                kind: native.kind(),
            });
        }
        let ordinary_start = match native.members().next() {
            Some(Ok(member)) => header_position(
                bytes,
                member
                    .header()
                    .ok_or(CoffArchiveReadError::UnsupportedLayout {
                        kind: native.kind(),
                    })?,
            )?,
            Some(Err(source)) => return Err(CoffArchiveReadError::FirstMember(source)),
            None => u64::try_from(bytes.len()).map_err(|_| CoffArchiveReadError::HeaderOrigin)?,
        };
        budget.charge::<Self>(0)?;
        let identity = FrozenInputIdentity::of_content(bytes);
        budget.checkpoint()?;
        Ok(Self::builder()
            .bytes(bytes)
            .native(native)
            .identity(identity)
            .ordinary_start(ordinary_start)
            .build())
    }

    /// Complete original content identity, separate from any member pathname.
    pub const fn identity(&self) -> FrozenInputIdentity {
        self.identity
    }

    /// Complete original file size.
    pub fn size(&self) -> ByteCount {
        ByteCount::new(u64::try_from(self.bytes.len()).unwrap_or(u64::MAX))
    }

    /// Actual maintained archive-format interpretation.
    pub fn format(&self) -> ArchiveKind {
        self.native.kind()
    }

    /// Every physical common-header member, including original linker/name metadata.
    pub fn members(&self) -> CoffArchiveMembers<'_, 'data> {
        CoffArchiveMembers::builder().archive(self).build()
    }
}
