use precision_binary_model::VirtualAddress;
use precision_cpp::{VirtualMethodIndex, VirtualMethodSlot, VirtualTable, VirtualTableBoundary};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use crate::MSVC_X86_POINTER_BYTES;

/// Recover a bounded run of file-backed executable method pointers.
///
/// Discovery owners attach RTTI or object-store evidence to the returned candidate.
///
/// # Errors
///
/// A spent deadline or cumulative resource bound stops recovery.
pub fn recover_virtual_table(
    image: &LoadedImage,
    bytes: &[u8],
    address: VirtualAddress,
    boundary_at: impl Fn(VirtualAddress) -> Option<VirtualTableBoundary>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<VirtualTable>, PassStop> {
    let mut slot = address;
    let mut methods = Vec::new();
    let boundary = loop {
        budget.checkpoint()?;
        if let Some(boundary) = boundary_at(slot) {
            break boundary;
        }
        let Some(pointer) = image
            .mapped_bytes_at(bytes, slot)
            .and_then(<[u8]>::first_chunk::<MSVC_X86_POINTER_BYTES>)
            .map(|encoded| u32::from_le_bytes(*encoded))
        else {
            break VirtualTableBoundary::MappingEnd { slot };
        };
        let target = VirtualAddress::new(u64::from(pointer));
        if image.executable_bytes_at(bytes, target).is_none() {
            break VirtualTableBoundary::NonCodePointer { slot, target };
        }
        budget.charge::<VirtualMethodSlot>(0)?;
        methods.push(
            VirtualMethodSlot::builder()
                .index(VirtualMethodIndex::new(
                    u32::try_from(methods.len()).unwrap_or(u32::MAX),
                ))
                .slot(slot)
                .target(target)
                .build(),
        );
        slot = VirtualAddress::new(slot.get().saturating_add(MSVC_X86_POINTER_BYTES as u64));
    };
    if methods.is_empty() {
        return Ok(None);
    }
    budget.charge::<VirtualTable>(0)?;
    Ok(Some(
        VirtualTable::builder()
            .address(address)
            .methods(methods)
            .boundary(boundary)
            .build(),
    ))
}
