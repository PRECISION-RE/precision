use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Structural refusal of an explicitly identified compiler scope table.
#[derive(Debug, Error, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SehScopeError {
    /// A frame-local state is negative and differs from the terminal level.
    #[error("invalid scope state {level} at {instruction:?}")]
    InvalidTryLevel {
        /// State-writing instruction.
        instruction: VirtualAddress,
        /// Exact encoded signed state.
        level: i32,
    },
    /// The image does not use the absolute x86 scope-table layout.
    #[error("unsupported scope metadata machine {machine:#x}")]
    UnsupportedMachine {
        /// Encoded image machine number.
        machine: u16,
    },
    /// An indexed record address exceeds the address space.
    #[error("scope record {index} at {descriptor:?} exceeds the address space")]
    RecordAddressOverflow {
        /// Unencoded scope-table address.
        descriptor: VirtualAddress,
        /// Requested record index.
        index: u32,
    },
    /// A negative enclosing level is not the layout's terminal sentinel.
    #[error("invalid enclosing scope level {level} for record {index} at {descriptor:?}")]
    InvalidEnclosingLevel {
        /// Unencoded scope-table address.
        descriptor: VirtualAddress,
        /// Current record index.
        index: u32,
        /// Exact encoded negative level.
        level: i32,
    },
    /// An enclosing level does not decrease the current state.
    #[error("scope record {index} at {descriptor:?} encloses nondecreasing level {enclosing}")]
    EnclosingOrder {
        /// Unencoded scope-table address.
        descriptor: VirtualAddress,
        /// Current record index.
        index: u32,
        /// Encoded parent index.
        enclosing: u32,
    },
    /// Existing safe image-reader refusal with its exact mapping payload.
    #[error("{0}")]
    Mapping(#[from] crate::MsvcMetadataError),
}

#[cfg(test)]
mod tests {
    use super::SehScopeError;
    use precision_binary_model::VirtualAddress;
    use std::error::Error;

    #[test]
    fn structural_scope_causes_preserve_original_full_width_fields_and_sources() {
        let descriptor = VirtualAddress::new(u64::MAX);
        for cause in [
            SehScopeError::InvalidTryLevel {
                instruction: descriptor,
                level: i32::MIN,
            },
            SehScopeError::UnsupportedMachine { machine: u16::MAX },
            SehScopeError::RecordAddressOverflow {
                descriptor,
                index: u32::MAX,
            },
            SehScopeError::InvalidEnclosingLevel {
                descriptor,
                index: 0,
                level: i32::MIN,
            },
            SehScopeError::EnclosingOrder {
                descriptor,
                index: 0,
                enclosing: u32::MAX,
            },
            SehScopeError::Mapping(crate::MsvcMetadataError::Unmapped {
                address: descriptor,
                bytes: usize::MAX,
            }),
        ] {
            let serialized = serde_json::to_value(&cause).unwrap();
            let restored: SehScopeError = serde_json::from_value(serialized.clone()).unwrap();
            assert_eq!(serde_json::to_value(&restored).unwrap(), serialized);
            if matches!(cause, SehScopeError::Mapping(_)) {
                assert!(
                    matches!(restored.source().unwrap().downcast_ref::<crate::MsvcMetadataError>(), Some(crate::MsvcMetadataError::Unmapped { address, bytes }) if *address == descriptor && *bytes == usize::MAX)
                );
            }
        }
    }
}
