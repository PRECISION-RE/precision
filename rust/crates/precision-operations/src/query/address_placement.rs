use precision_binary_model::{StageAddress, VirtualAddress};
use precision_loader::LoadedImage;

/// Where an address stands in an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressPlacement {
    /// No part of the image holds the address.
    OutsideImage,
    /// The runtime image holds the address and the file holds no byte of it.
    WithoutFileBytes,
    /// The address has a byte in the file.
    FileBacked,
}

impl AddressPlacement {
    /// The runtime address `address` names in `image` and where it stands.
    ///
    /// A runtime address keeps its value wherever it stands.
    /// A file offset the loader maps nowhere names no runtime address and is outside the runtime image.
    #[must_use]
    pub fn locate(image: &LoadedImage, address: StageAddress) -> (Option<VirtualAddress>, Self) {
        match address {
            StageAddress::FileImage(offset) => {
                match image.mapping().file_offset_to_runtime_address(offset) {
                    Ok(runtime) => (Some(runtime), Self::FileBacked),
                    Err(_) => (None, Self::OutsideImage),
                }
            }
            StageAddress::RuntimeImage(runtime) => {
                let placement = if image
                    .mapping()
                    .runtime_address_to_file_offset(runtime)
                    .is_ok()
                {
                    Self::FileBacked
                } else if image
                    .sections()
                    .iter()
                    .any(|section| section.runtime_range().contains(runtime))
                {
                    Self::WithoutFileBytes
                } else {
                    Self::OutsideImage
                };
                (Some(runtime), placement)
            }
        }
    }

    /// The file form of the runtime address `address`, or the address itself when the file holds no byte of it.
    pub(super) fn file_stage(image: &LoadedImage, address: StageAddress) -> StageAddress {
        match address {
            StageAddress::RuntimeImage(runtime) => image
                .mapping()
                .runtime_address_to_file_offset(runtime)
                .map_or(address, StageAddress::FileImage),
            StageAddress::FileImage(_) => address,
        }
    }

    /// The runtime form of `address`, or the address itself when the image maps it nowhere.
    pub(super) fn runtime_stage(image: &LoadedImage, address: StageAddress) -> StageAddress {
        match Self::locate(image, address).0 {
            Some(runtime) => StageAddress::RuntimeImage(runtime),
            None => address,
        }
    }
}
