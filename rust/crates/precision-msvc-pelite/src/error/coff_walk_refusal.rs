use precision_binary_model::VirtualAddress;

use precision_pass_host::PassStop;

use super::FuncInfoRecordError;

/// The refusal of the COFF walk of a `FuncInfo` table: a record refusal, or a table pointer that names code elsewhere.
#[derive(Debug)]
pub(crate) enum CoffWalkRefusal {
    /// A record of the table refused.
    Record(FuncInfoRecordError),
    /// A table pointer names code outside this section, so no table can be read from it.
    Remote {
        /// Address of the pointer field.
        address: VirtualAddress,
    },
}

impl From<PassStop> for CoffWalkRefusal {
    fn from(stop: PassStop) -> Self {
        Self::Record(FuncInfoRecordError::from(stop))
    }
}

impl From<FuncInfoRecordError> for CoffWalkRefusal {
    fn from(error: FuncInfoRecordError) -> Self {
        Self::Record(error)
    }
}
