use precision_binary_model::VirtualAddress;
use precision_msvc::{MsvcExceptionError, MsvcRecoveryError};
use precision_pass_host::PassStop;

use super::FuncInfoCount;
use precision_msvc::MsvcMetadataError;

/// Refusal of one `FuncInfo` record, in the coordinates of the source that holds it.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FuncInfoRecordError {
    /// The source cannot read the record or the header signature is unsupported.
    #[error(transparent)]
    Metadata(#[from] MsvcMetadataError),
    /// A counted field is negative.
    #[error("{field:?} count at {address:?} is negative: {value}")]
    Count {
        /// The counted field.
        field: FuncInfoCount,
        /// Address of the owning record.
        address: VirtualAddress,
        /// Encoded signed count.
        value: i32,
    },
    /// A state is below the terminal or not below the count of its map.
    #[error("state {state} at {address:?} exceeds map count {count}")]
    StateRange {
        /// Address of the owning record.
        address: VirtualAddress,
        /// Encoded state.
        state: i32,
        /// Number of states in the containing map.
        count: u32,
    },
    /// An unwind transition does not reduce the current state.
    #[error("unwind state {state} at {address:?} transitions to {to_state}")]
    UnwindOrder {
        /// Address of the unwind entry.
        address: VirtualAddress,
        /// Current map index.
        state: u32,
        /// Encoded next state.
        to_state: i32,
    },
    /// A try/catch state interval is not ordered.
    #[error("unordered try interval ({low}, {high}, {catch_high}) at {address:?}")]
    TryRange {
        /// Address of the try entry.
        address: VirtualAddress,
        /// Inclusive first protected state.
        low: i32,
        /// Inclusive last protected state.
        high: i32,
        /// Highest catch state.
        catch_high: i32,
    },
    /// A table pointer names no table where its records are counted.
    #[error("table pointer at {address:?} names no table where records are counted")]
    Unlinked {
        /// Address of the pointer field.
        address: VirtualAddress,
    },
    /// The pass stopped before the walk finished.
    #[error("the pass stopped the FuncInfo walk")]
    Stop(#[from] PassStop),
}

impl From<FuncInfoRecordError> for MsvcRecoveryError {
    fn from(error: FuncInfoRecordError) -> Self {
        match error {
            FuncInfoRecordError::Metadata(source) => Self::Metadata(source),
            FuncInfoRecordError::Count {
                address,
                value,
                field,
            } => MsvcExceptionError::NegativeCount {
                address,
                field,
                count: value,
            }
            .into(),
            FuncInfoRecordError::StateRange {
                address,
                state,
                count,
            } => MsvcExceptionError::StateRange {
                address,
                state,
                count,
            }
            .into(),
            FuncInfoRecordError::UnwindOrder {
                address,
                state,
                to_state,
            } => MsvcExceptionError::UnwindOrder {
                address,
                state,
                to_state,
            }
            .into(),
            FuncInfoRecordError::TryRange {
                address,
                low,
                high,
                catch_high,
            } => MsvcExceptionError::TryRange {
                address,
                low,
                high,
                catch_high,
            }
            .into(),
            FuncInfoRecordError::Unlinked { address } => {
                MsvcExceptionError::UnlinkedTable { address }.into()
            }
            FuncInfoRecordError::Stop(stop) => Self::Stop(stop),
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::VirtualAddress;
    use precision_msvc::{FuncInfoCount, MsvcExceptionError, MsvcMetadataError, MsvcRecoveryError};

    use super::FuncInfoRecordError;

    #[test]
    fn a_negative_count_keeps_the_counted_field_in_the_typed_cause() {
        let error = FuncInfoRecordError::Count {
            field: FuncInfoCount::Catches,
            address: VirtualAddress::new(0x0040_2000),
            value: -1,
        };

        assert!(matches!(
            MsvcRecoveryError::from(error),
            MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
                MsvcExceptionError::NegativeCount {
                    field: FuncInfoCount::Catches,
                    count: -1,
                    ..
                }
            ))
        ));
    }

    #[test]
    fn an_unlinked_table_pointer_is_its_own_cause_not_an_unmapped_field() {
        let address = VirtualAddress::new(0x0040_2000);

        assert!(matches!(
            MsvcRecoveryError::from(FuncInfoRecordError::Unlinked { address }),
            MsvcRecoveryError::Metadata(MsvcMetadataError::Exception(
                MsvcExceptionError::UnlinkedTable { address: found }
            )) if found == address
        ));
    }
}
