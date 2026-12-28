use super::{Seh4CookieOffsets, SehScopeRecord};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// SEH4 header and records reached from observed states and enclosing ancestry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct Seh4ScopeTable {
    /// Unencoded compiler descriptor address.
    pub descriptor: VirtualAddress,
    /// Original signed cookie displacements.
    pub cookies: Seh4CookieOffsets,
    /// Deduplicated requested states in index order.
    pub observed_states: Vec<u32>,
    /// Traversed records in index order; unobserved higher states remain unknown.
    pub records: Vec<SehScopeRecord>,
}

impl Seh4ScopeTable {
    /// Header or explicitly recovered scope record contains the address.
    #[must_use]
    pub fn contains_metadata_address(&self, address: VirtualAddress) -> bool {
        let Some(offset) = address.get().checked_sub(self.descriptor.get()) else {
            return false;
        };
        let header_bytes = size_of::<[u32; super::SEH4_COOKIE_WORDS]>() as u64;
        if offset < header_bytes {
            return true;
        }
        let index =
            (offset - header_bytes) / size_of::<[u32; super::SEH_SCOPE_RECORD_WORDS]>() as u64;
        self.records
            .iter()
            .any(|record| u64::from(record.index) == index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_sparse_record_ranges_keep_half_open_boundaries_without_inventing_count() {
        let table = Seh4ScopeTable::builder()
            .descriptor(VirtualAddress::new(0x1000))
            .cookies(
                Seh4CookieOffsets::builder()
                    .gs_cookie(-2)
                    .gs_cookie_xor(0)
                    .eh_cookie(-72)
                    .eh_cookie_xor(0)
                    .build(),
            )
            .observed_states(vec![3])
            .records(vec![
                SehScopeRecord::builder()
                    .index(3)
                    .enclosing_level(-2)
                    .build(),
            ])
            .build();
        for address in [0x1000, 0x100f, 0x1034, 0x103f] {
            assert!(table.contains_metadata_address(VirtualAddress::new(address)));
        }
        for address in [0x0fff, 0x1010, 0x1033, 0x1040, u64::MAX] {
            assert!(!table.contains_metadata_address(VirtualAddress::new(address)));
        }
    }
}
