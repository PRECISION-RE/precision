use precision_binary_model::VirtualAddress;
use precision_bounded_text::TextValueError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Malformed or unsupported recognized MSVC metadata.
#[derive(Debug, Error, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MsvcMetadataError {
    /// A structure is not entirely file-backed.
    #[error("{bytes} metadata bytes unavailable at {address:?}")]
    Unmapped {
        /// Structure address.
        address: VirtualAddress,
        /// Required byte length.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        bytes: usize,
    },
    /// Locator signature is not the PE32 absolute-pointer form.
    #[error("unsupported PE32 locator signature {signature}")]
    LocatorSignature {
        /// Encoded signature.
        signature: u32,
    },
    /// Hierarchy signature is unsupported.
    #[error("unsupported class hierarchy signature {signature}")]
    HierarchySignature {
        /// Encoded signature.
        signature: u32,
    },
    /// An empty hierarchy cannot describe its complete class.
    #[error("class hierarchy has no complete-class entry")]
    EmptyHierarchy,
    /// A base subtree is inconsistent with its containing subtree.
    #[error("base {index} ends at {end}, outside containing subtree ending at {parent_end}")]
    HierarchyRange {
        /// Base array index.
        index: u32,
        /// Exclusive declared subtree end.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        end: u64,
        /// Exclusive containing subtree end.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        parent_end: u64,
    },
    /// The first hierarchy entry names another complete class.
    #[error("hierarchy root {actual:?} differs from complete class {expected:?}")]
    RootMismatch {
        /// Locator's type descriptor.
        expected: VirtualAddress,
        /// Hierarchy root's type descriptor.
        actual: VirtualAddress,
    },
    /// The type descriptor does not contain the required type decoration.
    #[error("unsupported type decoration at {address:?}")]
    TypeDecoration {
        /// Type descriptor address.
        address: VirtualAddress,
    },
    /// Name lacks a terminator within the bounded span.
    #[error("type name at {address:?} lacks a terminator within {maximum} bytes")]
    UnterminatedName {
        /// Type descriptor address.
        address: VirtualAddress,
        /// Maximum inspected name length.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        maximum: usize,
    },
    /// A type name is not UTF-8.
    #[error("invalid type name encoding at {address:?}")]
    NameEncoding {
        /// Type descriptor address.
        address: VirtualAddress,
        /// Exact encoding failure.
        #[source]
        #[serde(with = "super::utf8_encoding")]
        source: std::string::FromUtf8Error,
    },
    /// A type name violates the shared text invariant.
    #[error("invalid type name at {address:?}")]
    NameValue {
        /// Type descriptor address.
        address: VirtualAddress,
        /// Exact validation failure.
        #[source]
        source: TextValueError,
    },
    /// Extended base descriptor has no valid hierarchy pointer.
    #[error("extended base descriptor at {address:?} has no hierarchy")]
    MissingBaseHierarchy {
        /// Base descriptor address.
        address: VirtualAddress,
    },
    /// Declared structure above the declared-structure-size limit; the other structures stay usable.
    #[error(
        "declared structure at {address:?} exceeds the declared-structure-size limit of {limit_bytes} bytes"
    )]
    DeclaredStructureSize {
        /// Address of the declared structure.
        address: VirtualAddress,
        /// Configured declared-structure-size limit in bytes.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        limit_bytes: u64,
        /// Bytes the structure declares.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        attempted_bytes: u64,
    },
    /// Malformed or unsupported exception metadata.
    #[error("{0}")]
    Exception(#[from] super::MsvcExceptionError),
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::MsvcMetadataError;
    use crate::MsvcExceptionError;
    use precision_binary_model::VirtualAddress;
    use precision_bounded_text::TextValueError;

    #[test]
    fn structured_metadata_and_exception_refusals_round_trip_without_flattening() {
        let address = VirtualAddress::new(0x0040_2000);
        let exceptions = [
            MsvcExceptionError::UnsupportedMachine { machine: 0x8664 },
            MsvcExceptionError::Signature { magic: 0 },
            MsvcExceptionError::NegativeCount {
                address,
                field: crate::FuncInfoCount::MaxState,
                count: -2,
            },
            MsvcExceptionError::StateRange {
                address,
                state: 7,
                count: 3,
            },
            MsvcExceptionError::UnwindOrder {
                address,
                state: 3,
                to_state: 4,
            },
            MsvcExceptionError::TryRange {
                address,
                low: 2,
                high: 1,
                catch_high: 0,
            },
        ];
        let metadata = [
            MsvcMetadataError::Unmapped { address, bytes: 17 },
            MsvcMetadataError::LocatorSignature { signature: 2 },
            MsvcMetadataError::HierarchySignature { signature: 3 },
            MsvcMetadataError::EmptyHierarchy,
            MsvcMetadataError::HierarchyRange {
                index: 2,
                end: 9,
                parent_end: 4,
            },
            MsvcMetadataError::RootMismatch {
                expected: address,
                actual: VirtualAddress::new(0x0040_3000),
            },
            MsvcMetadataError::TypeDecoration { address },
            MsvcMetadataError::UnterminatedName {
                address,
                maximum: 19,
            },
            MsvcMetadataError::MissingBaseHierarchy { address },
            MsvcMetadataError::DeclaredStructureSize {
                address,
                limit_bytes: 4,
                attempted_bytes: u64::MAX,
            },
            MsvcMetadataError::NameValue {
                address,
                source: TextValueError::Empty {
                    label: "C++ type name".into(),
                },
            },
            MsvcMetadataError::NameValue {
                address,
                source: TextValueError::TooLong {
                    label: "C++ type name".into(),
                    max_bytes: 8,
                    actual_bytes: 9,
                },
            },
            MsvcMetadataError::NameValue {
                address,
                source: TextValueError::ControlCharacter {
                    label: "C++ type name".into(),
                },
            },
            MsvcMetadataError::NameValue {
                address,
                source: TextValueError::SurroundingWhitespace {
                    label: "C++ type name".into(),
                },
            },
        ];
        for failure in metadata
            .into_iter()
            .chain(exceptions.into_iter().map(MsvcMetadataError::Exception))
        {
            let encoded = serde_json::to_vec(&failure).unwrap();
            let restored: MsvcMetadataError = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
            assert_eq!(format!("{restored:?}"), format!("{failure:?}"));
            assert_eq!(restored.to_string(), failure.to_string());
            assert_eq!(
                failure.source().map(ToString::to_string),
                restored.source().map(ToString::to_string)
            );
        }
    }
}
