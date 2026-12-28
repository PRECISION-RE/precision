//! Truncated and mutated images: the loader answers with an image or a typed error, and never panics.

use precision_loader::{LoadError, Loader};
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::ResourceBounds;
use proptest::prelude::*;

use crate::support::{SampleOptions, sample_image};

/// Bytes of the sample image in which the headers and the directory entries lie.
const HEADER_BYTES: usize = 0x200;

fn load(bytes: &[u8]) -> Result<precision_loader::LoadedImage, LoadError> {
    ObjectLoader.load(bytes, &ResourceBounds::default())
}

proptest! {
    #[test]
    fn a_truncated_image_is_refused_with_a_typed_error(cut in 0_usize..=4096) {
        let bytes = sample_image(SampleOptions::default());
        let cut = cut.min(bytes.len());

        let outcome = load(&bytes[..cut]);

        if cut < bytes.len() {
            prop_assert!(outcome.is_err(), "a prefix of {cut} bytes loaded");
        } else {
            prop_assert!(outcome.is_ok());
        }
    }

    #[test]
    fn a_mutated_image_loads_or_is_refused_with_a_typed_error(
        mutations in prop::collection::vec((0_usize..4096, any::<u8>()), 1..12)
    ) {
        let mut bytes = sample_image(SampleOptions::default());
        for (position, value) in mutations {
            let index = position % bytes.len();
            if let Some(byte) = bytes.get_mut(index) {
                *byte = value;
            }
        }

        match load(&bytes) {
            Ok(image) => prop_assert!(u16::try_from(image.sections().len()).is_ok()),
            Err(error) => prop_assert!(!error.to_string().is_empty()),
        }
    }

    #[test]
    fn a_header_whose_fields_are_mutated_loads_or_is_refused_with_a_typed_error(
        mutations in prop::collection::vec((0_usize..HEADER_BYTES, any::<u8>()), 1..6)
    ) {
        let mut bytes = sample_image(SampleOptions::default());
        for (position, value) in mutations {
            if let Some(byte) = bytes.get_mut(position) {
                *byte = value;
            }
        }

        match load(&bytes) {
            Ok(_) => {}
            Err(error) => prop_assert!(!error.to_string().is_empty()),
        }
    }

    #[test]
    fn arbitrary_bytes_are_never_an_image_and_never_a_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..2048)
    ) {
        prop_assert!(load(&bytes).is_err());
    }
}
