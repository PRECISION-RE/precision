use pelite::pe32::image::TypeDescriptor;
use precision_binary_model::VirtualAddress;
use precision_cpp::{CppTypeName, MAX_CPP_TYPE_NAME_BYTES};
use precision_pass_host::PassBudget;

use crate::{
    MsvcMetadataError, MsvcRecoveryError,
    reader::{ImageReader, RecordSource},
};

pub(crate) fn has_class_name(reader: &ImageReader<'_>, address: VirtualAddress) -> bool {
    name_bytes(reader, address)
        .is_some_and(|bytes| bytes.starts_with(b".?AV") || bytes.starts_with(b".?AU"))
}

/// Whether a type descriptor at `address` carries a decorated name, of a class or of any other type.
fn has_decorated_name(reader: &ImageReader<'_>, address: VirtualAddress) -> bool {
    name_bytes(reader, address).is_some_and(|bytes| bytes.starts_with(b"."))
}

/// Whether a type descriptor at `address` carries the decorated name of a type: a dot, then a type code.
pub(crate) fn has_type_code_name(reader: &ImageReader<'_>, address: VirtualAddress) -> bool {
    matches!(
        name_bytes(reader, address),
        Some([b'.', b'?' | b'_' | b'$' | b'A'..=b'Z', ..])
    )
}

fn name_bytes<'a>(reader: &'a ImageReader<'_>, address: VirtualAddress) -> Option<&'a [u8]> {
    let offset = address
        .get()
        .checked_add(size_of::<TypeDescriptor>() as u64)?;
    reader
        .image
        .mapped_bytes_at(reader.bytes, VirtualAddress::new(offset))
}

pub(crate) fn recover_name(
    reader: &ImageReader<'_>,
    address: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<CppTypeName, MsvcRecoveryError> {
    let _: TypeDescriptor = reader.read(address)?;
    if !has_decorated_name(reader, address) {
        return Err(MsvcMetadataError::TypeDecoration { address }.into());
    }
    let bytes = name_bytes(reader, address).ok_or(MsvcMetadataError::Unmapped {
        address,
        bytes: size_of::<TypeDescriptor>(),
    })?;
    let maximum = bytes.len().min(MAX_CPP_TYPE_NAME_BYTES.saturating_add(1));
    let length = bytes
        .iter()
        .take(maximum)
        .position(|byte| *byte == 0)
        .ok_or(MsvcMetadataError::UnterminatedName { address, maximum })?;
    budget.charge::<CppTypeName>(length)?;
    let name = String::from_utf8(bytes.get(..length).unwrap_or_default().to_vec())
        .map_err(|source| MsvcMetadataError::NameEncoding { address, source })?;
    CppTypeName::new(name).map_err(|source| MsvcMetadataError::NameValue { address, source }.into())
}

pub(crate) fn recover_class_name(
    reader: &ImageReader<'_>,
    address: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<CppTypeName, MsvcRecoveryError> {
    if !has_class_name(reader, address) {
        return Err(MsvcMetadataError::TypeDecoration { address }.into());
    }
    recover_name(reader, address, budget)
}
