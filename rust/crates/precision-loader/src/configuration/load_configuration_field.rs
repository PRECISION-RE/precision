use std::fmt;

use super::constants::LAYOUT;

/// A field of the 32-bit load configuration directory, named after the Windows SDK structure.
///
/// The first field of the directory, its size, is not listed: it tells which of the others the image holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoadConfigurationField {
    /// Date and time the image was built.
    TimeDateStamp,
    /// Major version of the directory.
    MajorVersion,
    /// Minor version of the directory.
    MinorVersion,
    /// Process heap flags to clear.
    GlobalFlagsClear,
    /// Process heap flags to set.
    GlobalFlagsSet,
    /// Default time-out of a critical section.
    CriticalSectionDefaultTimeout,
    /// Smallest free block the heap releases to the system.
    DeCommitFreeBlockThreshold,
    /// Total free size above which the heap releases memory to the system.
    DeCommitTotalFreeThreshold,
    /// Address of the table of lock prefixes.
    LockPrefixTable,
    /// Largest allocation the heap makes.
    MaximumAllocationSize,
    /// Largest block the heap serves from virtual memory.
    VirtualMemoryThreshold,
    /// Flags of the process heap.
    ProcessHeapFlags,
    /// Processor affinity mask of the process.
    ProcessAffinityMask,
    /// Service pack version.
    CsdVersion,
    /// Default flags for the libraries the image loads.
    DependentLoadFlags,
    /// Address of the edit list.
    EditList,
    /// Address of the security cookie.
    SecurityCookie,
    /// Address of the table of safe exception handlers.
    SeHandlerTable,
    /// Number of safe exception handlers.
    SeHandlerCount,
    /// Address of the control flow guard check function pointer.
    GuardCfCheckFunctionPointer,
    /// Address of the control flow guard dispatch function pointer.
    GuardCfDispatchFunctionPointer,
    /// Address of the table of control flow guard targets.
    GuardCfFunctionTable,
    /// Number of control flow guard targets.
    GuardCfFunctionCount,
    /// Flags of the control flow guard.
    GuardFlags,
    /// Flags of the code integrity information.
    CodeIntegrityFlags,
    /// Catalog index of the code integrity information.
    CodeIntegrityCatalog,
    /// Catalog offset of the code integrity information.
    CodeIntegrityCatalogOffset,
    /// Address of the table of address-taken import address entries.
    GuardAddressTakenIatEntryTable,
    /// Number of address-taken import address entries.
    GuardAddressTakenIatEntryCount,
    /// Address of the table of long jump targets.
    GuardLongJumpTargetTable,
    /// Number of long jump targets.
    GuardLongJumpTargetCount,
    /// Address of the dynamic value relocation table.
    DynamicValueRelocTable,
    /// Address of the metadata of an image compiled for hybrid processors.
    ChpeMetadataPointer,
    /// Address of the return flow guard failure routine.
    GuardRfFailureRoutine,
    /// Address of the pointer to the return flow guard failure routine.
    GuardRfFailureRoutineFunctionPointer,
    /// Offset of the dynamic value relocation table in its section.
    DynamicValueRelocTableOffset,
    /// Section holding the dynamic value relocation table.
    DynamicValueRelocTableSection,
    /// Address of the pointer to the return flow guard stack verification function.
    GuardRfVerifyStackPointerFunctionPointer,
    /// Offset of the hot patch table.
    HotPatchTableOffset,
    /// Address of the enclave configuration.
    EnclaveConfigurationPointer,
    /// Address of the volatile metadata.
    VolatileMetadataPointer,
}

impl LoadConfigurationField {
    /// Every field, in the order of the directory.
    pub fn in_directory_order() -> impl Iterator<Item = Self> {
        LAYOUT.iter().map(|layout| layout.field)
    }

    /// Offset of the field from the start of the directory, in bytes.
    #[must_use]
    pub fn offset(self) -> u32 {
        LAYOUT
            .iter()
            .find(|layout| layout.field == self)
            .map_or(0, |layout| layout.offset)
    }

    /// Width of the field, in bytes.
    #[must_use]
    pub fn width(self) -> u32 {
        LAYOUT
            .iter()
            .find(|layout| layout.field == self)
            .map_or(0, |layout| layout.width)
    }

    /// Name of the field in the Windows SDK structure.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TimeDateStamp => "TimeDateStamp",
            Self::MajorVersion => "MajorVersion",
            Self::MinorVersion => "MinorVersion",
            Self::GlobalFlagsClear => "GlobalFlagsClear",
            Self::GlobalFlagsSet => "GlobalFlagsSet",
            Self::CriticalSectionDefaultTimeout => "CriticalSectionDefaultTimeout",
            Self::DeCommitFreeBlockThreshold => "DeCommitFreeBlockThreshold",
            Self::DeCommitTotalFreeThreshold => "DeCommitTotalFreeThreshold",
            Self::LockPrefixTable => "LockPrefixTable",
            Self::MaximumAllocationSize => "MaximumAllocationSize",
            Self::VirtualMemoryThreshold => "VirtualMemoryThreshold",
            Self::ProcessHeapFlags => "ProcessHeapFlags",
            Self::ProcessAffinityMask => "ProcessAffinityMask",
            Self::CsdVersion => "CSDVersion",
            Self::DependentLoadFlags => "DependentLoadFlags",
            Self::EditList => "EditList",
            Self::SecurityCookie => "SecurityCookie",
            Self::SeHandlerTable => "SEHandlerTable",
            Self::SeHandlerCount => "SEHandlerCount",
            Self::GuardCfCheckFunctionPointer => "GuardCFCheckFunctionPointer",
            Self::GuardCfDispatchFunctionPointer => "GuardCFDispatchFunctionPointer",
            Self::GuardCfFunctionTable => "GuardCFFunctionTable",
            Self::GuardCfFunctionCount => "GuardCFFunctionCount",
            Self::GuardFlags => "GuardFlags",
            Self::CodeIntegrityFlags => "CodeIntegrity.Flags",
            Self::CodeIntegrityCatalog => "CodeIntegrity.Catalog",
            Self::CodeIntegrityCatalogOffset => "CodeIntegrity.CatalogOffset",
            Self::GuardAddressTakenIatEntryTable => "GuardAddressTakenIatEntryTable",
            Self::GuardAddressTakenIatEntryCount => "GuardAddressTakenIatEntryCount",
            Self::GuardLongJumpTargetTable => "GuardLongJumpTargetTable",
            Self::GuardLongJumpTargetCount => "GuardLongJumpTargetCount",
            Self::DynamicValueRelocTable => "DynamicValueRelocTable",
            Self::ChpeMetadataPointer => "CHPEMetadataPointer",
            Self::GuardRfFailureRoutine => "GuardRFFailureRoutine",
            Self::GuardRfFailureRoutineFunctionPointer => "GuardRFFailureRoutineFunctionPointer",
            Self::DynamicValueRelocTableOffset => "DynamicValueRelocTableOffset",
            Self::DynamicValueRelocTableSection => "DynamicValueRelocTableSection",
            Self::GuardRfVerifyStackPointerFunctionPointer => {
                "GuardRFVerifyStackPointerFunctionPointer"
            }
            Self::HotPatchTableOffset => "HotPatchTableOffset",
            Self::EnclaveConfigurationPointer => "EnclaveConfigurationPointer",
            Self::VolatileMetadataPointer => "VolatileMetadataPointer",
        }
    }
}

impl fmt::Display for LoadConfigurationField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::LoadConfigurationField;

    #[test]
    fn fields_do_not_overlap_and_follow_the_directory_order() {
        let mut end = 4_u32;
        for field in LoadConfigurationField::in_directory_order() {
            assert!(
                field.offset() >= end,
                "{field} starts inside the previous field"
            );
            assert!(field.width() == 2 || field.width() == 4, "{field}");
            assert_eq!(field.offset() % field.width(), 0, "{field} is unaligned");
            end = field.offset() + field.width();
        }
    }

    #[test]
    fn the_exception_handler_fields_sit_where_the_sdk_puts_them() {
        assert_eq!(LoadConfigurationField::SecurityCookie.offset(), 60);
        assert_eq!(LoadConfigurationField::SeHandlerTable.offset(), 64);
        assert_eq!(LoadConfigurationField::SeHandlerCount.offset(), 68);
    }
}
