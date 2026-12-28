//! Complete stored claims with coherent inline examined analysis.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_claims::{Claim, ClaimContent, SourceClass};
use precision_project_format::{
    EmissionMode, StoredRootError, encode_record, validate_stored_root,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{Buffered, SourceModel};

#[path = "../../precision-claims/tests/claim_fixtures/mod.rs"]
mod claim_fixtures;
#[path = "support/examined_analysis_fixture.rs"]
mod examined_analysis_fixture;
#[path = "support/owned_capacity.rs"]
mod owned_capacity;
#[path = "support/source_parity.rs"]
mod source_parity;
#[path = "support/source_reference.rs"]
mod source_reference;

#[test]
fn complete_inline_analysis_claims_preserve_canonical_and_serde_forms() {
    use precision_claims::{ClaimDecision, ClaimId, ExaminedAnalysis};

    let analysis = ExaminedAnalysis::builder()
        .revision(examined_analysis_fixture::revision(b"store"))
        .namespaces(examined_analysis_fixture::ordered_entries(b"store"))
        .build();
    let decision = ClaimDecision::builder()
        .conflict("11".repeat(32).parse().unwrap())
        .predecessors(vec![ClaimId::from_digest([1; 32])])
        .analysis(analysis)
        .build()
        .unwrap();
    let originals = claim_fixtures::identity::identity_claims();
    for (index, (original, expected)) in originals.into_iter().enumerate() {
        assert_eq!(original.id().to_string(), expected);
        let mut fields = serde_json::to_value(original.content()).unwrap();
        fields["source"] = serde_json::to_value(SourceClass::HumanDecision).unwrap();
        fields["decision"] = serde_json::to_value(&decision).unwrap();
        let content: ClaimContent = serde_json::from_value(fields).unwrap();
        let owned = Claim::new(content);
        let canonical = encode_record(&owned).unwrap();
        if index == 0 {
            let text = std::str::from_utf8(&canonical).unwrap();
            let request = (
                4,
                size_of::<precision_claims::ExaminedNamespaceEntry>() as u64,
            );
            owned_capacity::check_owned_capacity::<Claim>(text, request);
            owned_capacity::check_owned_capacity::<Buffered<Claim>>(text, request);
        }
        for bytes in [serde_json::to_vec(&owned).unwrap(), canonical.clone()] {
            let modes = [EmissionMode::Record, EmissionMode::Identity];
            source_parity::parity::<Claim>(&bytes, &modes);
            source_parity::parity_as::<Buffered<Claim>, Claim>(&bytes, &modes);
            source_parity::parity_as::<source_reference::Reference<Claim>, Claim>(&bytes, &modes);
        }
        assert_stored_claim::<Claim>(&canonical);
        assert_stored_claim::<Buffered<Claim>>(&canonical);
        assert_stored_claim::<source_reference::Reference<Claim>>(&canonical);
    }
}

fn assert_stored_claim<Root: SourceModel>(canonical: &[u8]) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert!(matches!(
            validate_stored_root::<Root, _>(canonical, mode, &memory),
            Ok(std::ops::ControlFlow::Continue(()))
        ));
        let alternate = [b" ".as_slice(), canonical].concat();
        assert!(matches!(
            validate_stored_root::<Root, _>(&alternate, mode, &memory),
            Err(StoredRootError::NotCanonical)
        ));
    }
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
