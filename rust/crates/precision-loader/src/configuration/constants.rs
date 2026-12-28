//! Layout of the 32-bit load configuration directory of the Windows SDK: where each field lies and how wide it is.

use super::load_configuration_field::LoadConfigurationField;

/// Position and width of one field in the directory.
#[derive(Debug, Clone, Copy)]
pub(super) struct FieldLayout {
    pub(super) field: LoadConfigurationField,
    /// Offset of the field from the start of the directory, in bytes.
    pub(super) offset: u32,
    /// Width of the field, in bytes.
    pub(super) width: u32,
}

const fn field(field: LoadConfigurationField, offset: u32, width: u32) -> FieldLayout {
    FieldLayout {
        field,
        offset,
        width,
    }
}

/// Width of a 16-bit field.
const WORD: u32 = 2;

/// Width of a 32-bit field.
const DWORD: u32 = 4;

/// Every field the model reads, in the order of the directory; the size field leading the directory is read by
/// the loader itself.
pub(super) const LAYOUT: [FieldLayout; 41] = [
    field(LoadConfigurationField::TimeDateStamp, 4, DWORD),
    field(LoadConfigurationField::MajorVersion, 8, WORD),
    field(LoadConfigurationField::MinorVersion, 10, WORD),
    field(LoadConfigurationField::GlobalFlagsClear, 12, DWORD),
    field(LoadConfigurationField::GlobalFlagsSet, 16, DWORD),
    field(
        LoadConfigurationField::CriticalSectionDefaultTimeout,
        20,
        DWORD,
    ),
    field(
        LoadConfigurationField::DeCommitFreeBlockThreshold,
        24,
        DWORD,
    ),
    field(
        LoadConfigurationField::DeCommitTotalFreeThreshold,
        28,
        DWORD,
    ),
    field(LoadConfigurationField::LockPrefixTable, 32, DWORD),
    field(LoadConfigurationField::MaximumAllocationSize, 36, DWORD),
    field(LoadConfigurationField::VirtualMemoryThreshold, 40, DWORD),
    field(LoadConfigurationField::ProcessHeapFlags, 44, DWORD),
    field(LoadConfigurationField::ProcessAffinityMask, 48, DWORD),
    field(LoadConfigurationField::CsdVersion, 52, WORD),
    field(LoadConfigurationField::DependentLoadFlags, 54, WORD),
    field(LoadConfigurationField::EditList, 56, DWORD),
    field(LoadConfigurationField::SecurityCookie, 60, DWORD),
    field(LoadConfigurationField::SeHandlerTable, 64, DWORD),
    field(LoadConfigurationField::SeHandlerCount, 68, DWORD),
    field(
        LoadConfigurationField::GuardCfCheckFunctionPointer,
        72,
        DWORD,
    ),
    field(
        LoadConfigurationField::GuardCfDispatchFunctionPointer,
        76,
        DWORD,
    ),
    field(LoadConfigurationField::GuardCfFunctionTable, 80, DWORD),
    field(LoadConfigurationField::GuardCfFunctionCount, 84, DWORD),
    field(LoadConfigurationField::GuardFlags, 88, DWORD),
    field(LoadConfigurationField::CodeIntegrityFlags, 92, WORD),
    field(LoadConfigurationField::CodeIntegrityCatalog, 94, WORD),
    field(
        LoadConfigurationField::CodeIntegrityCatalogOffset,
        96,
        DWORD,
    ),
    field(
        LoadConfigurationField::GuardAddressTakenIatEntryTable,
        104,
        DWORD,
    ),
    field(
        LoadConfigurationField::GuardAddressTakenIatEntryCount,
        108,
        DWORD,
    ),
    field(LoadConfigurationField::GuardLongJumpTargetTable, 112, DWORD),
    field(LoadConfigurationField::GuardLongJumpTargetCount, 116, DWORD),
    field(LoadConfigurationField::DynamicValueRelocTable, 120, DWORD),
    field(LoadConfigurationField::ChpeMetadataPointer, 124, DWORD),
    field(LoadConfigurationField::GuardRfFailureRoutine, 128, DWORD),
    field(
        LoadConfigurationField::GuardRfFailureRoutineFunctionPointer,
        132,
        DWORD,
    ),
    field(
        LoadConfigurationField::DynamicValueRelocTableOffset,
        136,
        DWORD,
    ),
    field(
        LoadConfigurationField::DynamicValueRelocTableSection,
        140,
        WORD,
    ),
    field(
        LoadConfigurationField::GuardRfVerifyStackPointerFunctionPointer,
        144,
        DWORD,
    ),
    field(LoadConfigurationField::HotPatchTableOffset, 148, DWORD),
    field(
        LoadConfigurationField::EnclaveConfigurationPointer,
        156,
        DWORD,
    ),
    field(LoadConfigurationField::VolatileMetadataPointer, 160, DWORD),
];
