use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

use super::{ObjectVirtualPointerWrite, RttiVirtualTable, VirtualMethodSlot, VirtualTableBoundary};

/// Candidate virtual table with explicit discovery evidence and no ABI-encoded length.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct VirtualTable {
    /// Address of the first virtual method pointer.
    pub address: VirtualAddress,
    /// Complete-object evidence, absent when RTTI does not support the table.
    pub rtti: Option<RttiVirtualTable>,
    /// Encoded table-address writes with explicit instruction-boundary evidence.
    #[builder(default)]
    pub object_writes: Vec<ObjectVirtualPointerWrite>,
    /// Candidate method pointers ordered by slot.
    pub methods: Vec<VirtualMethodSlot>,
    /// Evidence ending the recovered pointer run.
    pub boundary: VirtualTableBoundary,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VirtualPointerWriteOrigin;
    use precision_binary_model::X86Register32;

    #[test]
    fn object_store_evidence_round_trips_with_both_instruction_origins() {
        let writes = [
            VirtualPointerWriteOrigin::ControlFlow,
            VirtualPointerWriteOrigin::ByteScan,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, origin)| {
            ObjectVirtualPointerWrite::builder()
                .instruction(VirtualAddress::new(0x0040_1000 + index as u64))
                .origin(origin)
                .base(X86Register32::Esi)
                .displacement(-8)
                .build()
        })
        .collect();
        let table = VirtualTable::builder()
            .address(VirtualAddress::new(0x0040_2000))
            .object_writes(writes)
            .methods(Vec::new())
            .boundary(VirtualTableBoundary::MappingEnd {
                slot: VirtualAddress::new(0x0040_2000),
            })
            .build();
        let encoded = serde_json::to_vec(&table).expect("fixture is serializable");
        let decoded: VirtualTable = serde_json::from_slice(&encoded).expect("fixture is valid");
        assert_eq!(decoded, table);
        assert!(decoded.rtti.is_none());
    }
}
