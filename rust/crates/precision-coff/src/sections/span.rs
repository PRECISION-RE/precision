use precision_binary_model::{ByteCount, FileOffset, StageAddress, StageRange};

use super::{CoffSection, CoffSectionBacking, CoffSectionRangeError, CoffSectionSpan};
use crate::CoffSectionOffset;

impl<'data> CoffSection<'data> {
    /// The file-image range and the original bytes of `length` bytes at the section-relative `offset`.
    ///
    /// # Errors
    /// An unbacked section or a span past the original backing.
    /// Also a file position that overflows, or a range the address space cannot represent.
    pub fn span(
        &self,
        offset: CoffSectionOffset,
        length: ByteCount,
    ) -> Result<CoffSectionSpan<'data>, CoffSectionRangeError> {
        let CoffSectionBacking::Backed {
            bytes,
            offset: origin,
        } = self.backing
        else {
            return Err(CoffSectionRangeError::Unbacked {
                section: self.index,
            });
        };
        if length.get() == 0 {
            return Err(CoffSectionRangeError::Empty {
                section: self.index,
                offset,
            });
        }
        let backed = ByteCount::new(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let outside = || CoffSectionRangeError::OutsideBacking {
            section: self.index,
            offset,
            length,
            backed,
        };
        let span_bytes = usize::try_from(offset.get())
            .ok()
            .zip(usize::try_from(length.get()).ok())
            .and_then(|(from, count)| bytes.get(from..from.checked_add(count)?))
            .ok_or_else(outside)?;
        let file_start = origin.get().checked_add(u64::from(offset.get())).ok_or(
            CoffSectionRangeError::FilePosition {
                section: self.index,
                origin,
                offset,
            },
        )?;
        let range = StageRange::new(
            StageAddress::FileImage(FileOffset::new(file_start)),
            length.get(),
        )
        .map_err(|source| CoffSectionRangeError::NotRepresentable {
            section: self.index,
            offset,
            length,
            source,
        })?;
        Ok(CoffSectionSpan {
            range,
            bytes: span_bytes,
        })
    }
}
