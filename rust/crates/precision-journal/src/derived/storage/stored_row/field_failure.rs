use precision_binary_model::InputIdentitySourceError;
use precision_decimal_integer::DecimalSourceError;

use crate::DerivedError;

pub(in crate::derived::storage) fn identity(source: InputIdentitySourceError) -> DerivedError {
    match source {
        InputIdentitySourceError::Scratch(_)
        | InputIdentitySourceError::Projection(_)
        | InputIdentitySourceError::UnreportedTypedFailure
        | InputIdentitySourceError::ProducerStopped
        | InputIdentitySourceError::DecodedLengthExceeded { .. }
        | InputIdentitySourceError::DecodedLengthIncomplete { .. }
        | InputIdentitySourceError::DecodedUtf8(_) => DerivedError::IdentitySource(source),
        source => super::row_failure(source),
    }
}

pub(in crate::derived::storage) fn decimal(source: DecimalSourceError) -> DerivedError {
    match source {
        DecimalSourceError::Scratch(_)
        | DecimalSourceError::Projection(_)
        | DecimalSourceError::UnreportedTypedFailure
        | DecimalSourceError::ProducerStopped => DerivedError::DecimalSource(source),
        source => super::row_failure(source),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_refusals_remain_machinery_failures() {
        let identity_failure = identity(InputIdentitySourceError::Projection(
            precision_wire_model::ProjectionError::ZeroRoot,
        ));
        let decimal_failure = decimal(DecimalSourceError::ProducerStopped);
        let length = identity(InputIdentitySourceError::DecodedLengthIncomplete {
            announced: 64,
            actual: 63,
        });
        let scratch = identity(InputIdentitySourceError::Scratch(
            precision_wire_model::ScratchRefusal,
        ));
        let decimal_scratch = decimal(DecimalSourceError::Scratch(
            precision_wire_model::ScratchRefusal,
        ));
        assert!(matches!(&identity_failure, DerivedError::IdentitySource(_)));
        assert!(identity_failure.is_resource_refusal());
        assert!(matches!(&decimal_failure, DerivedError::DecimalSource(_)));
        assert!(decimal_failure.is_resource_refusal());
        assert!(matches!(&length, DerivedError::IdentitySource(_)));
        assert!(length.is_resource_refusal());
        assert!(matches!(&scratch, DerivedError::IdentitySource(_)));
        assert!(scratch.is_resource_refusal());
        assert!(matches!(&decimal_scratch, DerivedError::DecimalSource(_)));
        assert!(decimal_scratch.is_resource_refusal());
    }

    #[test]
    fn malformed_identity_and_decimal_remain_stored_row_failures() {
        let identity = identity(InputIdentitySourceError::Shape(
            precision_wire_model::SourceShapeError::Mismatch {
                expected: precision_wire_model::SourceShape::Text,
                found: precision_wire_model::SourceShape::Null,
            },
        ));
        let decimal = decimal(DecimalSourceError::NotCanonical { decoded_bytes: 1 });
        assert!(matches!(&identity, DerivedError::StoredRow(_)));
        assert!(matches!(&decimal, DerivedError::StoredRow(_)));
        assert!(!identity.is_resource_refusal());
        assert!(!decimal.is_resource_refusal());
    }
}
