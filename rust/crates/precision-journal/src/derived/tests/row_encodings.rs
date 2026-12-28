//! Golden encodings of the persisted derived rows that have no byte-level golden of their own.
//!
//! The layout control tag names every persisted derived row representation it governs.
//! A nonadditive encoding change requires a new tag.

use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId, Producer, ProducerName, ProducerVersion};
use precision_project_format::encode_record;

use crate::Sequence;
use crate::derived::storage::CatalogRoot;
use crate::derived::{NamespaceState, PendingCause, RetentionLimit};
use crate::schema::{LayoutControl, LayoutControlState, LayoutControlTag};

/// What a failing golden asks of its reader.
const REPLACE_THE_TAG: &str = "a persisted derived row changed its encoding: replace the layout control tag in the same commit (D-W7R-1 C7), then update this golden";

fn digest(label: &str) -> InputIdentity {
    InputIdentity::of_content(label.as_bytes())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn the_layout_control_names_the_tag_byte_it_is_pinned_to() {
    let control = LayoutControl::new(
        LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
        LayoutControlState::PendingMaterialization,
    );
    assert_eq!(control.encode().first(), Some(&3), "{REPLACE_THE_TAG}");
}

#[test]
fn the_catalogue_root_has_a_pinned_encoding() {
    let root = CatalogRoot {
        incarnation: digest("incarnation"),
        revision: Sequence::new(7),
        namespace_count: 2,
        cumulative_bytes: 1234,
    };
    assert_eq!(
        text(&encode_record(&root).unwrap()),
        r#"{"cumulative_bytes":1234,"incarnation":"bd2ceedb65d8f3d242d3d2cce5cc36f13468047f6236456c23a0b8245b0972f1","namespace_count":2,"revision":"7"}"#,
        "{REPLACE_THE_TAG}"
    );
}

#[test]
fn every_state_and_every_pending_cause_has_a_pinned_encoding() {
    let producer = Producer::builder()
        .name(ProducerName::new("pinned-producer").unwrap())
        .version(ProducerVersion::new("1.2.3").unwrap())
        .build();
    let states = [
        NamespaceState::Current,
        pending(PendingCause::ChangedReads),
        pending(PendingCause::MissingOutput),
        pending(PendingCause::ReconstructionRequired),
        pending(PendingCause::Invoking),
        pending(PendingCause::UnavailableProducer { producer }),
        pending(PendingCause::RecipeChanged),
        pending(PendingCause::Drift {
            confirmed: digest("confirmed"),
            observed: digest("observed"),
        }),
        pending(PendingCause::BaselineUnavailable {
            candidate: digest("candidate"),
            evidence: EvidenceAddress::new(digest("evidence")),
        }),
        pending(PendingCause::RetentionBound {
            limit: RetentionLimit::EntryCount,
        }),
        pending(PendingCause::RetentionBound {
            limit: RetentionLimit::PassMemory,
        }),
        pending(PendingCause::Cycle {
            namespaces: vec![
                NamespaceId::new(digest("first")),
                NamespaceId::new(digest("second")),
            ],
        }),
    ];
    let encoded: Vec<String> = states
        .iter()
        .map(|state| text(&encode_record(state).unwrap()))
        .collect();
    let pinned = [
        r#"{"state":"current"}"#,
        r#"{"cause":{"cause":"changed_reads"},"state":"pending"}"#,
        r#"{"cause":{"cause":"missing_output"},"state":"pending"}"#,
        r#"{"cause":{"cause":"reconstruction_required"},"state":"pending"}"#,
        r#"{"cause":{"cause":"invoking"},"state":"pending"}"#,
        r#"{"cause":{"cause":"unavailable_producer","producer":{"name":"pinned-producer","version":"1.2.3"}},"state":"pending"}"#,
        r#"{"cause":{"cause":"recipe_changed"},"state":"pending"}"#,
        r#"{"cause":{"cause":"drift","confirmed":"9599915bd8cd62b6b42e6c37b5b681a76991a7c5be1fde9971278ce65b99d550","observed":"604cee807f644af47487bf2bbab442b94212ac5119f36f995f78e9e4694dae8c"},"state":"pending"}"#,
        r#"{"cause":{"candidate":"dda18a0e21ae47c53b4309434cbc02ae8bf764fa83a6defbb719431242722aa7","cause":"baseline_unavailable","evidence":"ee8250fb76e094b34b471f13a73dbbe51d1ae142e9df59d7c0d31ec20f0a0a8e"},"state":"pending"}"#,
        r#"{"cause":{"cause":"retention_bound","limit":"entry_count"},"state":"pending"}"#,
        r#"{"cause":{"cause":"retention_bound","limit":"pass_memory"},"state":"pending"}"#,
        r#"{"cause":{"cause":"cycle","namespaces":["a7937b64b8caa58f03721bb6bacf5c78cb235febe0e70b1b84cd99541461a08e","16367aacb67a4a017c8da8ab95682ccb390863780f7114dda0a0e0c55644c7c4"]},"state":"pending"}"#,
    ];
    assert_eq!(encoded, pinned, "{REPLACE_THE_TAG}");
}

fn pending(cause: PendingCause) -> NamespaceState {
    NamespaceState::Pending { cause }
}
