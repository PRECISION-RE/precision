use pelite::pe32::image::{
    RTTIBaseClassDescriptor, RTTIClassHierarchyDescriptor, RTTICompleteObjectLocator,
};
use precision_binary_model::VirtualAddress;
use precision_cpp::{MemberDisplacement, RttiBase, RttiClass};
use precision_msvc::MSVC_X86_POINTER_BYTES;
use precision_pass_host::PassBudget;

use super::constants::{BASE_HAS_HIERARCHY, ROOT_INDEX};
use crate::reader::{ImageReader, RecordSource};
use crate::{MsvcMetadataError, MsvcRecoveryError};

pub(super) fn recover_hierarchy(
    reader: &ImageReader<'_>,
    locator: &RTTICompleteObjectLocator,
    budget: &mut PassBudget<'_>,
) -> Result<RttiClass, MsvcRecoveryError> {
    if u32::from_le(locator.signature) != 0 {
        return Err(MsvcMetadataError::LocatorSignature {
            signature: u32::from_le(locator.signature),
        }
        .into());
    }
    let type_descriptor =
        VirtualAddress::new(u64::from(u32::from_le(locator.type_descriptor.into_raw())));
    let hierarchy =
        VirtualAddress::new(u64::from(u32::from_le(locator.class_descriptor.into_raw())));
    let header: RTTIClassHierarchyDescriptor = reader.read(hierarchy)?;
    if u32::from_le(header.signature) != 0 {
        return Err(MsvcMetadataError::HierarchySignature {
            signature: u32::from_le(header.signature),
        }
        .into());
    }
    let count = u32::from_le(header.num_base_classes);
    if count == 0 {
        return Err(MsvcMetadataError::EmptyHierarchy.into());
    }
    let array = VirtualAddress::new(u64::from(u32::from_le(header.base_class_array.into_raw())));
    let pointers = reader.array_bytes::<u32>(array, count, budget)?;
    let mut bases = Vec::new();
    let mut ends = Vec::new();
    for (index, encoded) in pointers
        .as_chunks::<MSVC_X86_POINTER_BYTES>()
        .0
        .iter()
        .enumerate()
    {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let descriptor = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
        let raw: RTTIBaseClassDescriptor = reader.read(descriptor)?;
        let base_type =
            VirtualAddress::new(u64::from(u32::from_le(raw.type_descriptor.into_raw())));
        let contained = u32::from_le(raw.num_contained_bases);
        let end = u64::from(index) + u64::from(contained) + 1;
        while ends.last().is_some_and(|end| u64::from(index) >= *end) {
            ends.pop();
        }
        let parent_end = ends.last().copied().unwrap_or(u64::from(count));
        if end > parent_end || (index == ROOT_INDEX && end != u64::from(count)) {
            return Err(MsvcMetadataError::HierarchyRange {
                index,
                end,
                parent_end,
            }
            .into());
        }
        if index == ROOT_INDEX && base_type != type_descriptor {
            return Err(MsvcMetadataError::RootMismatch {
                expected: type_descriptor,
                actual: base_type,
            }
            .into());
        }
        budget.charge::<u64>(0)?;
        ends.push(end);
        let decorated_name = crate::reader::recover_class_name(reader, base_type, budget)?;
        let attributes = u32::from_le(raw.attributes);
        let class_hierarchy = base_hierarchy(reader, descriptor, attributes)?;
        budget.charge::<RttiBase>(0)?;
        bases.push(
            RttiBase::builder()
                .descriptor(descriptor)
                .type_descriptor(base_type)
                .decorated_name(decorated_name)
                .contained_bases(contained)
                .displacement(
                    MemberDisplacement::builder()
                        .member_offset(i32::from_le(raw.pmd.mdisp))
                        .vbtable_pointer_offset(i32::from_le(raw.pmd.pdisp))
                        .vbtable_entry_offset(i32::from_le(raw.pmd.vdisp))
                        .build(),
                )
                .attributes(attributes)
                .maybe_class_hierarchy(class_hierarchy)
                .build(),
        );
    }
    let decorated_name = crate::reader::recover_class_name(reader, type_descriptor, budget)?;
    budget.charge::<RttiClass>(0)?;
    Ok(RttiClass::builder()
        .type_descriptor(type_descriptor)
        .decorated_name(decorated_name)
        .hierarchy(hierarchy)
        .attributes(u32::from_le(header.attributes))
        .bases(bases)
        .build())
}

fn base_hierarchy(
    reader: &ImageReader<'_>,
    descriptor: VirtualAddress,
    attributes: u32,
) -> Result<Option<VirtualAddress>, MsvcMetadataError> {
    if attributes & BASE_HAS_HIERARCHY == 0 {
        return Ok(None);
    }
    let field = VirtualAddress::new(
        descriptor
            .get()
            .saturating_add(size_of::<RTTIBaseClassDescriptor>() as u64),
    );
    let pointer = reader.word(field)?;
    if pointer == 0 {
        return Err(MsvcMetadataError::MissingBaseHierarchy {
            address: descriptor,
        });
    }
    let address = VirtualAddress::new(u64::from(pointer));
    let _: RTTIClassHierarchyDescriptor = reader.read(address)?;
    Ok(Some(address))
}
