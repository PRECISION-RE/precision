use precision_binary_model::{FileOffset, VirtualAddress};
use precision_loader::LoadedImage;

#[derive(Debug, bon::Builder)]
pub(crate) struct ReferenceSource<'a> {
    pub image: &'a LoadedImage,
    pub address: VirtualAddress,
    pub source: FileOffset,
    pub bytes: &'a [u8],
}
