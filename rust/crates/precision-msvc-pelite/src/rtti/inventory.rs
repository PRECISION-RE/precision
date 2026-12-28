use std::collections::BTreeMap;

use pelite::pe32::image::RTTICompleteObjectLocator;
use precision_binary_model::VirtualAddress;
use precision_cpp::RttiClass;

use super::MsvcMetadataDiagnostic;

#[derive(Debug, Default)]
pub(super) struct Inventory {
    pub(super) locators: BTreeMap<VirtualAddress, RTTICompleteObjectLocator>,
    pub(super) slots: BTreeMap<VirtualAddress, VirtualAddress>,
    pub(super) classes: BTreeMap<(VirtualAddress, VirtualAddress), RttiClass>,
    pub(super) diagnostics: BTreeMap<VirtualAddress, MsvcMetadataDiagnostic>,
}
