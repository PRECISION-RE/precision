use precision_binary_model::{AddressError, ImageStage, StageAddress};
use thiserror::Error;

/// Invalid function-body coverage or entry association.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FunctionBodyError {
    /// No byte range describes the function.
    #[error("a function body has no ranges")]
    Empty,
    /// A declared range contains no bytes.
    #[error("the function body range at {start:?} is empty")]
    EmptyRange {
        /// Start of the empty range.
        start: StageAddress,
    },
    /// Ranges belong to different address spaces.
    #[error("the function body mixes image stages {expected:?} and {actual:?}")]
    MixedStages {
        /// Stage established by the first range.
        expected: ImageStage,
        /// Stage of the incompatible range.
        actual: ImageStage,
    },
    /// Entry address is outside the asserted body.
    #[error("function entry {entry:?} is outside its body")]
    EntryOutside {
        /// Entry that the body must contain.
        entry: StageAddress,
    },
    /// A normalized address range is not representable.
    #[error("{0}")]
    Address(#[from] AddressError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn public_conversion_retains_the_immediate_address_leaf() {
        let address = AddressError::RangeEndOverflow {
            start: u64::MAX,
            length: 1,
        };
        let body = FunctionBodyError::from(address);
        let claim = crate::ClaimError::from(body);
        let immediate = claim
            .source()
            .unwrap()
            .downcast_ref::<FunctionBodyError>()
            .unwrap();
        assert_eq!(immediate, &body);
        let leaf = immediate
            .source()
            .unwrap()
            .downcast_ref::<AddressError>()
            .unwrap();
        assert_eq!(leaf, &address);
        assert!(leaf.source().is_none());
        assert_eq!(body.to_string(), address.to_string());
    }
}
