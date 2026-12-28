use object::archive::Header;
use precision_binary_model::{ByteCount, FileOffset};

use crate::CoffArchiveReadError;

pub(super) fn header_position(bytes: &[u8], header: &Header) -> Result<u64, CoffArchiveReadError> {
    let offset = std::ptr::from_ref(header)
        .addr()
        .checked_sub(bytes.as_ptr().addr())
        .filter(|offset| {
            offset
                .checked_add(size_of::<Header>())
                .is_some_and(|end| end <= bytes.len())
        })
        .ok_or(CoffArchiveReadError::HeaderOrigin)?;
    u64::try_from(offset).map_err(|_| CoffArchiveReadError::HeaderOrigin)
}

pub(super) fn declared_size(
    header: &Header,
    offset: FileOffset,
) -> Result<u64, CoffArchiveReadError> {
    let digits = header.size.trim_ascii();
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(CoffArchiveReadError::SizeDigits { offset });
    }
    let text =
        std::str::from_utf8(digits).map_err(|_| CoffArchiveReadError::SizeDigits { offset })?;
    text.parse()
        .map_err(|source| CoffArchiveReadError::SizeNumber { offset, source })
}

pub(super) fn slice(
    bytes: &[u8],
    start: u64,
    size: u64,
    header_offset: FileOffset,
) -> Result<&[u8], CoffArchiveReadError> {
    let length = ByteCount::new(size);
    let end = start
        .checked_add(size)
        .ok_or(CoffArchiveReadError::SpanOverflow {
            offset: header_offset,
            size: length,
        })?;
    let range = usize::try_from(start)
        .ok()
        .zip(usize::try_from(end).ok())
        .and_then(|(start, end)| bytes.get(start..end));
    range.ok_or(CoffArchiveReadError::PayloadBacking {
        offset: header_offset,
        size: length,
    })
}
