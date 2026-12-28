use std::sync::Arc;

use precision_msvc::{Seh3ScopeError, Seh4ScopeError};
use precision_msvc_pelite::FuncInfoError;

/// The refusal of a scope table that does not decode, with the decoder refusal as its source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UndecodedTable {
    /// The SEH3 scope records do not decode.
    #[error("the SEH3 scope records do not decode")]
    Seh3(#[source] Seh3ScopeError),
    /// The SEH4 scope records do not decode.
    #[error("the SEH4 scope records do not decode")]
    Seh4(#[source] Seh4ScopeError),
    /// The SEH4 record count does not fit the index range of this platform.
    #[error("the SEH4 record count {count} does not fit the index range")]
    Seh4RecordCount {
        /// Record count of the SEH4 header.
        count: u32,
    },
    /// The `FuncInfo` table does not decode; the shared decoder refusal is its source.
    #[error("the FuncInfo table does not decode")]
    FuncInfo(#[source] Arc<FuncInfoError>),
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use precision_msvc::{MsvcExceptionError, MsvcMetadataError, Seh3ScopeError};
    use precision_msvc_pelite::FuncInfoError;

    use super::UndecodedTable;

    #[test]
    fn an_undecoded_funcinfo_table_keeps_its_metadata_refusal_in_its_typed_chain() {
        let cause = UndecodedTable::FuncInfo(Arc::new(FuncInfoError::Source(
            MsvcMetadataError::from(MsvcExceptionError::Signature { magic: 0 }),
        )));

        let funcinfo = std::error::Error::source(&cause)
            .and_then(|source| source.downcast_ref::<Arc<FuncInfoError>>())
            .map(Arc::as_ref);

        assert!(matches!(
            funcinfo,
            Some(FuncInfoError::Source(MsvcMetadataError::Exception(
                MsvcExceptionError::Signature { magic: 0 }
            )))
        ));
    }

    #[test]
    fn funcinfo_refusals_with_equal_content_compare_equal_and_different_content_unequal() {
        let refusal = |magic: u32| {
            UndecodedTable::FuncInfo(Arc::new(FuncInfoError::Source(MsvcMetadataError::from(
                MsvcExceptionError::Signature { magic },
            ))))
        };

        assert_eq!(refusal(0), refusal(0));
        assert_ne!(refusal(0), refusal(1));
    }

    #[test]
    fn an_undecoded_seh3_table_keeps_its_decoder_refusal_as_its_source() {
        let refusal = Seh3ScopeError::RecordCount { bytes: 1 };
        let cause = UndecodedTable::Seh3(refusal);

        let source = std::error::Error::source(&cause)
            .and_then(|source| source.downcast_ref::<Seh3ScopeError>());

        assert_eq!(source, Some(&refusal));
    }
}
