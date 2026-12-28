use bon::Builder;
use object::read::{ReadRef, archive::ArchiveOffset};
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;
use precision_reproducibility::FrozenInputIdentity;

use super::coff_archive_payload::CoffArchivePayload;
use super::constants::ARCHIVE_ALIGNMENT;
use super::{CoffArchive, CoffArchiveBacking, CoffArchiveMember, CoffArchiveMemberKind, framing};
use crate::CoffArchiveReadError;

/// Original physical-member cursor with no path resolution or extraction.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffArchiveMembers<'archive, 'data> {
    archive: &'archive CoffArchive<'data>,
    #[builder(default = object::archive::MAGIC.len() as u64)]
    offset: u64,
    #[builder(default)]
    ordinal: u64,
}

impl<'data> CoffArchiveMembers<'_, 'data> {
    /// Read every complete physical member before advancing its original position.
    ///
    /// # Errors
    /// Original header/payload/padding refusal, native member failure or pass refusal.
    pub fn next_member(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffArchiveMember<'data>>, CoffArchiveReadError> {
        budget.checkpoint()?;
        if self.offset == self.archive.size().get() {
            return Ok(None);
        }
        let offset = FileOffset::new(self.offset);
        let header = self
            .archive
            .bytes
            .read_at::<object::archive::Header>(self.offset)
            .map_err(|()| CoffArchiveReadError::HeaderBacking { offset })?;
        if header.terminator != object::archive::TERMINATOR {
            return Err(CoffArchiveReadError::HeaderTerminator {
                offset,
                actual: header.terminator,
            });
        }
        let declared = framing::declared_size(header, offset)?;
        let header_end = self
            .offset
            .checked_add(size_of::<object::archive::Header>() as u64)
            .ok_or(CoffArchiveReadError::SpanOverflow {
                offset,
                size: ByteCount::new(declared),
            })?;
        let payload = read_payload(self.archive, header_end, declared, offset)?;
        budget.charge::<CoffArchiveMember<'data>>(0)?;
        budget.checkpoint()?;
        let end = header_end.checked_add(payload.physical_size).ok_or(
            CoffArchiveReadError::SpanOverflow {
                offset,
                size: ByteCount::new(declared),
            },
        )?;
        let padding = payload.physical_size % ARCHIVE_ALIGNMENT;
        if padding != 0 {
            framing::slice(self.archive.bytes, end, padding, offset)
                .map_err(|_| CoffArchiveReadError::MissingPadding { offset })?;
        }
        let next = end
            .checked_add(padding)
            .ok_or(CoffArchiveReadError::SpanOverflow {
                offset,
                size: ByteCount::new(declared),
            })?;
        let member = CoffArchiveMember::builder()
            .archive_identity(self.archive.identity)
            .ordinal(self.ordinal)
            .header_offset(offset)
            .header(header)
            .maybe_name(payload.name)
            .declared_size(ByteCount::new(declared))
            .kind(payload.kind)
            .backing(payload.backing)
            .build();
        self.ordinal =
            self.ordinal
                .checked_add(1)
                .ok_or(CoffArchiveReadError::OrdinalOverflow {
                    ordinal: self.ordinal,
                })?;
        self.offset = next;
        Ok(Some(member))
    }
}

fn read_payload<'data>(
    archive: &CoffArchive<'data>,
    header_end: u64,
    declared: u64,
    offset: FileOffset,
) -> Result<CoffArchivePayload<'data>, CoffArchiveReadError> {
    Ok(if offset.get() < archive.ordinary_start {
        let bytes = framing::slice(archive.bytes, header_end, declared, offset)?;
        CoffArchivePayload::builder()
            .kind(CoffArchiveMemberKind::Metadata)
            .backing(CoffArchiveBacking::Backed {
                offset: FileOffset::new(header_end),
                bytes,
                identity: FrozenInputIdentity::of_content(bytes),
            })
            .physical_size(declared)
            .build()
    } else {
        let member = archive
            .native
            .member(ArchiveOffset(offset.get()))
            .map_err(|source| CoffArchiveReadError::Member { offset, source })?;
        if member.is_thin() {
            let embedded =
                declared
                    .checked_sub(member.size())
                    .ok_or(CoffArchiveReadError::SpanOverflow {
                        offset,
                        size: ByteCount::new(declared),
                    })?;
            CoffArchivePayload::builder()
                .kind(CoffArchiveMemberKind::Member)
                .name(member.name())
                .backing(CoffArchiveBacking::Missing {
                    size: ByteCount::new(member.size()),
                })
                .physical_size(embedded)
                .build()
        } else {
            let (data_offset, size) = member.file_range();
            let bytes = framing::slice(archive.bytes, data_offset, size, offset)?;
            CoffArchivePayload::builder()
                .kind(CoffArchiveMemberKind::Member)
                .name(member.name())
                .backing(CoffArchiveBacking::Backed {
                    offset: FileOffset::new(data_offset),
                    bytes,
                    identity: FrozenInputIdentity::of_content(bytes),
                })
                .physical_size(declared)
                .build()
        }
    })
}
