use super::constants::{
    MAGIC_MASK, VC6_HEADER_BYTES, VC6_MAGIC, VC7_HEADER_BYTES, VC7_MAGIC, VC8_MAGIC,
};
use crate::{
    MsvcMetadataError,
    reader::{ImageReader, RecordSource},
};
use dataview::DataView;
use pelite::pe32::image::FuncInfo;
use precision_binary_model::VirtualAddress;
use precision_cpp::ExceptionVersion;

pub(crate) fn recognizes(
    image: &precision_loader::LoadedImage,
    bytes: &[u8],
    address: VirtualAddress,
) -> bool {
    let reader = ImageReader::builder().image(image).bytes(bytes).build();
    reader
        .word(address)
        .is_ok_and(|magic| header_layout(magic).is_some())
}

/// Generation and header bytes of the `FuncInfo` whose magic word is `magic`, absent for a word that names none.
fn header_layout(magic: u32) -> Option<(ExceptionVersion, usize)> {
    match magic & MAGIC_MASK {
        VC6_MAGIC => Some((ExceptionVersion::Vc6, VC6_HEADER_BYTES)),
        VC7_MAGIC => Some((ExceptionVersion::Vc7, VC7_HEADER_BYTES)),
        VC8_MAGIC => Some((ExceptionVersion::Vc8, size_of::<FuncInfo>())),
        _ => None,
    }
}

/// Whether the words at `address` read as a `FuncInfo` of a generation that has an expected-type list.
///
/// Neither count is negative, and each counted map is named.
pub(super) fn reads_with_expected_types<S: RecordSource>(
    reader: &S,
    address: VirtualAddress,
) -> bool {
    let Ok((raw, version)) = read_header(reader, address) else {
        return false;
    };
    let counted = |count: i32, map: u32| count == 0 || (count > 0 && map != 0);
    version != ExceptionVersion::Vc6
        && counted(
            i32::from_le(raw.max_state),
            u32::from_le(raw.unwind_map.into_raw()),
        )
        && counted(
            u32::from_le(raw.try_blocks).cast_signed(),
            u32::from_le(raw.try_block_map.into_raw()),
        )
}

pub(super) fn read_header<S: RecordSource>(
    reader: &S,
    address: VirtualAddress,
) -> Result<(FuncInfo, ExceptionVersion), MsvcMetadataError> {
    let magic = reader.word(address)?;
    let (version, length) =
        header_layout(magic).ok_or(precision_msvc::MsvcExceptionError::Signature { magic })?;
    let encoded = reader.span(address, length)?;
    let mut padded = [0; size_of::<FuncInfo>()];
    if let Some(prefix) = padded.get_mut(..length) {
        prefix.copy_from_slice(encoded);
    }
    let raw =
        DataView::from(&padded)
            .try_read::<FuncInfo>(0)
            .ok_or(MsvcMetadataError::Unmapped {
                address,
                bytes: length,
            })?;
    Ok((raw, version))
}

#[cfg(test)]
mod tests {
    use super::read_header;
    use crate::reader::SliceSource;
    use precision_binary_model::VirtualAddress;
    use precision_cpp::ExceptionVersion;

    use super::super::constants::{VC6_MAGIC, VC7_MAGIC, VC8_MAGIC};
    use super::FuncInfo;

    const BASE: u64 = 0x0040_1000;

    /// A `FuncInfo` of the given magic whose words follow the layout in order, zero past the header.
    fn func_info(magic: u32, max_state: u32, unwind_map: u32, length: usize) -> Vec<u8> {
        let words = [magic, max_state, unwind_map, 0, 0, 0, 0, 0, 0];
        let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        bytes.resize(size_of::<FuncInfo>().max(length), 0);
        bytes.truncate(length);
        bytes
    }

    #[test]
    fn a_vc6_header_is_the_first_seven_words_and_no_later_field() {
        let bytes = func_info(VC6_MAGIC, 3, 0x2000, 28);
        let source = SliceSource::new(BASE, &bytes);

        let (raw, version) = read_header(&source, VirtualAddress::new(BASE)).unwrap();

        assert_eq!(version, ExceptionVersion::Vc6);
        assert_eq!(i32::from_le(raw.max_state), 3);
        assert_eq!(u32::from_le(raw.unwind_map.into_raw()), 0x2000);
        assert_eq!(u32::from_le(raw.es_type_list.into_raw()), 0);
    }

    #[test]
    fn a_vc7_header_adds_the_expected_type_list_word() {
        let mut bytes = func_info(VC7_MAGIC, 2, 0x3000, 32);
        bytes[28..32].copy_from_slice(&0x4000_u32.to_le_bytes());
        let source = SliceSource::new(BASE, &bytes);

        let (raw, version) = read_header(&source, VirtualAddress::new(BASE)).unwrap();

        assert_eq!(version, ExceptionVersion::Vc7);
        assert_eq!(u32::from_le(raw.es_type_list.into_raw()), 0x4000);
    }

    #[test]
    fn a_vc8_header_is_the_complete_funcinfo_structure() {
        let bytes = func_info(VC8_MAGIC, 5, 0x5000, size_of::<FuncInfo>());
        let source = SliceSource::new(BASE, &bytes);

        let (raw, version) = read_header(&source, VirtualAddress::new(BASE)).unwrap();

        assert_eq!(version, ExceptionVersion::Vc8);
        assert_eq!(i32::from_le(raw.max_state), 5);
    }

    #[test]
    fn an_unknown_signature_and_a_truncated_header_are_refused() {
        let unknown_bytes = func_info(0x1993_0519, 0, 0, 28);
        let unknown = SliceSource::new(BASE, &unknown_bytes);
        assert!(read_header(&unknown, VirtualAddress::new(BASE)).is_err());

        let truncated_bytes = func_info(VC6_MAGIC, 0, 0, 27);
        let truncated = SliceSource::new(BASE, &truncated_bytes);
        assert!(read_header(&truncated, VirtualAddress::new(BASE)).is_err());
    }
}
