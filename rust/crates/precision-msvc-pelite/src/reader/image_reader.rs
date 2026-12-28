use bon::Builder;
use dataview::{DataView, Pod};
use precision_binary_model::VirtualAddress;
use precision_loader::LoadedImage;

use super::RecordSource;
use crate::MsvcMetadataError;

/// Unaligned reads confined to one file-backed section span.
#[derive(Debug, Builder)]
pub(crate) struct ImageReader<'a> {
    pub(crate) image: &'a LoadedImage,
    pub(crate) bytes: &'a [u8],
}

impl ImageReader<'_> {
    fn read_at<T: Pod>(&self, address: VirtualAddress) -> Result<T, MsvcMetadataError> {
        self.image
            .mapped_bytes_at(self.bytes, address)
            .and_then(|bytes| DataView::from(bytes).try_read(0))
            .ok_or(MsvcMetadataError::Unmapped {
                address,
                bytes: size_of::<T>(),
            })
    }

    fn span_at(&self, address: VirtualAddress, length: usize) -> Result<&[u8], MsvcMetadataError> {
        self.image
            .mapped_bytes_at(self.bytes, address)
            .and_then(|bytes| bytes.get(..length))
            .ok_or(MsvcMetadataError::Unmapped {
                address,
                bytes: length,
            })
    }
}

impl RecordSource for ImageReader<'_> {
    fn read<T: Pod>(&self, address: VirtualAddress) -> Result<T, MsvcMetadataError> {
        self.read_at(address)
    }

    fn span(&self, address: VirtualAddress, length: usize) -> Result<&[u8], MsvcMetadataError> {
        self.span_at(address, length)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "bounded synthetic reader assertions"
)]
mod tests {
    use super::*;
    use crate::reader::RecordSource;
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn unaligned_little_endian_words_and_exact_spans_exclude_zero_fill() {
        let mut bytes = precision_fixtures::msvc_rtti_image();
        bytes[0x701..0x705].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        let reader = ImageReader::builder().image(&image).bytes(&bytes).build();
        assert_eq!(
            reader.word(VirtualAddress::new(0x0040_2301)).unwrap(),
            0x7856_3412
        );
        assert_eq!(
            reader
                .span(VirtualAddress::new(0x0040_23ff), 1)
                .unwrap()
                .len(),
            1
        );
        assert!(matches!(
            reader.span(VirtualAddress::new(0x0040_23ff), 2),
            Err(MsvcMetadataError::Unmapped { bytes: 2, .. })
        ));
        assert!(reader.word(VirtualAddress::new(0x0040_2400)).is_err());
    }
}
