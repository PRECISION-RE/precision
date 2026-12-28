use crate::coff_object::TEXT_CHARACTERISTICS;

/// Address the small image prefers to be loaded at.
const IMAGE_BASE: u32 = 0x0040_0000;

/// Relative address of the code section of the small image.
const TEXT_RVA: u32 = 0x1000;

/// Offset of the NT headers in the file.
const NT_HEADERS: usize = 0x80;

/// Size of the optional header of a PE32 image: 96 bytes of fields and 16 data directories of 8 bytes.
const OPTIONAL_SIZE: u16 = 224;

/// Size of the headers once padded to the file alignment.
const HEADERS_SIZE: usize = 0x200;

/// Bytes the code section holds in the file: its code padded with zeros to the file alignment.
pub const SMALL_IMAGE_RAW_SECTION_BYTES: u64 = 0x200;

/// Offset in the file of the first byte of the code section of the small image.
pub const SMALL_IMAGE_CODE_FILE_OFFSET: usize = HEADERS_SIZE;

/// The code of the small image: `push ebp`, `mov ebp, esp`, `pop ebp`, `ret`.
pub const SMALL_IMAGE_CODE: [u8; 5] = [0x55, 0x8B, 0xEC, 0x5D, 0xC3];

/// The virtual address of the first byte of the code of the small image.
pub const SMALL_IMAGE_TEXT_ADDRESS: u64 = 0x0040_1000;

/// A PE32 image of one code section holding [`SMALL_IMAGE_CODE`] at [`SMALL_IMAGE_TEXT_ADDRESS`].
#[must_use]
pub fn small_image() -> Vec<u8> {
    small_image_with_code(&SMALL_IMAGE_CODE)
}

/// A PE32 image with a file-aligned code section for the loader and decoder benchmarks.
#[must_use]
pub fn repeated_code_image() -> Vec<u8> {
    const REPETITIONS: usize = 1 << 19;
    small_image_with_code(&SMALL_IMAGE_CODE.repeat(REPETITIONS))
}

/// The image of [`small_image`] with `code` in place of its code: the section grows to the file and the section
/// alignments that hold `code`, and the code starts at [`SMALL_IMAGE_TEXT_ADDRESS`] all the same.
#[must_use]
pub fn small_image_with_code(code: &[u8]) -> Vec<u8> {
    const FILE_ALIGNMENT: usize = 0x200;
    const SECTION_ALIGNMENT: usize = 0x1000;
    let raw = code.len().div_ceil(FILE_ALIGNMENT).max(1) * FILE_ALIGNMENT;
    let virtual_span = code.len().div_ceil(SECTION_ALIGNMENT).max(1) * SECTION_ALIGNMENT;
    let image_size = u32::try_from(TEXT_RVA as usize + virtual_span).unwrap();
    let mut file = vec![0_u8; HEADERS_SIZE + raw];
    let mut put = |offset: usize, bytes: &[u8]| {
        file[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    put(0, b"MZ");
    put(0x3c, &u32::try_from(NT_HEADERS).unwrap().to_le_bytes());
    put(NT_HEADERS, b"PE\0\0");
    let header = NT_HEADERS + 4;
    put(header, &object::pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    put(header + 2, &1_u16.to_le_bytes());
    put(header + 16, &OPTIONAL_SIZE.to_le_bytes());
    put(header + 18, &0x0102_u16.to_le_bytes());
    let optional = header + 20;
    put(optional, &0x010b_u16.to_le_bytes());
    put(optional + 16, &TEXT_RVA.to_le_bytes());
    put(optional + 28, &IMAGE_BASE.to_le_bytes());
    put(optional + 32, &0x1000_u32.to_le_bytes());
    put(optional + 36, &0x200_u32.to_le_bytes());
    put(optional + 56, &image_size.to_le_bytes());
    put(
        optional + 60,
        &u32::try_from(HEADERS_SIZE).unwrap().to_le_bytes(),
    );
    put(optional + 68, &3_u16.to_le_bytes());
    put(optional + 92, &16_u32.to_le_bytes());
    let table = optional + usize::from(OPTIONAL_SIZE);
    put(table, b".text\0\0\0");
    put(table + 8, &u32::try_from(code.len()).unwrap().to_le_bytes());
    put(table + 12, &TEXT_RVA.to_le_bytes());
    put(table + 16, &u32::try_from(raw).unwrap().to_le_bytes());
    put(
        table + 20,
        &u32::try_from(HEADERS_SIZE).unwrap().to_le_bytes(),
    );
    put(table + 36, &TEXT_CHARACTERISTICS.to_le_bytes());
    put(HEADERS_SIZE, code);
    file
}

#[cfg(test)]
mod tests {
    use super::{HEADERS_SIZE, SMALL_IMAGE_CODE, small_image, small_image_with_code};
    use super::{IMAGE_BASE, SMALL_IMAGE_TEXT_ADDRESS, TEXT_RVA};

    #[test]
    fn benchmark_image_fills_whole_file_blocks_with_complete_code_sequences() {
        let image = super::repeated_code_image();
        let code = &image[HEADERS_SIZE..];

        assert!(code.len() > SMALL_IMAGE_CODE.len());
        assert!(
            u64::try_from(code.len())
                .unwrap()
                .is_multiple_of(super::SMALL_IMAGE_RAW_SECTION_BYTES)
        );
        assert!(
            code.chunks(SMALL_IMAGE_CODE.len())
                .all(|part| part == SMALL_IMAGE_CODE)
        );
    }

    #[test]
    fn the_small_image_is_the_image_of_its_own_code() {
        assert_eq!(small_image(), small_image_with_code(&SMALL_IMAGE_CODE));
    }

    #[test]
    fn a_longer_code_grows_the_file_and_keeps_its_place() {
        let code = vec![0x90; 5_000];

        let image = small_image_with_code(&code);

        assert_eq!(
            &image[HEADERS_SIZE..HEADERS_SIZE + code.len()],
            code.as_slice()
        );
        assert_eq!(
            image.len(),
            HEADERS_SIZE + 5_120,
            "the raw section is the code padded to the file alignment"
        );
    }

    #[test]
    fn the_address_of_the_code_is_the_base_of_the_image_plus_the_relative_address_of_the_section() {
        assert_eq!(
            SMALL_IMAGE_TEXT_ADDRESS,
            u64::from(IMAGE_BASE) + u64::from(TEXT_RVA)
        );
    }
}
