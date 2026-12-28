use precision_binary_model::VirtualAddress;
use precision_msvc::MSVC_X86_POINTER_BYTES;

use super::ImageReader;

/// Every naturally aligned 32-bit word of the file-backed section bytes with its address, in section table order.
pub(crate) fn aligned_words<'a>(
    reader: &ImageReader<'a>,
) -> impl Iterator<Item = (VirtualAddress, u32)> + use<'a> {
    let (image, bytes) = (reader.image, reader.bytes);
    image.sections().iter().flat_map(move |section| {
        let encoded = image.section_bytes(bytes, section);
        let start = section.runtime_range().start().get();
        let alignment = (MSVC_X86_POINTER_BYTES as u64 - start % MSVC_X86_POINTER_BYTES as u64)
            % MSVC_X86_POINTER_BYTES as u64;
        encoded
            .get(usize::try_from(alignment).unwrap_or(usize::MAX)..)
            .unwrap_or_default()
            .as_chunks::<MSVC_X86_POINTER_BYTES>()
            .0
            .iter()
            .enumerate()
            .map(move |(index, word)| {
                let address = VirtualAddress::new(
                    start + alignment + index as u64 * MSVC_X86_POINTER_BYTES as u64,
                );
                (address, u32::from_le_bytes(*word))
            })
    })
}
