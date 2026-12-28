//! Identity and stored form of a claim.

use precision_claims::{Claim, ClaimError, ClaimStatus, SourceClass};

use crate::claim_fixtures::identity::{
    ANCHORED_GOLDEN_CLAIM_ID, GOLDEN_CLAIM_ID, golden_claim, golden_claim_with_anchor,
    unicode_claims,
};
use crate::common::{claim, primary};

#[test]
fn unicode_claim_identities_match_independent_complete_field_frames() {
    for (claim, expected) in unicode_claims() {
        assert_eq!(claim.id().to_string(), expected);
        let restored: Claim = serde_json::from_slice(&serde_json::to_vec(&claim).unwrap()).unwrap();
        assert_eq!(restored, claim);
    }
}

#[test]
fn the_identifier_follows_the_documented_encoding_of_the_content() {
    assert_eq!(golden_claim().id().to_string(), GOLDEN_CLAIM_ID);
}

#[test]
fn a_claim_round_trips_through_its_stored_form() {
    let original = claim(0x1000, primary("WinMain"), SourceClass::DebugInformation);
    let json = serde_json::to_string(&original).unwrap();
    assert_eq!(serde_json::from_str::<Claim>(&json).unwrap(), original);
}

#[test]
fn the_stored_form_carries_the_identifier_the_content_and_the_status() {
    let json = serde_json::to_string(&golden_claim()).unwrap();
    assert!(
        json.starts_with(&format!(r#"{{"id":"{GOLDEN_CLAIM_ID}","content":{{"#)),
        "{json}"
    );
    assert!(json.ends_with(r#""status":"active"}"#), "{json}");
}

#[test]
fn retraction_changes_the_status_and_keeps_the_identifier() {
    let active = golden_claim();
    let retracted = active.clone().retracted();
    assert_eq!(retracted.id(), active.id());
    assert_eq!(retracted.status(), ClaimStatus::Retracted);
    assert_eq!(active.status(), ClaimStatus::Active);
}

#[test]
fn a_stored_claim_whose_content_was_edited_is_refused() {
    let json = serde_json::to_string(&golden_claim()).unwrap();
    let edited = json.replace("WinMain", "WinMaim");
    assert!(serde_json::from_str::<Claim>(&edited).is_err());
}

#[test]
fn an_identifier_that_does_not_belong_to_the_content_is_refused_with_both_identifiers() {
    let genuine = golden_claim();
    let other = claim(0x2000, primary("other"), SourceClass::AnalysisHeuristic);
    let stored_claim = Claim::from_stored()
        .id(other.id())
        .content(genuine.content().clone())
        .status(ClaimStatus::Active)
        .build();
    assert_eq!(
        stored_claim.unwrap_err(),
        ClaimError::IdMismatch {
            declared: other.id(),
            derived: genuine.id()
        }
    );
}

#[test]
fn an_unknown_field_in_a_stored_claim_is_refused() {
    let json = serde_json::to_string(&golden_claim()).unwrap();
    let extended = json.replacen('{', r#"{"extra":1,"#, 1);
    assert!(serde_json::from_str::<Claim>(&extended).is_err());
}

#[test]
fn a_malformed_identifier_in_a_stored_claim_is_refused() {
    let json = serde_json::to_string(&golden_claim()).unwrap();
    let malformed = json.replace(GOLDEN_CLAIM_ID, "not-an-identifier");
    assert!(serde_json::from_str::<Claim>(&malformed).is_err());
}

#[test]
fn explicit_matching_source_images_preserve_the_golden_claim() {
    use precision_binary_model::ImageStage;
    use precision_claims::ImageAnchor;
    let implicit = golden_claim();
    let explicit = golden_claim_with_anchor(Some(
        ImageAnchor::builder()
            .input(implicit.content().element().input().unwrap())
            .stage(ImageStage::RuntimeImage)
            .build(),
    ));
    assert_eq!(explicit.id().to_string(), GOLDEN_CLAIM_ID);
    assert_eq!(explicit, implicit);
    assert!(
        !serde_json::to_string(&explicit)
            .unwrap()
            .contains("\"anchor\"")
    );
}

#[test]
fn a_distinct_source_image_has_an_independently_encoded_identifier_and_round_trips() {
    use precision_binary_model::ImageStage;
    use precision_claims::ImageAnchor;
    let foreign = golden_claim_with_anchor(Some(
        ImageAnchor::builder()
            .input(crate::claim_fixtures::inputs::other_input())
            .stage(ImageStage::FileImage)
            .build(),
    ));
    assert_eq!(foreign.id().to_string(), ANCHORED_GOLDEN_CLAIM_ID);
    let encoded = serde_json::to_value(&foreign).unwrap();
    assert_eq!(
        serde_json::from_value::<Claim>(encoded.clone()).unwrap(),
        foreign
    );
    let mut tampered = encoded;
    tampered["content"]["anchor"]["stage"] = "runtime_image".into();
    assert!(serde_json::from_value::<Claim>(tampered).is_err());
}

#[test]
fn complete_identity_fixture_matrix_keeps_all_independent_vectors() {
    let cases = crate::claim_fixtures::identity::identity_claims();
    assert_eq!(cases.len(), 7);
    for (claim, expected) in cases {
        assert_eq!(claim.id().to_string(), expected);
        assert_eq!(
            serde_json::from_slice::<Claim>(&serde_json::to_vec(&claim).unwrap()).unwrap(),
            claim
        );
    }
}
